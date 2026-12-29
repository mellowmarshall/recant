#![doc = "V2 multi-start 2D FM + HPWL optimizer and integrated static ETG/ATG routing-bound verification."]

use std::collections::BTreeMap;

use crate::etg_floorplan::{
    self, EtgError, HypergraphSpec, MAX_HYPEREDGES, MAX_MACROS, StaticEtgAtgResult,
    analyze_placement, from_spatial_floorplan_spec, pack_legal_placement,
};
use crate::rules::Rules;
use crate::spatial_links::{SpatialLinkRules, SpatialLinkType, TierCoord};

use super::fm::FmConfig;
use super::geometry::{Problem, Site, Size};
use super::hpwl_ils::refine_hpwl;
use super::hpwl_refine::total_hpwl_dbu2;
use super::place_2d::{PlaceEdge, PlaceGraph, place_2d_fm};
use super::{
    FloorplanError, FloorplanSolution, FloorplanSpec, Placement, Result, optimize_floorplan,
    verify_legal,
};

#[doc = "Configuration for the v2 multi-start 2D FM bipartitioning and i128 HPWL local refiner."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FmHpwlConfig {
    #[doc = "Deterministic PRNG seed."]
    pub seed: u64,
    #[doc = "Number of FM multi-starts per recursive 2D bisection."]
    pub fm_starts: usize,
    #[doc = "FM balance tolerance in basis points (e.g. 2000 = 20%)."]
    pub balance_tol_bps: u32,
    #[doc = "Maximum steepest-descent refinement passes per restart."]
    pub refine_passes: usize,
    #[doc = "Number of seeded Iterated Local Search (ILS) restarts."]
    pub ils_restarts: usize,
}

impl Default for FmHpwlConfig {
    fn default() -> Self {
        Self {
            seed: 2028,
            fm_starts: 8,
            balance_tol_bps: 2_000,
            refine_passes: 8,
            ils_restarts: 3,
        }
    }
}

#[doc = "Three-stage verified hypergraph placement comparison: baseline, 2D FM seed, and 2D FM + HPWL."]
#[derive(Clone, Debug, PartialEq)]
pub struct HypergraphFloorplanResult {
    #[doc = "Static ETG/ATG analysis of the natural row-major baseline placement."]
    pub baseline: StaticEtgAtgResult,
    #[doc = "Static ETG/ATG analysis of the pure recursive 2D FM seed placement."]
    pub fm_seed: StaticEtgAtgResult,
    #[doc = "Static ETG/ATG analysis of the 2D FM + i128 HPWL refined placement."]
    pub optimized: StaticEtgAtgResult,
    #[doc = "Exact 2x-DBU weighted HPWL of the baseline placement."]
    pub baseline_hpwl_dbu2: i128,
    #[doc = "Exact 2x-DBU weighted HPWL of the 2D FM seed placement."]
    pub fm_seed_hpwl_dbu2: i128,
    #[doc = "Exact 2x-DBU weighted HPWL of the 2D FM + HPWL refined placement."]
    pub optimized_hpwl_dbu2: i128,
    #[doc = "Total FM trial moves and swaps executed across recursive 2D splits."]
    pub fm_moves_applied: usize,
}

