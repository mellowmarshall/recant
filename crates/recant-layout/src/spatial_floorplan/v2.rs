#![doc = "V2 multi-start 2D FM + HPWL optimizer and integrated static ETG/ATG routing-bound verification."]

use std::collections::BTreeMap;

use crate::etg_floorplan::{
    self, EtgError, HypergraphSpec, MAX_HYPEREDGES, MAX_MACROS, StaticEtgAtgResult,
    analyze_placement, pack_legal_placement,
};
use crate::rules::Rules;
use crate::spatial_links::{SpatialLinkRules, SpatialLinkType, TierCoord};

use super::fm::{FmConfig, MAX_BALANCE_TOL_BPS, MAX_FM_PASSES, MAX_FM_STARTS};
use super::geometry::{Problem, Site, Size};
use super::hpwl_ils::refine_hpwl;
use super::hpwl_refine::total_hpwl_dbu2;
use super::place_2d::{PlaceEdge, PlaceGraph, place_2d_fm};

#[doc = "Configuration for the v2 multi-start 2D FM bipartitioning and i128 HPWL local refiner."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FmHpwlConfig {
    #[doc = "Deterministic PRNG seed."]
    pub seed: u64,
    #[doc = "Number of FM multi-starts per recursive 2D bisection (`1..=MAX_FM_STARTS`)."]
    pub fm_starts: usize,
    #[doc = "Maximum FM passes per bisection start (`0..=MAX_FM_PASSES`; `0` disables FM moves)."]
    pub fm_max_passes: usize,
    #[doc = "FM balance tolerance in basis points (`0..=10_000`, e.g. 2000 = 20%)."]
    pub balance_tol_bps: u32,
    #[doc = "Maximum steepest-descent HPWL refinement passes per restart."]
    pub refine_passes: usize,
    #[doc = "Number of seeded Iterated Local Search (ILS) restarts."]
    pub ils_restarts: usize,
}

impl Default for FmHpwlConfig {
    fn default() -> Self {
        Self {
            seed: 2028,
            fm_starts: 8,
            fm_max_passes: 16,
            balance_tol_bps: 2_000,
            refine_passes: 8,
            ils_restarts: 3,
        }
    }
}

#[doc = "Three-stage verified hypergraph placement comparison: baseline, 2D FM seed, and fail-safe optimized placement."]
#[derive(Clone, Debug, PartialEq)]
pub struct HypergraphFloorplanResult {
    #[doc = "Static ETG/ATG analysis of the legal input-order baseline placement."]
    pub baseline: StaticEtgAtgResult,
    #[doc = "Static ETG/ATG analysis of the pure recursive 2D FM seed placement (falls back to baseline only if FM packing fails)."]
    pub fm_seed: StaticEtgAtgResult,
    #[doc = "Fail-safe best placement across baseline, 2D FM seed, and i128 HPWL refinement (never regresses ATG pass or HPWL vs baseline)."]
    pub optimized: StaticEtgAtgResult,
    #[doc = "Exact 2x-DBU weighted HPWL of the baseline placement."]
    pub baseline_hpwl_dbu2: i128,
    #[doc = "Exact 2x-DBU weighted HPWL of the 2D FM seed placement."]
    pub fm_seed_hpwl_dbu2: i128,
    #[doc = "Exact 2x-DBU weighted HPWL of the optimized placement."]
    pub optimized_hpwl_dbu2: i128,
    #[doc = "Total FM trial moves and swaps executed across recursive 2D splits."]
    pub fm_moves_applied: usize,
}

fn dbu_units(value: f64, pitch: f64) -> std::result::Result<f64, EtgError> {
    let db = value / pitch;
    if !db.is_finite() || db < 0.0 || db.round() > f64::from(i32::MAX) {
        return Err(EtgError::Invalid("coordinate"));
    }
    let nearest = db.round();
    Ok(
        if (db - nearest).abs() <= 4.0 * f64::EPSILON * db.abs().max(1.0) {
            nearest
        } else {
            db
        },
    )
}

fn dbu_size(
    w_um: f64,
    h_um: f64,
    pitch: f64,
    round: fn(f64) -> f64,
) -> std::result::Result<Size, EtgError> {
    let w = round(dbu_units(w_um, pitch)?) as i64;
    let h = round(dbu_units(h_um, pitch)?) as i64;
    if w <= 0 || h <= 0 || w > i64::from(i32::MAX) || h > i64::from(i32::MAX) {
        return Err(EtgError::Invalid("dimensions"));
    }
    Ok(Size { w, h })
}

