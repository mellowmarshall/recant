//! Deterministic adiabatic beam/list scheduler over barrier-free segments of
//! [`crate::sched::dag::Dag`] (issues #879, #27, #36).

use crate::sched::SchedConfig;
use crate::sched::dag::{Dag, Island};
use recant_mir::ir::Block;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::ops::Range;

/// Adiabatic dual-issue and capacitance-spreading score of a block or segment
/// schedule (UNCALIBRATED `[I]` capacitance weights until `#23` closes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScheduleScore {
    /// Greedy Invariant-9 pairs without shared backend scratch temporaries.
    pub clean_pairs: usize,
    /// All greedy Invariant-9 dual-issue pairs.
    pub pairs: usize,
    /// Peak active capacitance weight in any single issue slot.
    pub peak_load: u32,
    /// Sum of squared per-slot active capacitance weights (variance proxy).
    pub load_sq_sum: u64,
    /// Co-bundled or back-to-back collisions of identical heavy sub-islands.
    pub heavy_collisions: usize,
}

impl ScheduleScore {
    /// Rank key where smaller tuples are strictly better.
    pub(crate) fn rank_key(self) -> (Reverse<usize>, Reverse<usize>, u32, usize, u64) {
        (
            Reverse(self.clean_pairs),
            Reverse(self.pairs),
            self.peak_load,
            self.heavy_collisions,
            self.load_sq_sum,
        )
    }

    /// True when `self` is strictly better than `other`.
    pub fn is_better_than(self, other: ScheduleScore) -> bool {
        self.rank_key() < other.rank_key()
    }

    /// Evaluate the greedy left-to-right dual-issue score of `order` on `dag`.
    pub fn of_order(dag: &Dag, order: &[usize]) -> ScheduleScore {
        let mut score = ScheduleScore::default();
        let mut prev_heavy: Option<Island> = None;
        let mut i = 0;
        while i < order.len() {
            let u = order[i];
            if i + 1 < order.len() && dag.can_pair(u, order[i + 1]) {
                let v = order[i + 1];
                prev_heavy = score.record_pair(dag, u, v, prev_heavy);
                i += 2;
            } else {
                prev_heavy = score.record_single(dag, u, prev_heavy);
                i += 1;
            }
        }
        score
    }

    fn record_pair(
        &mut self,
        dag: &Dag,
        u: usize,
        v: usize,
        prev_heavy: Option<Island>,
    ) -> Option<Island> {
        let (iu, iv) = (dag.nodes[u].island, dag.nodes[v].island);
        self.pairs += 1;
        if dag.clean_pair(u, v) {
            self.clean_pairs += 1;
        }
        let load = iu.weight() + iv.weight();
        if iu == iv && iu.is_heavy() {
            self.heavy_collisions += 1;
        }
        if let Some(prev) = prev_heavy
            && ((iu.is_heavy() && iu == prev) || (iv.is_heavy() && iv == prev))
        {
            self.heavy_collisions += 1;
        }
        self.peak_load = self.peak_load.max(load);
        self.load_sq_sum = self
            .load_sq_sum
            .saturating_add(u64::from(load) * u64::from(load));
        let heaviest = if iu.weight() >= iv.weight() { iu } else { iv };
        heaviest.is_heavy().then_some(heaviest)
    }

    fn record_single(&mut self, dag: &Dag, u: usize, prev_heavy: Option<Island>) -> Option<Island> {
        let iu = dag.nodes[u].island;
        let load = iu.weight();
        if iu.is_heavy() && prev_heavy == Some(iu) {
            self.heavy_collisions += 1;
        }
        self.peak_load = self.peak_load.max(load);
        self.load_sq_sum = self
            .load_sq_sum
            .saturating_add(u64::from(load) * u64::from(load));
        iu.is_heavy().then_some(iu)
    }
}

#[derive(Clone)]
struct BeamState {
    order: Vec<usize>,
    done: Vec<bool>,
    in_deg: Vec<usize>,
    open: Option<usize>,
    prev_heavy: Option<Island>,
    score: ScheduleScore,
}

impl BeamState {
    fn closed_score(&self, dag: &Dag) -> ScheduleScore {
        let mut s = self.score;
        if let Some(u) = self.open {
            s.record_single(dag, u, self.prev_heavy);
        }
        s
    }

