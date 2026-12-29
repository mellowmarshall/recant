#![doc = "Multi-start Fiduccia-Mattheyses (FM) hypergraph bipartitioner with terminal propagation and deadlock-free balance."]

use std::collections::VecDeque;

use super::fm_pass::refine_start;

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
    #[doc = "Per-node tier in `{0, 1}` for independent per-tier balance."]
    pub node_tiers: Vec<u8>,
    #[doc = "Weighted hyperedges with terminal propagation pins."]
    pub edges: Vec<FmHyperedge>,
}

#[doc = "Controls for deterministic multi-start FM bipartitioning."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FmConfig {
    #[doc = "Balance slack in basis points (e.g. 2000 = 20% around 50/50)."]
    pub balance_tol_bps: u32,
    #[doc = "Number of multi-start initializations to refine."]
    pub multi_starts: usize,
    #[doc = "Maximum FM passes per start."]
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
    #[doc = "Weighted cut of the returned best split."]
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

#[derive(Clone, Copy, Default)]
pub(super) struct TierBound {
    pub count: usize,
    pub lo_count: usize,
    pub hi_count: usize,
    pub total_area: i128,
    pub lo_area: i128,
    pub hi_area: i128,
}

impl TierBound {
    pub(super) fn from_nodes(areas: &[i128], tiers: &[u8], target: u8, tol_bps: u32) -> Self {
        let mut count = 0usize;
        let mut total_area = 0i128;
        let mut max_area = 0i128;
        let mut min_area = i128::MAX;
        for (&a, &t) in areas.iter().zip(tiers) {
            if t == target {
                let pos = a.max(1);
                count += 1;
                total_area += pos;
                max_area = max_area.max(pos);
                min_area = min_area.min(pos);
            }
        }
        if count <= 1 {
            return Self {
                count,
                lo_count: 0,
                hi_count: count,
                total_area,
                lo_area: 0,
                hi_area: total_area,
            };
        }
        let tol = i128::from(tol_bps.clamp(100, 4_500));
        let count_slack = ((i128::try_from(count).unwrap_or(0) * tol + 9_999) / 10_000).max(1);
        let cs = usize::try_from(count_slack).unwrap_or(1);
        let lo_count = (count / 2).saturating_sub(cs).max(1);
        let hi_count = (count - lo_count).min(count - 1).max(lo_count);
        let area_slack = ((total_area * tol + 9_999) / 10_000).max(max_area);
        let half = total_area / 2;
        let lo_area = (half - area_slack).max(min_area);
        let hi_area = (total_area - half + area_slack)
            .min(total_area - min_area)
            .max(lo_area);
        Self {
            count,
            lo_count,
            hi_count,
            total_area,
            lo_area,
            hi_area,
        }
    }

    pub(super) fn allows(self, count1: usize, area1: i128) -> bool {
        if self.count <= 1 {
            return true;
        }
        (self.lo_count..=self.hi_count).contains(&count1)
            && (self.lo_area..=self.hi_area).contains(&area1)
    }
}

pub(super) struct ActiveEdge {
    pub nodes: Vec<usize>,
    pub weight: i128,
    pub fixed0: bool,
    pub fixed1: bool,
}

