//! Deterministic adiabatic beam/list scheduler over barrier-free segments of
//! [`crate::sched::dag::Dag`] (issues #879, #909, #920, #941, #27, #36). Each
//! order is scored by the greedy pairing walk over the issue slots of
//! `crate::sched::issue` (calls' link fix-ups, guards' entry tests and
//! clear ops, and procedure exits).
//!
//! **Register-file reads** (issue #941). `recant-core-model::tank` charges
//! one `READ_SE` pulse per register operand that ID reads on the mid-cycle
//! phase, where it adds to the EX loads of the other barrel threads. So each
//! issue group's operand reads count ([`ScheduleScore::peak_reads`]), and a
//! schedule may raise the original order's read peak only to gain pairs:
//! the island weights alone rank a `SWAP` (two reads) below an `XORI` (one).

use crate::sched::SchedConfig;
use crate::sched::calls::Footprints;
use crate::sched::dag::{Dag, Exit, Island};
use crate::sched::issue::{
    GUARD, LINK, Op, Open, exit_op, joins, joins_clean, links_with, node_op, open_op,
};
use recant_mir::ir::Block;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::ops::Range;

/// Adiabatic dual-issue and capacitance-spreading score of a block or segment
/// schedule (UNCALIBRATED `[I]` capacitance weights: no `#23` gate criterion covers them).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScheduleScore {
    /// Greedy Invariant-9 pairs without shared backend scratch temporaries.
    pub clean_pairs: usize,
    /// All greedy Invariant-9 dual-issue pairs.
    pub pairs: usize,
    /// Peak register-file operand reads in any single issue group: the ID
    /// stage's mid-cycle `READ_SE` pulse in `recant-core-model::tank`.
    pub peak_reads: u32,
    /// Peak active capacitance weight in any single issue slot.
    pub peak_load: u32,
    /// Sum of squared per-slot active capacitance weights (variance proxy).
    pub load_sq_sum: u64,
    /// Co-bundled or back-to-back collisions of identical heavy sub-islands.
    pub heavy_collisions: usize,
}

impl ScheduleScore {
    /// Rank key where smaller tuples are strictly better, against the
    /// original order's ID-read peak `bound` and optional hard cap `read_cap`
    /// (used on guard superblocks so hoisting across an assertion never
    /// creates a 4-read ID peak above `bound.max(3)`, `#941`).
    pub(crate) fn rank_key(self, bound: u32, read_cap: Option<u32>) -> BeamRank {
        (
            read_cap.map_or(0, |c| self.peak_reads.saturating_sub(c)),
            Reverse(self.clean_pairs),
            Reverse(self.pairs),
            self.peak_reads.saturating_sub(bound),
            self.peak_load,
            self.heavy_collisions,
            self.load_sq_sum,
        )
    }

    /// True when `self` is strictly better than the original order's score
    /// `orig` ([`Self::rank_key`] against `orig`'s read peak).
    pub fn is_better_than(self, orig: ScheduleScore) -> bool {
        self.rank_key(orig.peak_reads, None) < orig.rank_key(orig.peak_reads, None)
    }

    /// Evaluate the greedy left-to-right dual-issue score of `order` on `dag`.
    pub fn of_order(dag: &Dag, order: &[usize]) -> ScheduleScore {
        let mut score = ScheduleScore::default();
        let (mut open, mut prev_heavy) = (None, None);
        for &g in order {
            (open, prev_heavy) = score.step(dag, open, prev_heavy, g);
        }
        if let Some(o) = open {
            score.finish(dag, o, prev_heavy);
        }
        score
    }

    /// [`Self::of_order`] of one emitted block of a guard superblock: entered
    /// with guard `entry`'s last clear op pending (`None`: none), and left at
    /// a final guard node, whose clear op the next block issues.
    pub fn of_stretch(dag: &Dag, entry: Option<usize>, order: &[usize]) -> ScheduleScore {
        let mut score = ScheduleScore::default();
        let (mut open, mut prev_heavy) = (entry.map(Open::Trail), None);
        for &g in order {
            (open, prev_heavy) = score.step(dag, open, prev_heavy, g);
        }
        let leaves_guard = order.last().is_some_and(|&g| dag.nodes[g].is_guard);
        if let Some(o) = open
            && !leaves_guard
        {
            score.finish(dag, o, prev_heavy);
        }
        score
    }