#[doc = "Edition 2028 spatial floorplan solution paired with static ETG/ATG routing-bound verification."]
#[derive(Clone, Debug, PartialEq)]
pub struct VerifiedFloorplanSolution {
    #[doc = "Native Edition 2028 legal solution with wirelength, congestion, thermal, and delay scores."]
    pub solution: FloorplanSolution,
    #[doc = "Static ETG/ATG verification of the baseline placement."]
    pub baseline_etg: StaticEtgAtgResult,
    #[doc = "Static ETG/ATG verification of the optimized placement."]
    pub optimized_etg: StaticEtgAtgResult,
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

#[doc = "Run multi-start 2D FM + deterministic i128 HPWL optimization on a hypergraph spec and verify every stage via static ETG/ATG."]
pub fn optimize_hypergraph(
    spec: &HypergraphSpec,
    config: &FmHpwlConfig,
) -> std::result::Result<HypergraphFloorplanResult, EtgError> {
    let (graph, pitch) = graph_from_hypergraph(spec)?;
    let tier_plan = graph.solve_tiers().map_err(|_| EtgError::TierConflict)?;

    let baseline_origins = pack_legal_placement(spec)?;
    let baseline_sites = origins_to_sites(spec, &baseline_origins, pitch)?;
    let baseline_hpwl_dbu2 = total_hpwl_dbu2(&graph, &baseline_sites);
    let baseline = analyze_placement(spec, &baseline_origins)?;

    let fm_cfg = FmConfig {
        balance_tol_bps: config.balance_tol_bps,
        multi_starts: config.fm_starts.clamp(1, 64),
        max_passes: 16,
        seed: config.seed,
    };
    let fm_placed = place_2d_fm(&graph, &tier_plan.initial, &fm_cfg).ok_or(EtgError::NoPacking)?;
    let fm_seed_hpwl_dbu2 = total_hpwl_dbu2(&graph, &fm_placed.sites);
    let fm_origins = sites_to_origins(spec, &fm_placed.sites, pitch);
    let fm_seed = analyze_placement(spec, &fm_origins)?;

    let (opt_sites, opt_hpwl_dbu2) = refine_hpwl(
        &graph,
        &tier_plan,
        fm_placed.sites,
        config.refine_passes.clamp(1, 64),
        config.ils_restarts.min(32),
        config.seed,
    );
    let opt_origins = sites_to_origins(spec, &opt_sites, pitch);
    let optimized = analyze_placement(spec, &opt_origins)?;

    Ok(HypergraphFloorplanResult {
        baseline,
        fm_seed,
        optimized,
        baseline_hpwl_dbu2,
        fm_seed_hpwl_dbu2,
        optimized_hpwl_dbu2: opt_hpwl_dbu2,
        fm_moves_applied: fm_placed.fm_moves,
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

#[doc = "Validate a `spatial_floorplan` placement with native checks AND run the static `etg_floorplan` ETG/ATG routing-bound gate."]
pub fn verify_with_etg_gate(
    name: &str,
    spec: &FloorplanSpec,
    placement: &Placement,
) -> std::result::Result<StaticEtgAtgResult, EtgError> {
    verify_legal(spec, placement).map_err(|err| match err {
        FloorplanError::Overlap => EtgError::Overlap,
        FloorplanError::TierConflict => EtgError::TierConflict,
        FloorplanError::NoPacking => EtgError::NoPacking,
        FloorplanError::NonFinite => EtgError::NonFinite,
        FloorplanError::InvalidPlacement => EtgError::InvalidPlacement,
        FloorplanError::Limit(k) => EtgError::Limit(k),
        FloorplanError::Invalid(k) => EtgError::Invalid(k),
        FloorplanError::Inconsistent => EtgError::Invalid("inconsistent"),
    })?;
    let lifted = from_spatial_floorplan_spec(name, spec);
    analyze_placement(&lifted, &placement.origins)
}

#[doc = "Optimize an Edition 2028 floorplan and verify both baseline and optimized placements via static ETG/ATG."]
pub fn optimize_floorplan_verified(
    name: &str,
    spec: &FloorplanSpec,
) -> Result<VerifiedFloorplanSolution> {
    let solution = optimize_floorplan(spec)?;
    let map_err = |err: EtgError| match err {
        EtgError::Overlap => FloorplanError::Overlap,
        EtgError::TierConflict | EtgError::FabricConflict(_) => FloorplanError::TierConflict,
        EtgError::NoPacking => FloorplanError::NoPacking,
        EtgError::NonFinite => FloorplanError::NonFinite,
        EtgError::InvalidPlacement => FloorplanError::InvalidPlacement,
        EtgError::Limit(k) => FloorplanError::Limit(k),
        EtgError::Invalid(k) => FloorplanError::Invalid(k),
        EtgError::NonCoprimeModuli => FloorplanError::Invalid("non_coprime_moduli"),
    };
    let baseline_etg = verify_with_etg_gate(name, spec, &solution.baseline).map_err(map_err)?;
    let optimized_etg = verify_with_etg_gate(name, spec, &solution.optimized).map_err(map_err)?;
    Ok(VerifiedFloorplanSolution {
        solution,
        baseline_etg,
        optimized_etg,
    })
}
