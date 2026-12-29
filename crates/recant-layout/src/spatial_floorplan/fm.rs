#![doc = "Multi-start Fiduccia-Mattheyses (FM) hypergraph bipartitioner with terminal propagation and deadlock-free balance."]

use std::collections::VecDeque;

use super::fm_balance::{TierBound, balanced_from_order, imbalance};
use super::fm_pass::refine_start;
use super::{FloorplanError, MAX_TIERS, Result};

#[doc = "Maximum multi-start initializations permitted per FM bipartition."]
pub const MAX_FM_STARTS: usize = 64;
#[doc = "Maximum FM passes permitted per start."]
pub const MAX_FM_PASSES: usize = 256;
#[doc = "Maximum balance tolerance in basis points (100%)."]
pub const MAX_BALANCE_TOL_BPS: u32 = 10_000;

#[doc = "Weighted hyperedge over local movable indices with optional fixed boundary pins."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FmHyperedge {
    #[doc = "Distinct movable node indices in `0..node_areas.len()`."]
    pub nodes: Vec<usize>,
    #[doc = "Positive integer cut weight."]
    pub weight: i128,
    #[doc = "Fixed terminal-propagation pin on side 0 (left/bottom)."]
    pub fixed0: bool,
    #[doc = "Fixed terminal-propagation pin on side 1 (right/top)."]
    pub fixed1: bool,
}

#[doc = "Input hypergraph for one 2-way FM bipartition."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FmGraph {
    #[doc = "Positive integer area per movable node."]
    pub node_areas: Vec<i128>,
    #[doc = "Per-node tier in `{0, 1}` matching `node_areas.len()` for independent per-tier balance."]
    pub node_tiers: Vec<u8>,
    #[doc = "Weighted hyperedges with terminal propagation pins."]
    pub edges: Vec<FmHyperedge>,
}

#[doc = "Controls for deterministic multi-start FM bipartitioning."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FmConfig {
    #[doc = "Balance slack in basis points in `0..=10_000` (e.g. 2000 = 20% around 50/50)."]
    pub balance_tol_bps: u32,
    #[doc = "Number of multi-start initializations to refine (`1..=MAX_FM_STARTS`)."]
    pub multi_starts: usize,
    #[doc = "Maximum FM passes per start (`0..=MAX_FM_PASSES`; `0` executes zero moves)."]
    pub max_passes: usize,
    #[doc = "Deterministic PRNG seed."]
    pub seed: u64,
}

impl Default for FmConfig {
    fn default() -> Self {
        Self {
            balance_tol_bps: 2_000,
            multi_starts: 8,
            max_passes: 16,
            seed: 2028,
        }
    }
}

#[doc = "Result of deterministic multi-start FM bipartitioning."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FmResult {
    #[doc = "Assigned side per node (`false` = side 0, `true` = side 1)."]
    pub side: Vec<bool>,
    #[doc = "Weighted cut of the initial balanced split before FM passes."]
    pub initial_cut: i128,
    #[doc = "Weighted cut of the returned best split (including permanently cut fixed-pin edges)."]
    pub final_cut: i128,
    #[doc = "Total trial moves and paired swaps executed across FM passes."]
    pub moves_applied: usize,
    #[doc = "Total improving passes committed across all starts."]
    pub improving_passes: usize,
}

#[derive(Clone, Copy)]
pub(super) struct SplitMix64(pub u64);

