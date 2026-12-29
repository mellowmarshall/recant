#![doc = "ETG k-way convex-hull hypergraph floorplan pass versus 2D FM min-cut and naive row-major baselines with exact i128-DBU determinism and 2-tier 3D placement."]

use crate::spatial_links::SpatialLinkRules;

use super::escape::{
    EscapeContext, EscapeSuiteSummary, EscapeTradeoff, analyze_escape_tradeoff,
    summarize_escape_tradeoffs,
};
use super::fm_partition::fm_2d_floorplan;
use super::grid_eval::{BlindspotNet, HypergraphPlacement, Problem, Site, verify_placement};
use super::hull::Point2D;
use super::{EtgError, HypergraphSpec, MAX_TIERS, Result};

#[doc = "Head-to-head comparison of naive row-major, genuine 2D FM min-cut, and ETG convex-hull floorplans."]
#[derive(Clone, Debug, PartialEq)]
pub struct FloorplanComparison {
    #[doc = "Benchmark name."]
    pub name: String,
    #[doc = "Macro count."]
    pub macro_count: usize,
    #[doc = "Total hyperedge count."]
    pub hyperedge_count: usize,
    #[doc = "Count of k >= 3 multi-way hyperedges."]
    pub k3_hyperedge_count: usize,
    #[doc = "Input-order legal row packing baseline."]
    pub naive: HypergraphPlacement,
    #[doc = "Genuine multi-start 2D Fiduccia-Mattheyses (FM) bipartitioning floorplan baseline."]
    pub mincut_2way: HypergraphPlacement,
    #[doc = "ETG k-way convex-hull perimeter floorplan pass result."]
    pub etg_optimized: HypergraphPlacement,
    #[doc = "Percent reduction in k >= 3 ETG wire capacity versus naive row-major placement."]
    pub k3_etg_reduction_vs_naive_pct: f64,
    #[doc = "Percent reduction in k >= 3 ETG wire capacity versus 2D FM min-cut."]
    pub k3_etg_reduction_vs_mincut_pct: f64,
    #[doc = "Percent reduction in k >= 3 HPWL versus 2D FM min-cut."]
    pub k3_hpwl_reduction_vs_mincut_pct: f64,
    #[doc = "Concrete k >= 3 congestion blind-spot nets evaluated on the exact 2D FM root partition."]
    pub mincut_blindspots: Vec<BlindspotNet>,
    #[doc = "Per-net analytical 3D TSV / photonic WDM escape vs copy-gate trade-offs across all k >= 3 nets."]
    pub escape_tradeoffs: Vec<EscapeTradeoff>,
    #[doc = "Full min-median-max range summary across all k >= 3 nets."]
    pub escape_summary: EscapeSuiteSummary,
    #[doc = "Number of proposals evaluated by the ETG pass."]
    pub iterations: usize,
}

#[derive(Clone, Copy, Default)]
struct Row {
    x: i64,
    y: i64,
    h: i64,
}

pub(super) fn legalize(p: &Problem<'_>, order: &[usize], tiers: &[u8]) -> Option<Vec<Site>> {
    let mut rows = [Row::default(); MAX_TIERS as usize];
    let mut sites = vec![Site::default(); order.len()];
    for &i in order {
        let t = tiers[i];
        let row = &mut rows[usize::from(t)];
        let sz = p.sizes[i];
        if row.x + sz.w > p.die.w {
            row.y += row.h;
            row.x = 0;
            row.h = 0;
        }
        if row.y + sz.h > p.die.h {
            return fill_gaps(p, order, tiers);
        }
        sites[i] = Site {
            tier: t,
            x: row.x,
            y: row.y,
        };
        row.x += sz.w;
        row.h = row.h.max(sz.h);
    }
    Some(sites)
}