    /// Admissible lower bound on final `peak_load` given remaining unscheduled
    /// instructions (and any open lane-0 slot), preventing the beam from
    /// deferring heavy sub-islands (`Mul`, `Mem`) to the end of a segment.
    fn beam_rank(&self, dag: &Dag, lo: usize) -> (Reverse<usize>, Reverse<usize>, u32, usize, u64) {
        let s = self.closed_score(dag);
        let mut rem: Vec<u32> = self
            .done
            .iter()
            .enumerate()
            .filter(|(_, d)| !**d)
            .map(|(l, _)| dag.nodes[lo + l].island.weight())
            .collect();
        if let Some(u) = self.open {
            rem.push(dag.nodes[u].island.weight());
        }
        rem.sort_unstable();
        let r = rem.len();
        let rem_peak = if r == 0 {
            0
        } else if r.is_multiple_of(2) {
            (0..r / 2)
                .map(|j| rem[j] + rem[r - 1 - j])
                .max()
                .unwrap_or(0)
        } else {
            let unpaired_heavy = rem[r - 1];
            let paired = (0..(r - 1) / 2)
                .map(|j| rem[j] + rem[r - 2 - j])
                .max()
                .unwrap_or(0);
            unpaired_heavy.max(paired)
        };
        let est_peak = self.score.peak_load.max(rem_peak);
        (
            Reverse(s.clean_pairs),
            Reverse(s.pairs),
            est_peak,
            s.heavy_collisions,
            s.load_sq_sum,
        )
    }

    fn advance(&self, dag: &Dag, lo: usize, local_succs: &[Vec<usize>], local: usize) -> BeamState {
        let g = lo + local;
        let mut order = self.order.clone();
        order.push(g);
        let mut done = self.done.clone();
        done[local] = true;
        let mut in_deg = self.in_deg.clone();
        for &s in &local_succs[local] {
            in_deg[s] -= 1;
        }
        let mut score = self.score;
        let mut prev_heavy = self.prev_heavy;
        let open = match self.open {
            Some(u) if dag.can_pair(u, g) => {
                prev_heavy = score.record_pair(dag, u, g, prev_heavy);
                None
            }
            Some(u) => {
                prev_heavy = score.record_single(dag, u, prev_heavy);
                Some(g)
            }
            None => Some(g),
        };
        BeamState {
            order,
            done,
            in_deg,
            open,
            prev_heavy,
            score,
        }
    }
}

/// Pick a bounded, deterministic set of ready local indices to expand from `st`.
fn pick_candidates(dag: &Dag, lo: usize, st: &BeamState, ready: &[usize]) -> Vec<usize> {
    const BRANCH_LIMIT: usize = 6;
    if ready.len() <= BRANCH_LIMIT {
        return ready.to_vec();
    }
    let mut ranked = ready.to_vec();
    let mut picked = Vec::with_capacity(BRANCH_LIMIT);
    match st.open {
        Some(u) => {
            let iu = dag.nodes[u].island;
            ranked.sort_by_key(|&l| {
                let v = lo + l;
                let iv = dag.nodes[v].island;
                let same_heavy = iu == iv && iu.is_heavy();
                (
                    !dag.clean_pair(u, v),
                    !dag.can_pair(u, v),
                    same_heavy,
                    iu.weight() + iv.weight(),
                    Reverse(dag.nodes[v].height),
                    l,
                )
            });
            picked.extend(ranked.iter().take(4).copied());
        }
        None => {
            ranked.sort_by_key(|&l| {
                let v = lo + l;
                let has_clean = ready.iter().any(|&o| o != l && dag.clean_pair(v, lo + o));
                let has_pair = ready.iter().any(|&o| o != l && dag.can_pair(v, lo + o));
                (
                    !has_clean,
                    !has_pair,
                    Reverse(dag.nodes[v].height),
                    Reverse(dag.nodes[v].island.weight()),
                    l,
                )
            });
            picked.extend(ranked.iter().take(4).copied());
        }
    }
    for &l in ready {
        if picked.len() >= BRANCH_LIMIT {
            break;
        }
        if !picked.contains(&l) {
            picked.push(l);
        }
    }
    picked
}