impl SplitMix64 {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn index(&mut self, n: usize) -> usize {
        if n <= 1 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
}

pub(super) struct ActiveEdge {
    pub nodes: Vec<usize>,
    pub weight: i128,
    pub fixed0: bool,
    pub fixed1: bool,
}

fn validate_and_build(graph: &FmGraph) -> Result<(Vec<ActiveEdge>, Vec<Vec<usize>>, i128)> {
    let n = graph.node_areas.len();
    if graph.node_tiers.len() != n {
        return Err(FloorplanError::Invalid("node_tiers"));
    }
    let mut sum_all = 0i128;
    for (&a, &t) in graph.node_areas.iter().zip(&graph.node_tiers) {
        if a <= 0 {
            return Err(FloorplanError::Invalid("node_area"));
        }
        if t >= MAX_TIERS {
            return Err(FloorplanError::TierConflict);
        }
        sum_all = sum_all
            .checked_add(a)
            .ok_or(FloorplanError::Invalid("area_overflow"))?;
    }
    sum_all
        .checked_mul(4)
        .ok_or(FloorplanError::Invalid("area_overflow"))?;

    let mut edges = Vec::new();
    let mut of = vec![Vec::new(); n];
    let mut total_w = 0i128;
    let mut const_cut = 0i128;
    for e in &graph.edges {
        if e.weight <= 0 {
            return Err(FloorplanError::Invalid("edge_weight"));
        }
        for &v in &e.nodes {
            if v >= n {
                return Err(FloorplanError::Invalid("node_index"));
            }
        }
        total_w = total_w
            .checked_add(e.weight)
            .ok_or(FloorplanError::Invalid("weight_overflow"))?;
        if e.fixed0 && e.fixed1 {
            const_cut = const_cut
                .checked_add(e.weight)
                .ok_or(FloorplanError::Invalid("weight_overflow"))?;
            continue;
        }
        let mut nodes = e.nodes.clone();
        nodes.sort_unstable();
        nodes.dedup();
        if nodes.is_empty() || (nodes.len() == 1 && !e.fixed0 && !e.fixed1) {
            continue;
        }
        let eid = edges.len();
        for &v in &nodes {
            of[v].push(eid);
        }
        edges.push(ActiveEdge {
            nodes,
            weight: e.weight,
            fixed0: e.fixed0,
            fixed1: e.fixed1,
        });
    }
    total_w
        .checked_mul(4)
        .ok_or(FloorplanError::Invalid("weight_overflow"))?;
    Ok((edges, of, const_cut))
}

fn cut_of(side: &[bool], edges: &[ActiveEdge], const_cut: i128) -> i128 {
    let mut total = const_cut;
    for e in edges {
        let mut has0 = e.fixed0;
        let mut has1 = e.fixed1;
        for &v in &e.nodes {
            if side[v] {
                has1 = true;
            } else {
                has0 = true;
            }
            if has0 && has1 {
                total += e.weight;
                break;
            }
        }
    }
    total
}

fn terminal_bias_order(n: usize, edges: &[ActiveEdge], of: &[Vec<usize>]) -> Vec<usize> {
    let mut bias = vec![0i128; n];
    for v in 0..n {
        for &eid in &of[v] {
            let e = &edges[eid];
            if e.fixed0 && !e.fixed1 {
                bias[v] -= e.weight;
            } else if e.fixed1 && !e.fixed0 {
                bias[v] += e.weight;
            }
        }
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&v| (bias[v], v));
    order
}

fn bfs_order(n: usize, edges: &[ActiveEdge], of: &[Vec<usize>], start: usize) -> Vec<usize> {
    let mut seen = vec![false; n];
    let mut order = Vec::with_capacity(n);
    let mut q = VecDeque::new();
    for root in std::iter::once(start % n).chain(0..n) {
        if seen[root] {
            continue;
        }
        seen[root] = true;
        q.push_back(root);
        while let Some(u) = q.pop_front() {
            order.push(u);
            for &eid in &of[u] {
                for &v in &edges[eid].nodes {
                    if !seen[v] {
                        seen[v] = true;
                        q.push_back(v);
                    }
                }
            }
        }
    }
    order
}

#[doc = "Run deterministic multi-start FM bipartitioning with terminal propagation, strict balance enforcement, and fail-closed validation."]
pub fn bipartition_fm(graph: &FmGraph, config: &FmConfig) -> Result<FmResult> {
    if config.multi_starts == 0 {
        return Err(FloorplanError::Invalid("multi_starts"));
    }
    if config.multi_starts > MAX_FM_STARTS {
        return Err(FloorplanError::Limit("multi_starts"));
    }
    if config.max_passes > MAX_FM_PASSES {
        return Err(FloorplanError::Limit("max_passes"));
    }
    if config.balance_tol_bps > MAX_BALANCE_TOL_BPS {
        return Err(FloorplanError::Invalid("balance_tol_bps"));
    }
    let (edges, of, const_cut) = validate_and_build(graph)?;
    let n = graph.node_areas.len();
    if n == 0 {
        return Ok(FmResult {
            side: Vec::new(),
            initial_cut: const_cut,
            final_cut: const_cut,
            moves_applied: 0,
            improving_passes: 0,
        });
    }
    let tiers = &graph.node_tiers;
    let bounds = [
        TierBound::from_nodes(&graph.node_areas, tiers, 0, config.balance_tol_bps)?,
        TierBound::from_nodes(&graph.node_areas, tiers, 1, config.balance_tol_bps)?,
    ];
    let nat_order: Vec<usize> = (0..n).collect();
    let nat_side = balanced_from_order(&nat_order, &graph.node_areas, tiers, &bounds);
    let initial_cut = cut_of(&nat_side, &edges, const_cut);

    if n == 1 {
        let mut best_side = vec![false];
        let mut best_cut = initial_cut;
        let mut moves = 0;
        if config.max_passes > 0 {
            let alt = vec![true];
            let alt_cut = cut_of(&alt, &edges, const_cut);
            if alt_cut < best_cut {
                best_side = alt;
                best_cut = alt_cut;
                moves = 1;
            }
        }
        return Ok(FmResult {
            side: best_side,
            initial_cut,
            final_cut: best_cut,
            moves_applied: moves,
            improving_passes: usize::from(moves > 0),
        });
    }

    let mut rng = SplitMix64(config.seed ^ (n as u64).wrapping_mul(0x517c_c1b7_2722_0a95));
    let starts = config.multi_starts;
    let bfs_slots = starts.saturating_sub(2) / 2;
    let mut best_side = Vec::new();
    let mut best_cut = i128::MAX;
    let mut best_imb = i128::MAX;
    let mut total_moves = 0usize;
    let mut total_improving = 0usize;

    for s_idx in 0..starts {
        let init = if s_idx == 0 {
            nat_side.clone()
        } else if s_idx == 1 {
            let ord = terminal_bias_order(n, &edges, &of);
            balanced_from_order(&ord, &graph.node_areas, tiers, &bounds)
        } else if s_idx < 2 + bfs_slots {
            let k = s_idx - 2;
            let root = if k == 0 {
                rng.index(n)
            } else {
                (k * n / bfs_slots.max(1) + rng.index(n)) % n
            };
            let ord = bfs_order(n, &edges, &of, root);
            balanced_from_order(&ord, &graph.node_areas, tiers, &bounds)
        } else {
            let mut ord: Vec<usize> = (0..n).collect();
            for i in (1..n).rev() {
                ord.swap(i, rng.index(i + 1));
            }
            balanced_from_order(&ord, &graph.node_areas, tiers, &bounds)
        };
        let (cand, active_cut, moves, imp) = refine_start(
            &graph.node_areas,
            tiers,
            &bounds,
            &edges,
            &of,
            init,
            config.max_passes,
        );
        let cut = active_cut + const_cut;
        total_moves += moves;
        total_improving += imp;
        let imb = imbalance(&cand, &graph.node_areas, tiers, &bounds);
        if best_side.is_empty()
            || cut < best_cut
            || (cut == best_cut && (imb < best_imb || (imb == best_imb && cand < best_side)))
        {
            best_side = cand;
            best_cut = cut;
            best_imb = imb;
        }
    }

    Ok(FmResult {
        side: best_side,
        initial_cut,
        final_cut: best_cut,
        moves_applied: total_moves,
        improving_passes: total_improving,
    })
}