    /// Greedily issue node `g` after the pending lane-0 slot `open`,
    /// returning the new pending slot and last heavy sub-island.
    fn step(
        &mut self,
        dag: &Dag,
        open: Option<Open>,
        prev_heavy: Option<Island>,
        g: usize,
    ) -> (Option<Open>, Option<Island>) {
        let ig = node_op(dag, g);
        if dag.nodes[g].is_guard {
            let prev = if dag.nodes[g].guard_lead {
                // `XORI r7, 1` with the pending slot, then the branches alone.
                match open {
                    Some(Open::Instr(u)) if !links_with(dag, u) => {
                        let p = self.close(dag, Open::Instr(u), prev_heavy);
                        self.record_one(GUARD, p)
                    }
                    Some(o) => self.record_bundle(open_op(dag, o), GUARD, true, prev_heavy),
                    None => self.record_one(GUARD, prev_heavy),
                }
            } else {
                match open {
                    Some(o) => self.close(dag, o, prev_heavy),
                    None => prev_heavy,
                }
            };
            let next_open = dag.nodes[g].guard_trail.then_some(Open::Trail(g));
            return (next_open, self.record_one(ig, prev));
        }
        if dag.nodes[g].is_call {
            // `ADDI r31` before the call, then `SWAPBR r31` alone.
            let prev = match open {
                Some(o @ Open::Instr(u)) if links_with(dag, u) => {
                    self.record_bundle(open_op(dag, o), LINK, true, prev_heavy)
                }
                Some(o @ Open::Trail(_)) => {
                    self.record_bundle(open_op(dag, o), LINK, true, prev_heavy)
                }
                Some(o) => {
                    let p = self.close(dag, o, prev_heavy);
                    self.record_one(LINK, p)
                }
                None => self.record_one(LINK, prev_heavy),
            };
            return (Some(Open::Link), self.record_one(ig, prev));
        }
        match open {
            Some(o) if joins(dag, o, g) => {
                let clean = joins_clean(dag, o, g);
                (
                    None,
                    self.record_bundle(open_op(dag, o), ig, clean, prev_heavy),
                )
            }
            Some(o) => (Some(Open::Instr(g)), self.close(dag, o, prev_heavy)),
            None => (Some(Open::Instr(g)), prev_heavy),
        }
    }

    /// Issue the pending slot `open` at the end of the walk: with the
    /// procedure epilogue's first op when they pair ([`Exit`]), else alone.
    fn finish(&mut self, dag: &Dag, open: Open, prev_heavy: Option<Island>) {
        match exit_op(dag, open) {
            Some(e) => self.record_bundle(open_op(dag, open), e, true, prev_heavy),
            None => self.close(dag, open, prev_heavy),
        };
    }

    /// Issue the pending slot `open` alone.
    fn close(&mut self, dag: &Dag, open: Open, prev_heavy: Option<Island>) -> Option<Island> {
        self.record_one(open_op(dag, open), prev_heavy)
    }