fn graph_from_hypergraph(
    spec: &HypergraphSpec,
) -> std::result::Result<(PlaceGraph, f64), EtgError> {
    if spec.macros.is_empty() || spec.macros.len() > MAX_MACROS {
        return Err(EtgError::Limit("macros"));
    }
    if spec.hyperedges.is_empty() {
        return Err(EtgError::Invalid("empty_hyperedges"));
    }
    if spec.hyperedges.len() > MAX_HYPEREDGES {
        return Err(EtgError::Limit("hyperedges"));
    }
    if !(1..=etg_floorplan::MAX_TIERS).contains(&spec.tiers) {
        return Err(EtgError::Invalid("spec_bounds"));
    }
    let pitch = Rules::asap7().dbu.um();
    let die = dbu_size(spec.die_width_um, spec.die_height_um, pitch, f64::floor)?;
    let tier_thickness_dbu = (SpatialLinkRules::default().tier_thickness_um / pitch).round() as i64;
    let mut id_map = BTreeMap::new();
    let mut sizes = Vec::with_capacity(spec.macros.len());
    let mut fixed_tiers = Vec::with_capacity(spec.macros.len());
    for (i, m) in spec.macros.iter().enumerate() {
        if m.id.trim().is_empty() || id_map.insert(m.id.as_str(), i).is_some() {
            return Err(EtgError::Invalid("macro_id"));
        }
        if m.fixed_tier.is_some_and(|t| t >= spec.tiers) {
            return Err(EtgError::TierConflict);
        }
        let sz = dbu_size(m.width_um, m.height_um, pitch, f64::ceil)?;
        if sz.w > die.w || sz.h > die.h {
            return Err(EtgError::NoPacking);
        }
        sizes.push(sz);
        fixed_tiers.push(m.fixed_tier);
    }
    let mut edges = Vec::with_capacity(spec.hyperedges.len());
    for he in &spec.hyperedges {
        if he.terminals.len() < 2 || he.bit_width == 0 {
            return Err(EtgError::Invalid("hyperedge"));
        }
        let mut members = Vec::with_capacity(he.terminals.len());
        for tid in &he.terminals {
            let idx = *id_map
                .get(tid.as_str())
                .ok_or(EtgError::Invalid("terminal"))?;
            if !members.contains(&idx) {
                members.push(idx);
            }
        }
        if members.len() < 2 {
            return Err(EtgError::Invalid("degenerate_hyperedge"));
        }
        edges.push(PlaceEdge {
            members,
            weight: i128::from(he.bit_width),
            vertical_3d: he.link.is_vertical_3d(),
        });
    }
    Ok((
        PlaceGraph {
            die,
            tiers: spec.tiers,
            tier_thickness_dbu,
            sizes,
            fixed_tiers,
            edges,
        },
        pitch,
    ))
}

fn sites_to_origins(
    spec: &HypergraphSpec,
    sites: &[Site],
    pitch: f64,
) -> BTreeMap<String, TierCoord> {
    spec.macros
        .iter()
        .zip(sites)
        .map(|(m, s)| {
            (
                m.id.clone(),
                TierCoord::new(s.tier, s.x as f64 * pitch, s.y as f64 * pitch),
            )
        })
        .collect()
}

fn origins_to_sites(
    spec: &HypergraphSpec,
    origins: &BTreeMap<String, TierCoord>,
    pitch: f64,
) -> std::result::Result<Vec<Site>, EtgError> {
    let mut sites = Vec::with_capacity(spec.macros.len());
    for m in &spec.macros {
        let p = origins.get(&m.id).ok_or(EtgError::InvalidPlacement)?;
        let x = dbu_units(p.x_um, pitch)?.round() as i64;
        let y = dbu_units(p.y_um, pitch)?.round() as i64;
        sites.push(Site { tier: p.tier, x, y });
    }
    Ok(sites)
}