fn active_incidence(graph: &FmGraph) -> (Vec<ActiveEdge>, Vec<Vec<usize>>) {
    let n = graph.node_areas.len();
    let mut edges = Vec::new();
    let mut of = vec![Vec::new(); n];
    for e in &graph.edges {
        if e.weight <= 0 || (e.fixed0 && e.fixed1) {
            continue;
        }
        let mut nodes: Vec<usize> = e.nodes.iter().copied().filter(|&v| v < n).collect();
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
    (edges, of)
}

fn cut_of(side: &[bool], edges: &[ActiveEdge]) -> i128 {
    let mut total = 0i128;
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

fn imbalance(side: &[bool], areas: &[i128], tiers: &[u8], bounds: &[TierBound; 2]) -> i128 {
    let mut area1 = [0i128; 2];
    for i in 0..side.len() {
        if side[i] {
            area1[usize::from(tiers[i] & 1)] += areas[i].max(1);
        }
    }
    (0..2)
        .map(|t| (bounds[t].total_area - 2 * area1[t]).abs())
        .sum()
}

fn balanced_from_order(order: &[usize], areas: &[i128], tiers: &[u8]) -> Vec<bool> {
    let n = areas.len();
    let mut side = vec![false; n];
    let mut tier_nodes = [Vec::new(), Vec::new()];
    for &v in order {
        tier_nodes[usize::from(tiers[v] & 1)].push(v);
    }
    for nodes in tier_nodes {
        let m = nodes.len();
        if m <= 1 {
            continue;
        }
        let total: i128 = nodes.iter().map(|&v| areas[v].max(1)).sum();
        let half = total / 2;
        let mut acc = 0i128;
        let mut on0 = 0usize;
        for &v in &nodes {
            let a = areas[v].max(1);
            let remaining = m - on0;
            if on0 == 0 || (remaining > 1 && (acc + a - half).abs() <= (acc - half).abs()) {
                acc += a;
                on0 += 1;
            } else {
                side[v] = true;
            }
        }
        if on0 == m {
            side[*nodes.last().unwrap()] = true;
        }
    }
    side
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

#[doc = "Run deterministic multi-start FM bipartitioning with terminal propagation and deadlock-free balance."]
pub fn bipartition_fm(graph: &FmGraph, config: &FmConfig) -> FmResult {
    let n = graph.node_areas.len();
    if n == 0 {
        return FmResult {
            side: Vec::new(),
            initial_cut: 0,
            final_cut: 0,
            moves_applied: 0,
            improving_passes: 0,
        };
    }
    let tiers = if graph.node_tiers.len() == n {
        graph.node_tiers.clone()
    } else {
        vec![0; n]
    };
    let bounds = [
        TierBound::from_nodes(&graph.node_areas, &tiers, 0, config.balance_tol_bps),
        TierBound::from_nodes(&graph.node_areas, &tiers, 1, config.balance_tol_bps),
    ];
    let (edges, of) = active_incidence(graph);
    let nat_order: Vec<usize> = (0..n).collect();
    let nat_side = balanced_from_order(&nat_order, &graph.node_areas, &tiers);
    let initial_cut = cut_of(&nat_side, &edges);

    if n == 1 {
        let mut best_side = vec![false];
        let mut best_cut = cut_of(&best_side, &edges);
        let alt = vec![true];
        let alt_cut = cut_of(&alt, &edges);
        let mut moves = 0;
        if alt_cut < best_cut {
            best_side = alt;
            best_cut = alt_cut;
            moves = 1;
        }
        return FmResult {
            side: best_side,
            initial_cut,
            final_cut: best_cut,
            moves_applied: moves,
            improving_passes: usize::from(moves > 0),
        };
    }

    let mut rng = SplitMix64(config.seed ^ (n as u64).wrapping_mul(0x517c_c1b7_2722_0a95));
    let starts = config.multi_starts.max(1);
    let mut seeds: Vec<Vec<bool>> = Vec::with_capacity(starts);
    seeds.push(balanced_from_order(
        &terminal_bias_order(n, &edges, &of),
        &graph.node_areas,
        &tiers,
    ));
    if starts >= 2 {
        seeds.push(nat_side);
    }
    let bfs_slots = (starts.saturating_sub(2)) / 2;
    for k in 0..bfs_slots {
        let root = if k == 0 {
            rng.index(n)
        } else {
            (k * n / bfs_slots.max(1) + rng.index(n)) % n
        };
        let ord = bfs_order(n, &edges, &of, root);
        seeds.push(balanced_from_order(&ord, &graph.node_areas, &tiers));
    }
    while seeds.len() < starts {
        let mut ord: Vec<usize> = (0..n).collect();
        for i in (1..n).rev() {
            ord.swap(i, rng.index(i + 1));
        }
        seeds.push(balanced_from_order(&ord, &graph.node_areas, &tiers));
    }

    let mut best_side = Vec::new();
    let mut best_cut = i128::MAX;
    let mut best_imb = i128::MAX;
    let mut total_moves = 0usize;
    let mut total_improving = 0usize;

    for init in seeds {
        let (cand, cut, moves, imp) = refine_start(
            &graph.node_areas,
            &tiers,
            &bounds,
            &edges,
            &of,
            init,
            config.max_passes,
        );
        total_moves += moves;
        total_improving += imp;
        let imb = imbalance(&cand, &graph.node_areas, &tiers, &bounds);
        if best_side.is_empty()
            || cut < best_cut
            || (cut == best_cut && (imb < best_imb || (imb == best_imb && cand < best_side)))
        {
            best_side = cand;
            best_cut = cut;
            best_imb = imb;
        }
    }

    FmResult {
        side: best_side,
        initial_cut,
        final_cut: best_cut,
        moves_applied: total_moves,
        improving_passes: total_improving,
    }
}