    fn record_bundle(
        &mut self,
        u: Op,
        v: Op,
        clean: bool,
        prev_heavy: Option<Island>,
    ) -> Option<Island> {
        self.pairs += 1;
        if clean {
            self.clean_pairs += 1;
        }
        self.peak_reads = self.peak_reads.max(u.reads + v.reads);
        let (iu, iv) = (u.island, v.island);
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

    fn record_one(&mut self, u: Op, prev_heavy: Option<Island>) -> Option<Island> {
        self.peak_reads = self.peak_reads.max(u.reads);
        let iu = u.island;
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
    open: Option<Open>,
    prev_heavy: Option<Island>,
    score: ScheduleScore,
}

type BeamRank = (u32, Reverse<usize>, Reverse<usize>, u32, u32, usize, u64);

impl BeamState {
    fn closed_score(&self, dag: &Dag) -> ScheduleScore {
        let mut s = self.score;
        let complete = self.order.len() == self.done.len();
        match self.open {
            Some(o) if complete => s.finish(dag, o, self.prev_heavy),
            Some(o) => {
                s.close(dag, o, self.prev_heavy);
            }
            None => {}
        }
        s
    }

    /// Admissible lower bounds on final `peak_reads` and `peak_load` given
    /// remaining unscheduled instructions (and any open lane-0 slot),
    /// preventing the beam from deferring heavy sub-islands (`Mul`, `Mem`)
    /// to the end of a segment.
    fn beam_rank(&self, dag: &Dag, lo: usize, bound: u32, read_cap: Option<u32>) -> BeamRank {
        let s = self.closed_score(dag);
        let mut rem: Vec<u32> = self
            .done
            .iter()
            .enumerate()
            .filter(|(_, d)| !**d)
            .map(|(l, _)| dag.nodes[lo + l].island.weight())
            .collect();
        if let Some(o) = self.open {
            rem.push(open_op(dag, o).island.weight());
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
        // Every remaining node issues in some group that reads at least its
        // own operands.
        let est_reads = (0..self.done.len())
            .filter(|&l| !self.done[l])
            .map(|l| dag.nodes[lo + l].rf_reads)
            .fold(s.peak_reads, u32::max);
        (
            read_cap.map_or(0, |c| est_reads.saturating_sub(c)),
            Reverse(s.clean_pairs),
            Reverse(s.pairs),
            est_reads.saturating_sub(bound),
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
        let (open, prev_heavy) = score.step(dag, self.open, self.prev_heavy, g);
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
        Some(o) => {
            let iu = open_op(dag, o).island;
            ranked.sort_by_key(|&l| {
                let v = lo + l;
                let iv = dag.nodes[v].island;
                let same_heavy = iu == iv && iu.is_heavy();
                (
                    !joins_clean(dag, o, v),
                    !joins(dag, o, v),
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
    // Only the last segment falls into the procedure exit; a barrier
    // follows every other one.
    let inner;
    let dag = if hi < dag.nodes.len() && dag.exit != Exit::Opaque {
        inner = Dag {
            exit: Exit::Opaque,
            ..dag.clone()
        };
        &inner
    } else {
        dag
    };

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

    // The original order's ID-read peak: on guard superblocks, never exceed
    // `bound.max(3)` (hoisting across a guard into a 4-read bundle raises the
    // unstaggered tank peak on multiply-heavy kernels, #941).
    let orig_score = ScheduleScore::of_order(dag, &orig);
    let bound = orig_score.peak_reads;
    let read_cap = dag.nodes.iter().any(|n| n.is_guard).then_some(bound.max(3));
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
        let mut best_by_key: HashMap<(Vec<bool>, Option<Open>), usize> =
            HashMap::with_capacity(next.len());
        let mut dedup: Vec<(BeamRank, BeamState)> = Vec::with_capacity(next.len());
        for cand in next {
            let key = (cand.done.clone(), cand.open);
            let rank = cand.beam_rank(dag, lo, bound, read_cap);
            match best_by_key.get(&key).copied() {
                Some(idx) => {
                    if (rank, &cand.order) < (dedup[idx].0, &dedup[idx].1.order) {
                        dedup[idx] = (rank, cand);
                    }
                }
                None => {
                    let idx = dedup.len();
                    best_by_key.insert(key, idx);
                    dedup.push((rank, cand));
                }
            }
        }
        dedup.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.order.cmp(&b.1.order)));
        dedup.truncate(width);
        beam = dedup.into_iter().map(|(_, st)| st).collect();
    }

    let best = beam
        .into_iter()
        .min_by(|a, b| {
            ScheduleScore::of_order(dag, &a.order)
                .rank_key(bound, read_cap)
                .cmp(&ScheduleScore::of_order(dag, &b.order).rank_key(bound, read_cap))
                .then_with(|| a.order.cmp(&b.order))
        })
        .map(|s| s.order)
        .unwrap_or_else(|| orig.clone());

    let best_score = ScheduleScore::of_order(dag, &best);
    if best_score.rank_key(bound, read_cap) < orig_score.rank_key(bound, read_cap) {
        best
    } else {
        orig
    }
}

/// Schedule one basic block with exact callee footprints `calls`, returning
/// `(order, score_before, score_after)`.
///
/// The returned `order` is guaranteed to satisfy [`Dag::verify_order`] and is
/// the identity `0..b.body.len()` whenever no strictly better order is found.
pub fn schedule_block(
    b: &Block,
    calls: &Footprints,
    cfg: &SchedConfig,
) -> (Vec<usize>, ScheduleScore, ScheduleScore) {
    schedule_dag(&Dag::build(b, calls), cfg)
}

/// [`schedule_block`] over a prebuilt DAG (a block's, or a guard
/// superblock's from `crate::sched::guards`).
pub fn schedule_dag(dag: &Dag, cfg: &SchedConfig) -> (Vec<usize>, ScheduleScore, ScheduleScore) {
    let n = dag.nodes.len();
    let orig: Vec<usize> = (0..n).collect();
    let before = ScheduleScore::of_order(dag, &orig);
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
        order.extend(schedule_segment(dag, seg.clone(), cfg));
        cursor = seg.end;
    }
    while cursor < n {
        order.push(cursor);
        cursor += 1;
    }

    if dag.verify_order(&order).is_err() {
        return (orig, before, before);
    }
    let after = ScheduleScore::of_order(dag, &order);
    let read_cap = dag
        .nodes
        .iter()
        .any(|n| n.is_guard)
        .then_some(before.peak_reads.max(3));
    if after.rank_key(before.peak_reads, read_cap) < before.rank_key(before.peak_reads, read_cap) {
        (order, before, after)
    } else {
        (orig, before, before)
    }
}