fn candidate_better(
    cand_etg: &StaticEtgAtgResult,
    cand_hpwl2: i128,
    cand_sites: &[Site],
    best_etg: &StaticEtgAtgResult,
    best_hpwl2: i128,
    best_sites: &[Site],
) -> bool {
    let cp = cand_etg.atg_summary.all_pass;
    let bp = best_etg.atg_summary.all_pass;
    if cp != bp {
        return cp;
    }
    if cand_hpwl2 != best_hpwl2 {
        return cand_hpwl2 < best_hpwl2;
    }
    let co = cand_etg.evaluation.metrics.overflow_tracks;
    let bo = best_etg.evaluation.metrics.overflow_tracks;
    if co != bo {
        return co < bo;
    }
    let ce = cand_etg.evaluation.metrics.total_etg_bit_um.to_bits();
    let be = best_etg.evaluation.metrics.total_etg_bit_um.to_bits();
    if ce != be {
        return ce < be;
    }
    cand_sites < best_sites
}

#[doc = "Run multi-start 2D FM + deterministic i128 HPWL optimization with fail-safe baseline protection and static ETG/ATG verification."]
pub fn optimize_hypergraph(
    spec: &HypergraphSpec,
    config: &FmHpwlConfig,
) -> std::result::Result<HypergraphFloorplanResult, EtgError> {
    if config.fm_starts == 0 {
        return Err(EtgError::Invalid("fm_starts"));
    }
    if config.fm_starts > MAX_FM_STARTS {
        return Err(EtgError::Limit("fm_starts"));
    }
    if config.fm_max_passes > MAX_FM_PASSES {
        return Err(EtgError::Limit("fm_max_passes"));
    }
    if config.balance_tol_bps > MAX_BALANCE_TOL_BPS {
        return Err(EtgError::Invalid("balance_tol_bps"));
    }
    let (graph, pitch) = graph_from_hypergraph(spec)?;
    let tier_plan = graph.solve_tiers().map_err(|_| EtgError::TierConflict)?;

    let baseline_origins = pack_legal_placement(spec)?;
    let baseline_sites = origins_to_sites(spec, &baseline_origins, pitch)?;
    let baseline_hpwl_dbu2 = total_hpwl_dbu2(&graph, &baseline_sites);
    let baseline = analyze_placement(spec, &baseline_origins)?;

    let fm_cfg = FmConfig {
        balance_tol_bps: config.balance_tol_bps,
        multi_starts: config.fm_starts,
        max_passes: config.fm_max_passes,
        seed: config.seed,
    };
    let (fm_sites, fm_moves_applied, fm_seed_hpwl_dbu2, fm_seed) =
        if let Some(fm) = place_2d_fm(&graph, &tier_plan.initial, &fm_cfg) {
            let fm_origins = sites_to_origins(spec, &fm.sites, pitch);
            if let Ok(eval) = analyze_placement(spec, &fm_origins) {
                let hpwl2 = total_hpwl_dbu2(&graph, &fm.sites);
                (fm.sites, fm.fm_moves, hpwl2, eval)
            } else {
                (
                    baseline_sites.clone(),
                    fm.fm_moves,
                    baseline_hpwl_dbu2,
                    baseline.clone(),
                )
            }
        } else {
            (
                baseline_sites.clone(),
                0,
                baseline_hpwl_dbu2,
                baseline.clone(),
            )
        };

    let mut best_sites = baseline_sites.clone();
    let mut best_hpwl_dbu2 = baseline_hpwl_dbu2;
    let mut best_etg = baseline.clone();

    if candidate_better(
        &fm_seed,
        fm_seed_hpwl_dbu2,
        &fm_sites,
        &best_etg,
        best_hpwl_dbu2,
        &best_sites,
    ) {
        best_sites.clone_from(&fm_sites);
        best_hpwl_dbu2 = fm_seed_hpwl_dbu2;
        best_etg = fm_seed.clone();
    }

    let refine_passes = config.refine_passes.min(64);
    let ils_restarts = config.ils_restarts.min(32);
    if refine_passes > 0 {
        let (ref_sites, ref_hpwl2) = refine_hpwl(
            &graph,
            &tier_plan,
            fm_sites,
            refine_passes,
            ils_restarts,
            config.seed,
        );
        let ref_origins = sites_to_origins(spec, &ref_sites, pitch);
        if let Ok(ref_etg) = analyze_placement(spec, &ref_origins)
            && candidate_better(
                &ref_etg,
                ref_hpwl2,
                &ref_sites,
                &best_etg,
                best_hpwl_dbu2,
                &best_sites,
            )
        {
            best_sites = ref_sites;
            best_hpwl_dbu2 = ref_hpwl2;
            best_etg = ref_etg;
        }
        if !best_etg.atg_summary.all_pass || best_hpwl_dbu2 >= baseline_hpwl_dbu2 {
            let (b_sites, b_hpwl2) = refine_hpwl(
                &graph,
                &tier_plan,
                baseline_sites,
                refine_passes,
                ils_restarts,
                config.seed ^ 0x517c_c1b7_2722_0a95,
            );
            let b_origins = sites_to_origins(spec, &b_sites, pitch);
            if let Ok(b_etg) = analyze_placement(spec, &b_origins)
                && candidate_better(
                    &b_etg,
                    b_hpwl2,
                    &b_sites,
                    &best_etg,
                    best_hpwl_dbu2,
                    &best_sites,
                )
            {
                best_hpwl_dbu2 = b_hpwl2;
                best_etg = b_etg;
            }
        }
    }

    Ok(HypergraphFloorplanResult {
        baseline,
        fm_seed,
        optimized: best_etg,
        baseline_hpwl_dbu2,
        fm_seed_hpwl_dbu2,
        optimized_hpwl_dbu2: best_hpwl_dbu2,
        fm_moves_applied,
    })
}