/// Schedule one contiguous barrier-free segment `range` of `dag`.
fn schedule_segment(dag: &Dag, range: Range<usize>, cfg: &SchedConfig) -> Vec<usize> {
    let lo = range.start;
    let hi = range.end;
    let m = hi - lo;
    let orig: Vec<usize> = (lo..hi).collect();
    if m <= 1 {
        return orig;
    }

    let mut init_in_deg = vec![0usize; m];
    let mut local_succs: Vec<Vec<usize>> = vec![Vec::new(); m];
    for (local, succs) in local_succs.iter_mut().enumerate() {
        let g = lo + local;
        for &s in &dag.nodes[g].succs {
            if s >= lo && s < hi {
                succs.push(s - lo);
                init_in_deg[s - lo] += 1;
            }
        }
    }

    let width = if m <= cfg.max_beam_segment {
        cfg.beam_width.max(1)
    } else {
        cfg.large_beam_width.max(1)
    };

    let mut beam = vec![BeamState {
        order: Vec::with_capacity(m),
        done: vec![false; m],
        in_deg: init_in_deg,
        open: None,
        prev_heavy: None,
        score: ScheduleScore::default(),
    }];

    for _ in 0..m {
        let mut next: Vec<BeamState> = Vec::new();
        for st in &beam {
            let mut ready: Vec<usize> = (0..m)
                .filter(|&l| !st.done[l] && st.in_deg[l] == 0)
                .collect();
            ready.sort_by_key(|&l| (Reverse(dag.nodes[lo + l].height), l));
            for l in pick_candidates(dag, lo, st, &ready) {
                next.push(st.advance(dag, lo, &local_succs, l));
            }
        }
        let mut best_by_key: HashMap<(Vec<bool>, Option<usize>), usize> =
            HashMap::with_capacity(next.len());
        let mut dedup: Vec<BeamState> = Vec::with_capacity(next.len());
        for cand in next {
            let key = (cand.done.clone(), cand.open);
            let cand_rank = (cand.beam_rank(dag, lo), cand.order.clone());
            match best_by_key.get(&key).copied() {
                Some(idx) => {
                    let prev_rank = (dedup[idx].beam_rank(dag, lo), dedup[idx].order.clone());
                    if cand_rank < prev_rank {
                        dedup[idx] = cand;
                    }
                }
                None => {
                    let idx = dedup.len();
                    best_by_key.insert(key, idx);
                    dedup.push(cand);
                }
            }
        }
        dedup.sort_by(|a, b| {
            a.beam_rank(dag, lo)
                .cmp(&b.beam_rank(dag, lo))
                .then_with(|| a.order.cmp(&b.order))
        });
        dedup.truncate(width);
        beam = dedup;
    }

    let orig_score = ScheduleScore::of_order(dag, &orig);
    let best = beam
        .into_iter()
        .min_by(|a, b| {
            ScheduleScore::of_order(dag, &a.order)
                .rank_key()
                .cmp(&ScheduleScore::of_order(dag, &b.order).rank_key())
                .then_with(|| a.order.cmp(&b.order))
        })
        .map(|s| s.order)
        .unwrap_or_else(|| orig.clone());

    let best_score = ScheduleScore::of_order(dag, &best);
    if best_score.is_better_than(orig_score) {
        best
    } else {
        orig
    }
}

/// Schedule one basic block, returning `(order, score_before, score_after)`.
///
/// The returned `order` is guaranteed to satisfy [`Dag::verify_order`] and is
/// the identity `0..b.body.len()` whenever no strictly better order is found.
pub fn schedule_block(b: &Block, cfg: &SchedConfig) -> (Vec<usize>, ScheduleScore, ScheduleScore) {
    let dag = Dag::build(b);
    let n = b.body.len();
    let orig: Vec<usize> = (0..n).collect();
    let before = ScheduleScore::of_order(&dag, &orig);
    if n <= 1 {
        return (orig, before, before);
    }

    let mut order = Vec::with_capacity(n);
    let mut cursor = 0usize;
    for seg in dag.segments() {
        while cursor < seg.start {
            order.push(cursor);
            cursor += 1;
        }
        order.extend(schedule_segment(&dag, seg.clone(), cfg));
        cursor = seg.end;
    }
    while cursor < n {
        order.push(cursor);
        cursor += 1;
    }

    if dag.verify_order(&order).is_err() {
        return (orig, before, before);
    }
    let after = ScheduleScore::of_order(&dag, &order);
    if after.is_better_than(before) {
        (order, before, after)
    } else {
        (orig, before, before)
    }
}
