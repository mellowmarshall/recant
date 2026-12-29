#![doc = "ETG k-way convex-hull hypergraph floorplan pass versus classical 2-way min-cut and naive baselines."]

use std::collections::BTreeMap;

use crate::spatial_links::SpatialLinkRules;

use super::grid_eval::{BlindspotNet, HypergraphPlacement, Problem, Site, verify_placement};
use super::hull::{EscapeTradeoff, Point2D, analyze_escape_tradeoff};
use super::{EtgError, HypergraphSpec, MAX_TIERS, Result};

#[doc = "Head-to-head comparison of naive, classical 2-way min-cut, and ETG convex-hull floorplans."]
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
    #[doc = "Classical recursive 2-way min-cut (FM/KL) floorplan baseline."]
    pub mincut_2way: HypergraphPlacement,
    #[doc = "ETG k-way convex-hull perimeter floorplan pass result."]
    pub etg_optimized: HypergraphPlacement,
    #[doc = "Percent reduction in k >= 3 ETG wire capacity versus naive placement."]
    pub k3_etg_reduction_vs_naive_pct: f64,
    #[doc = "Percent reduction in k >= 3 ETG wire capacity versus classical 2-way min-cut."]
    pub k3_etg_reduction_vs_mincut_pct: f64,
    #[doc = "Concrete k >= 3 congestion blind-spot nets identified on the 2-way min-cut placement."]
    pub mincut_blindspots: Vec<BlindspotNet>,
    #[doc = "Per-net 3D TSV / photonic WDM escape vs local copy-gate trade-off analyses on k >= 3 nets."]
    pub escape_tradeoffs: Vec<EscapeTradeoff>,
    #[doc = "Number of proposals evaluated by the ETG pass."]
    pub iterations: usize,
}

#[derive(Clone, Copy, Default)]
struct Row {
    x: i64,
    y: i64,
    h: i64,
}

fn legalize(p: &Problem<'_>, order: &[usize], tiers: &[u8]) -> Option<Vec<Site>> {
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

fn kl_2way_bisect(p: &Problem<'_>, nodes: &[usize]) -> (Vec<usize>, Vec<usize>) {
    let half = nodes.len() / 2;
    let mut side = BTreeMap::new();
    for (pos, &u) in nodes.iter().enumerate() {
        side.insert(u, pos >= half);
    }
    let cut_cost = |s: &BTreeMap<usize, bool>| -> u64 {
        let mut total = 0_u64;
        for (he, members) in p.spec.hyperedges.iter().zip(&p.edges) {
            let (mut has_l, mut has_r) = (false, false);
            for &m in members {
                if let Some(&b) = s.get(&m) {
                    if b {
                        has_r = true;
                    } else {
                        has_l = true;
                    }
                }
            }
            if has_l && has_r {
                total += u64::from(he.bit_width);
            }
        }
        total
    };
    let mut best_cut = cut_cost(&side);
    let mut improved = true;
    let mut passes = 0;
    while improved && passes < 8 {
        improved = false;
        passes += 1;
        let left: Vec<usize> = nodes.iter().copied().filter(|u| !side[u]).collect();
        let right: Vec<usize> = nodes.iter().copied().filter(|u| side[u]).collect();
        'outer: for &a in &left {
            for &b in &right {
                side.insert(a, true);
                side.insert(b, false);
                let c = cut_cost(&side);
                if c < best_cut {
                    best_cut = c;
                    improved = true;
                    break 'outer;
                }
                side.insert(a, false);
                side.insert(b, true);
            }
        }
    }
    let left: Vec<usize> = nodes.iter().copied().filter(|u| !side[u]).collect();
    let right: Vec<usize> = nodes.iter().copied().filter(|u| side[u]).collect();
    (left, right)
}