fn fabric_weight_int(link: SpatialLinkType, bus_width: u16, weight: f64) -> i128 {
    let factor = match link {
        SpatialLinkType::SyncWire => 4.0,
        SpatialLinkType::HybridBond => 6.0,
        SpatialLinkType::SerDes => 2.0,
        SpatialLinkType::OpticalWdm => 1.0,
    };
    let raw = (factor * f64::from(bus_width) * weight * 256.0).round();
    if !raw.is_finite() || raw < 1.0 {
        1
    } else if raw > 1_000_000_000.0 {
        1_000_000_000
    } else {
        raw as i128
    }
}

pub(super) fn graph_from_problem(p: &Problem<'_>) -> PlaceGraph {
    let tier_thickness_dbu =
        (SpatialLinkRules::default().tier_thickness_um / p.pitch).round() as i64;
    let edges = p
        .edges
        .iter()
        .zip(&p.spec.nets)
        .map(|(&(a, b), net)| PlaceEdge {
            members: vec![a, b],
            weight: fabric_weight_int(net.link, net.bus_width, net.weight),
            vertical_3d: net.link.is_vertical_3d(),
        })
        .collect();
    PlaceGraph {
        die: p.die,
        tiers: p.spec.tiers,
        tier_thickness_dbu,
        sizes: p.sizes.clone(),
        fixed_tiers: p.spec.islands.iter().map(|i| i.fixed_tier).collect(),
        edges,
    }
}

pub(super) fn fm_hpwl_candidates(
    p: &Problem<'_>,
    base_tiers: &[u8],
    max_candidates: usize,
) -> Vec<Vec<Site>> {
    if max_candidates == 0 || p.sizes.len() < 2 {
        return Vec::new();
    }
    let graph = graph_from_problem(p);
    let Ok(tier_plan) = graph.solve_tiers() else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(max_candidates);
    let mut tier_variants: Vec<Vec<u8>> = vec![tier_plan.initial.clone()];
    if base_tiers != tier_plan.initial.as_slice() {
        tier_variants.push(base_tiers.to_vec());
    }
    let rounds = (max_candidates / 2).clamp(1, 4);
    for r in 0..rounds {
        let tiers = &tier_variants[r % tier_variants.len()];
        let seed = p
            .spec
            .seed
            .wrapping_add((r as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let fm_cfg = FmConfig {
            balance_tol_bps: 2_000,
            multi_starts: 6,
            max_passes: 12,
            seed,
        };
        let Some(fm) = place_2d_fm(&graph, tiers, &fm_cfg) else {
            continue;
        };
        if p.check(&fm.sites).is_ok() {
            out.push(fm.sites.clone());
            if out.len() >= max_candidates {
                break;
            }
        }
        let (refined, _) = refine_hpwl(&graph, &tier_plan, fm.sites, 6, 1, seed);
        if p.check(&refined).is_ok() {
            out.push(refined);
            if out.len() >= max_candidates {
                break;
            }
        }
    }
    out
}