fn fill_gaps(p: &Problem<'_>, order: &[usize], tiers: &[u8]) -> Option<Vec<Site>> {
    let mut sites = vec![Site::default(); order.len()];
    let mut by_x: Vec<usize> = Vec::new();
    for &i in order {
        let tier = tiers[i];
        let sz = p.sizes[i];
        let mut levels = vec![0_i64];
        for &j in &by_x {
            if tiers[j] == tier {
                levels.push(sites[j].y + p.sizes[j].h);
            }
        }
        levels.sort_unstable();
        levels.dedup();
        sites[i] = levels
            .into_iter()
            .take_while(|y| y + sz.h <= p.die.h)
            .find_map(|y| {
                let mut x = 0_i64;
                for &j in &by_x {
                    let other = sites[j];
                    if x + sz.w <= other.x {
                        break;
                    }
                    if other.tier == tier && y < other.y + p.sizes[j].h && other.y < y + sz.h {
                        x = x.max(other.x + p.sizes[j].w);
                    }
                }
                (x + sz.w <= p.die.w).then_some(Site { tier, x, y })
            })?;
        let slot = by_x.partition_point(|&j| sites[j].x < sites[i].x);
        by_x.insert(slot, i);
    }
    Some(sites)
}

fn initial_naive_tiers(p: &Problem<'_>) -> Vec<u8> {
    if p.spec.tiers == 1 {
        return vec![0; p.sizes.len()];
    }
    let mut tier_area = [0_i128; MAX_TIERS as usize];
    let mut tiers = vec![0_u8; p.sizes.len()];
    for (i, m) in p.spec.macros.iter().enumerate() {
        let a = i128::from(p.sizes[i].w) * i128::from(p.sizes[i].h);
        let t = match m.fixed_tier {
            Some(ft) => ft,
            None => u8::from(tier_area[1] < tier_area[0]),
        };
        tiers[i] = t;
        tier_area[usize::from(t)] += a;
    }
    tiers
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut n = self.0;
        n = (n ^ (n >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        n = (n ^ (n >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        n ^ (n >> 31)
    }

    fn index(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn swap_pair(p: &Problem<'_>, current: &[Site], a: usize, b: usize) -> Option<Vec<Site>> {
    let mut cand = current.to_vec();
    let tiers: Vec<u8> = current.iter().map(|s| s.tier).collect();
    if current[a].tier == current[b].tier {
        cand[a].x = current[b].x;
        cand[a].y = current[b].y;
        cand[b].x = current[a].x;
        cand[b].y = current[a].y;
        if p.check(&cand).is_ok() {
            return Some(cand);
        }
    }
    let mut ord: Vec<usize> = (0..current.len()).collect();
    ord.sort_by(|&i, &j| {
        current[i]
            .cmp(&current[j])
            .then(p.spec.macros[i].id.cmp(&p.spec.macros[j].id))
    });
    let pa = ord.iter().position(|&x| x == a).unwrap();
    let pb = ord.iter().position(|&x| x == b).unwrap();
    ord.swap(pa, pb);
    legalize(p, &ord, &tiers)
}

fn dist_sq_exact(c: (i128, i128), sum: (i128, i128), count: i128) -> i128 {
    let dx = count * c.0 - sum.0;
    let dy = count * c.1 - sum.1;
    dx * dx + dy * dy
}

fn propose_move(
    p: &Problem<'_>,
    k3_indices: &[usize],
    current: &[Site],
    rng: &mut Rng,
) -> Option<Vec<Site>> {
    let n = current.len();
    if p.spec.tiers == 2 && rng.index(5) == 0 {
        let a = rng.index(n);
        if p.spec.macros[a].fixed_tier.is_none() {
            let mut tiers: Vec<u8> = current.iter().map(|s| s.tier).collect();
            tiers[a] ^= 1;
            let mut ord: Vec<usize> = (0..n).collect();
            ord.sort_by(|&i, &j| {
                current[i]
                    .cmp(&current[j])
                    .then(p.spec.macros[i].id.cmp(&p.spec.macros[j].id))
            });
            return legalize(p, &ord, &tiers);
        }
    }
    if !k3_indices.is_empty() && rng.index(2) == 0 {
        let edge_idx = k3_indices[rng.index(k3_indices.len())];
        let members = &p.edges[edge_idx];
        let centres: Vec<(i128, i128)> = (0..n).map(|i| p.centre_du2(i, current[i])).collect();
        let m_cnt = members.len() as i128;
        let sum_x2: i128 = members.iter().map(|&i| centres[i].0).sum();
        let sum_y2: i128 = members.iter().map(|&i| centres[i].1).sum();
        let sum = (sum_x2, sum_y2);
        let far = *members
            .iter()
            .max_by(|&&i, &&j| {
                dist_sq_exact(centres[i], sum, m_cnt)
                    .cmp(&dist_sq_exact(centres[j], sum, m_cnt))
                    .then(p.spec.macros[j].id.cmp(&p.spec.macros[i].id))
            })
            .unwrap();
        let mut best_target: Option<(usize, i128)> = None;
        for (j, &cj) in centres.iter().enumerate() {
            if j == far || members.contains(&j) {
                continue;
            }
            let d = dist_sq_exact(cj, sum, m_cnt);
            let better = match best_target {
                None => true,
                Some((bj, bd)) => d < bd || (d == bd && p.spec.macros[j].id < p.spec.macros[bj].id),
            };
            if better {
                best_target = Some((j, d));
            }
        }
        if let Some((target, _)) = best_target {
            return swap_pair(p, current, far, target);
        }
    }
    let a = rng.index(n);
    let b = (a + 1 + rng.index(n - 1)) % n;
    let tiers: Vec<u8> = current.iter().map(|s| s.tier).collect();
    match rng.index(3) {
        0 => swap_pair(p, current, a, b),
        1 => {
            let mut ord: Vec<usize> = (0..n).collect();
            ord.sort_by(|&i, &j| {
                current[i]
                    .cmp(&current[j])
                    .then(p.spec.macros[i].id.cmp(&p.spec.macros[j].id))
            });
            let moved = ord.remove(a);
            ord.insert(b, moved);
            legalize(p, &ord, &tiers)
        }
        _ => {
            let mut cand = current.to_vec();
            let sz = p.sizes[a];
            let dir = if rng.index(2) == 0 { -1 } else { 1 };
            if rng.index(2) == 0 {
                cand[a].x = (cand[a].x + dir * sz.w).clamp(0, p.die.w - sz.w);
            } else {
                cand[a].y = (cand[a].y + dir * sz.h).clamp(0, p.die.h - sz.h);
            }
            p.check(&cand).ok().map(|_| cand)
        }
    }
}

#[doc = "Run naive row-major, genuine 2D FM min-cut, and ETG convex-hull floorplan passes and compare honestly."]
pub fn run_floorplan_comparison(spec: &HypergraphSpec) -> Result<FloorplanComparison> {
    let p = Problem::new(spec)?;
    let n = p.sizes.len();
    let naive_order: Vec<usize> = (0..n).collect();
    let naive_tiers = initial_naive_tiers(&p);
    let naive_sites = legalize(&p, &naive_order, &naive_tiers).ok_or(EtgError::NoPacking)?;

    let fm = fm_2d_floorplan(&p, legalize).ok_or(EtgError::NoPacking)?;
    let naive = p.placement(&naive_sites, Some(&fm.root_side))?;
    let mincut_2way = p.placement(&fm.sites, Some(&fm.root_side))?;
    let mincut_blindspots = p.blindspots_for_cut(&fm.sites, &fm.root_side)?;

    let k3_indices: Vec<usize> = p
        .edges
        .iter()
        .enumerate()
        .filter(|(_, m)| m.len() >= 3)
        .map(|(i, _)| i)
        .collect();

    let (mut best_sites, mut best_cost) = if mincut_2way.total_cost < naive.total_cost {
        (fm.sites.clone(), mincut_2way.total_cost)
    } else {
        (naive_sites.clone(), naive.total_cost)
    };
    let mut current = best_sites.clone();
    let mut cur_cost = best_cost;
    let init_cost = best_cost.max(1.0);
    let mut rng = Rng(spec.seed);
    let mut attempts = 0_usize;
    let reset_step = (spec.iterations / 4) * 3;

    for step in 0..spec.iterations {
        attempts += 1;
        if n < 2 {
            break;
        }
        if step == reset_step {
            current.clone_from(&best_sites);
            cur_cost = best_cost;
        }
        let Some(next_sites) = propose_move(&p, &k3_indices, &current, &mut rng) else {
            continue;
        };
        let (_, next_cost, _) = p.score_with_cut(&next_sites, Some(&fm.root_side))?;
        let next_q = (next_cost * 1e6).round() as i128;
        let best_q = (best_cost * 1e6).round() as i128;
        let cur_q = (cur_cost * 1e6).round() as i128;
        if next_q < best_q {
            best_cost = next_cost;
            best_sites.clone_from(&next_sites);
        }
        let progress = step as f64 / spec.iterations as f64;
        let temp = 0.06 * init_cost * (1.0 - progress / 0.80).max(0.0);
        let draw = rng.next() as f64 / u64::MAX as f64;
        if next_q <= cur_q || (temp > 0.0 && draw < (((cur_q - next_q) as f64 * 1e-6) / temp).exp())
        {
            current = next_sites;
            cur_cost = next_cost;
        }
    }

    let etg_optimized = p.placement(&best_sites, Some(&fm.root_side))?;
    verify_placement(spec, &naive.origins)?;
    verify_placement(spec, &mincut_2way.origins)?;
    verify_placement(spec, &etg_optimized.origins)?;

    let escape_ctx = EscapeContext {
        vdd_v: spec.vdd_v,
        wire_cap_ff_per_um: spec.wire_cap_ff_per_um,
        wire_r_ohm_per_um: spec.wire_r_ohm_per_um,
        link_rules: SpatialLinkRules::default(),
        silicon: spec.silicon,
    };
    let mut escape_tradeoffs = Vec::new();
    for &idx in &k3_indices {
        let he = &spec.hyperedges[idx];
        let pts: Vec<Point2D> = p.edges[idx]
            .iter()
            .map(|&i| p.centre(i, best_sites[i]))
            .collect();
        escape_tradeoffs.push(analyze_escape_tradeoff(
            &he.id,
            &pts,
            he.bit_width,
            &escape_ctx,
        )?);
    }
    let escape_summary = summarize_escape_tradeoffs(&escape_tradeoffs);

    let pct_drop = |before: f64, after: f64| {
        if before > 1e-12 {
            100.0 * (1.0 - after / before)
        } else {
            0.0
        }
    };

    Ok(FloorplanComparison {
        name: spec.name.clone(),
        macro_count: n,
        hyperedge_count: spec.hyperedges.len(),
        k3_hyperedge_count: k3_indices.len(),
        k3_etg_reduction_vs_naive_pct: pct_drop(
            naive.metrics.k3_etg_bit_um,
            etg_optimized.metrics.k3_etg_bit_um,
        ),
        k3_etg_reduction_vs_mincut_pct: pct_drop(
            mincut_2way.metrics.k3_etg_bit_um,
            etg_optimized.metrics.k3_etg_bit_um,
        ),
        k3_hpwl_reduction_vs_mincut_pct: pct_drop(
            mincut_2way.metrics.k3_hpwl_bit_um,
            etg_optimized.metrics.k3_hpwl_bit_um,
        ),
        naive,
        mincut_2way,
        etg_optimized,
        mincut_blindspots,
        escape_tradeoffs,
        escape_summary,
        iterations: attempts,
    })
}