fn recursive_mincut_order(p: &Problem<'_>, nodes: &[usize]) -> Vec<usize> {
    if nodes.len() <= 2 {
        return nodes.to_vec();
    }
    let (l, r) = kl_2way_bisect(p, nodes);
    let mut out = recursive_mincut_order(p, &l);
    out.extend(recursive_mincut_order(p, &r));
    out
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

fn swap_pair(
    p: &Problem<'_>,
    current: &[Site],
    tiers: &[u8],
    a: usize,
    b: usize,
) -> Option<Vec<Site>> {
    let mut cand = current.to_vec();
    cand[a].x = current[b].x;
    cand[a].y = current[b].y;
    cand[b].x = current[a].x;
    cand[b].y = current[a].y;
    if p.check(&cand).is_ok() {
        return Some(cand);
    }
    let mut ord: Vec<usize> = (0..current.len()).collect();
    ord.sort_by_key(|&i| current[i]);
    let pa = ord.iter().position(|&x| x == a).unwrap();
    let pb = ord.iter().position(|&x| x == b).unwrap();
    ord.swap(pa, pb);
    legalize(p, &ord, tiers)
}

fn propose_move(
    p: &Problem<'_>,
    k3_indices: &[usize],
    current: &[Site],
    tiers: &[u8],
    rng: &mut Rng,
) -> Option<Vec<Site>> {
    let n = current.len();
    if !k3_indices.is_empty() && rng.index(2) == 0 {
        let edge_idx = k3_indices[rng.index(k3_indices.len())];
        let members = &p.edges[edge_idx];
        let centres: Vec<Point2D> = (0..n).map(|i| p.centre(i, current[i])).collect();
        let cx = members.iter().map(|&i| centres[i].x_um).sum::<f64>() / members.len() as f64;
        let cy = members.iter().map(|&i| centres[i].y_um).sum::<f64>() / members.len() as f64;
        let hub = Point2D::new(cx, cy);
        let far = *members
            .iter()
            .max_by(|&&i, &&j| centres[i].dist(hub).total_cmp(&centres[j].dist(hub)))
            .unwrap();
        let mut best_target = far;
        let mut best_d = f64::INFINITY;
        for (j, &c) in centres.iter().enumerate() {
            if j == far || members.contains(&j) {
                continue;
            }
            let d = c.dist(hub);
            if d < best_d {
                best_d = d;
                best_target = j;
            }
        }
        if best_target != far {
            return swap_pair(p, current, tiers, far, best_target);
        }
    }
    let a = rng.index(n);
    let b = (a + 1 + rng.index(n - 1)) % n;
    match rng.index(3) {
        0 => swap_pair(p, current, tiers, a, b),
        1 => {
            let mut ord: Vec<usize> = (0..n).collect();
            ord.sort_by_key(|&i| current[i]);
            let moved = ord.remove(a);
            ord.insert(b, moved);
            legalize(p, &ord, tiers)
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

#[doc = "Run naive, classical 2-way min-cut, and ETG convex-hull floorplan passes and compare quantitatively."]
pub fn run_floorplan_comparison(spec: &HypergraphSpec) -> Result<FloorplanComparison> {
    let p = Problem::new(spec)?;
    let n = p.sizes.len();
    let tiers: Vec<u8> = spec
        .macros
        .iter()
        .map(|m| m.fixed_tier.unwrap_or(0))
        .collect();
    let naive_order: Vec<usize> = (0..n).collect();
    let naive_sites = legalize(&p, &naive_order, &tiers).ok_or(EtgError::NoPacking)?;
    let naive = p.placement(&naive_sites)?;

    let mc_order = recursive_mincut_order(&p, &naive_order);
    let mc_sites = legalize(&p, &mc_order, &tiers).unwrap_or_else(|| naive_sites.clone());
    let mincut_2way = p.placement(&mc_sites)?;
    let mincut_blindspots = p.blindspots(&mc_sites)?;

    let k3_indices: Vec<usize> = p
        .edges
        .iter()
        .enumerate()
        .filter(|(_, m)| m.len() >= 3)
        .map(|(i, _)| i)
        .collect();

    let (mut best_sites, mut best_cost) = if mincut_2way.total_cost < naive.total_cost {
        (mc_sites.clone(), mincut_2way.total_cost)
    } else {
        (naive_sites.clone(), naive.total_cost)
    };
    let mut current = best_sites.clone();
    let mut cur_cost = best_cost;
    let init_cost = best_cost.max(1.0);
    let mut rng = Rng(spec.seed);
    let mut attempts = 0_usize;

    for step in 0..spec.iterations {
        attempts += 1;
        if n < 2 {
            break;
        }
        if step == spec.iterations * 3 / 4 {
            current.clone_from(&best_sites);
            cur_cost = best_cost;
        }
        let Some(next_sites) = propose_move(&p, &k3_indices, &current, &tiers, &mut rng) else {
            continue;
        };
        let (_, next_cost) = p.score(&next_sites)?;
        if next_cost < best_cost {
            best_cost = next_cost;
            best_sites.clone_from(&next_sites);
        }
        let progress = step as f64 / spec.iterations as f64;
        let temp = 0.06 * init_cost * (1.0 - progress / 0.80).max(0.0);
        if next_cost <= cur_cost
            || (temp > 0.0
                && (rng.next() as f64 / u64::MAX as f64) < ((cur_cost - next_cost) / temp).exp())
        {
            current = next_sites;
            cur_cost = next_cost;
        }
    }

    let etg_optimized = p.placement(&best_sites)?;
    verify_placement(spec, &naive.origins)?;
    verify_placement(spec, &mincut_2way.origins)?;
    verify_placement(spec, &etg_optimized.origins)?;

    let link_rules = SpatialLinkRules::default();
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
            &link_rules,
        )?);
    }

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
        naive,
        mincut_2way,
        etg_optimized,
        mincut_blindspots,
        escape_tradeoffs,
        iterations: attempts,
    })
}
