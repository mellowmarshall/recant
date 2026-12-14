//! Incremental spill-layout cache for [`crate::size::Sizes::local`] and
//! [`crate::size::Sizes::recount`].
//!
//! Computes the exact same resident ranking and resident count as
//! [`super::Layout::spilled_for`], caching per-block access scores, park flags,
//! pre-selected stretches, and per-`k` move totals keyed by `Arc<Block>`
//! identity.

use super::pressure::{self, K_COUNT, Piece, WIDEST};
use super::weight::{self, Visit};
use super::weight_graph;
use super::{LAST_FREE, Layout, MAX_RESIDENT};
use crate::{Error, Target};
use recant_mir::ids::IdMap;
use recant_mir::ir::{Block, Dir, FlagOp, Instr, Module, Proc, Value};
use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub(crate) struct BlockData {
    pub(super) block: Arc<Block>,
    pub(super) w: u64,
    pub(super) scores: Vec<(usize, u64)>,
    pub(super) parked: Vec<usize>,
    pub(super) stretches: Arc<Vec<Vec<Piece>>>,
    pub(super) moves_by_k: [u64; K_COUNT],
}

impl BlockData {
    /// Whether this block touches any variable in the sorted slice `vars`.
    pub(crate) fn touches_any(&self, vars: &[usize]) -> bool {
        let mut i = 0;
        let mut j = 0;
        while i < self.scores.len() && j < vars.len() {
            match self.scores[i].0.cmp(&vars[j]) {
                std::cmp::Ordering::Equal => return true,
                std::cmp::Ordering::Less => i += 1,
                std::cmp::Ordering::Greater => j += 1,
            }
        }
        false
    }
}

#[derive(Clone, Debug)]
pub(crate) struct TargetModel {
    pub(crate) target: Target,
    pub(crate) blocks: Vec<Arc<BlockData>>,
    pub(super) src_blocks: Vec<Arc<Block>>,
    pub(super) loop_weights: Vec<u64>,
    pub(super) edges: Vec<(Target, u64)>,
    pub(crate) pw: u64,
}

/// Cached per-block spill scoring and pressure model for a spilled module with
/// more than [`MAX_RESIDENT`] variables.
#[derive(Clone, Debug)]
pub(crate) struct SpillModel {
    pub(super) nvars: usize,
    pub(crate) targets: Vec<Arc<TargetModel>>,
    pub(super) scores_total: Vec<u64>,
    pub(super) parked_counts: Vec<u32>,
    pub(super) ranked_top: [usize; MAX_RESIDENT],
    pub(super) forced: usize,
    pub(super) moves_total: [u64; K_COUNT],
    /// The procedures' write sets (`weight_graph::module_writes`), and by
    /// procedure (`main` last) the bits of them its loop weights read
    /// (`weight_graph::loop_deps`) and its callees.
    pub(super) writes: Option<Arc<Vec<Vec<bool>>>>,
    pub(super) deps: Vec<Vec<(usize, usize)>>,
    pub(super) callees: Vec<Vec<usize>>,
}

pub(super) type AnalyzedBlock = (Vec<(usize, u64)>, Vec<usize>, Vec<Vec<Piece>>);
pub(crate) type ResolvedTarget<'a> = Option<(Cow<'a, Proc>, Vec<Arc<Block>>)>;

pub(super) fn analyze_block(
    blk: &Block,
    w: u64,
    touched: &mut Vec<usize>,
    val_to_var: &mut IdMap<Value, usize>,
) -> AnalyzedBlock {
    let mut map: HashMap<usize, u64> = HashMap::new();
    let mut parked: Vec<usize> = Vec::new();
    let mut stretches: Vec<Vec<Piece>> = Vec::new();
    let mut cur: Vec<Piece> = Vec::new();
    weight::walk_block_with(blk, w, touched, val_to_var, &mut |v| {
        match &v {
            Visit::Cond { w, touched, .. } => {
                let cw = w.saturating_mul(2);
                for &i in *touched {
                    let e = map.entry(i).or_insert(0);
                    *e = e.saturating_add(cw);
                }
            }
            Visit::Stmt {
                w, touched, instr, ..
            } => {
                if let Instr::Flag { op, .. } = instr
                    && matches!(op, FlagOp::Park { .. } | FlagOp::Wake { .. })
                    && let Some(&d) = touched.first()
                    && !parked.contains(&d)
                {
                    parked.push(d);
                }
                for &i in *touched {
                    let e = map.entry(i).or_insert(0);
                    *e = e.saturating_add(*w);
                }
            }
            Visit::End => {}
        }
        pressure::push_visit(&mut stretches, &mut cur, v);
    });
    if !cur.is_empty() {
        stretches.push(cur);
    }
    let mut scores: Vec<(usize, u64)> = map.into_iter().collect();
    scores.sort_unstable_by_key(|&(v, _)| v);
    (scores, parked, stretches)
}

pub(super) fn block_moves_for_top(
    stretches: &[Vec<Piece>],
    ranked_top: &[usize; MAX_RESIDENT],
    nvars: usize,
) -> [u64; K_COUNT] {
    if stretches.is_empty() {
        return [0u64; K_COUNT];
    }
    let mut resident = vec![false; nvars];
    for &v in &ranked_top[..WIDEST] {
        resident[v] = true;
    }
    let mut out = [0u64; K_COUNT];
    for (ki, slot) in out.iter_mut().enumerate() {
        let k = WIDEST + ki;
        if ki > 0 {
            resident[ranked_top[k - 1]] = true;
        }
        let pool = (LAST_FREE as usize - 1) - (k + 1);
        *slot = stretches.iter().fold(0u64, |a, st| {
            a.saturating_add(pressure::stretch_moves(st, pool, &resident))
        });
    }
    out
}

pub(super) fn top_ranked(scores: &[u64], parked_counts: &[u32]) -> ([usize; MAX_RESIDENT], usize) {
    let n = scores.len();
    let forced = parked_counts.iter().filter(|&&c| c > 0).count();
    let mut idx: Vec<usize> = (0..n).collect();
    let key = |&i: &usize| (Reverse(parked_counts[i] > 0), Reverse(scores[i]), i);
    idx.select_nth_unstable_by_key(MAX_RESIDENT - 1, key);
    let top = &mut idx[..MAX_RESIDENT];
    top.sort_unstable_by_key(key);
    let mut out = [0usize; MAX_RESIDENT];
    out.copy_from_slice(top);
    (out, forced)
}

fn rank_affected_vars(old: &[usize; MAX_RESIDENT], new: &[usize; MAX_RESIDENT]) -> Vec<usize> {
    let mut out = Vec::new();
    for &v in &old[..WIDEST] {
        if !new[..WIDEST].contains(&v) {
            out.push(v);
        }
    }
    for &v in &new[..WIDEST] {
        if !old[..WIDEST].contains(&v) {
            out.push(v);
        }
    }
    for i in WIDEST..MAX_RESIDENT {
        if old[i] != new[i] {
            out.push(old[i]);
            out.push(new[i]);
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

pub(super) fn target_changed(t: Target, proc: Option<usize>) -> bool {
    match (t, proc) {
        (Target::Main, None) => true,
        (Target::Proc(i, _), Some(j)) => i == j,
        _ => false,
    }
}

type DiffEntry = (usize, usize, Arc<Block>, Option<Arc<Block>>);

impl SpillModel {
    /// Build a spill model for `m` when `m.vars.len() > MAX_RESIDENT`.
    pub(crate) fn of(m: &Module) -> Option<SpillModel> {
        let nvars = m.vars.len();
        if nvars <= MAX_RESIDENT {
            return None;
        }
        let writes = weight_graph::module_writes(m);
        let raw = weight_graph::target_models_raw(m, writes.as_deref().unwrap_or_default());
        let mut scores_total = vec![0u64; nvars];
        let mut parked_counts = vec![0u32; nvars];
        let mut raw_blocks = Vec::with_capacity(raw.len());
        let mut touched = Vec::with_capacity(16);
        let mut val_to_var: IdMap<Value, usize> = IdMap::default();
        for (target, blocks, loop_weights, edges, pw) in raw {
            let src_blocks = match target {
                Target::Proc(i, Dir::Backward) => m.procs[i].blocks.iter().rev().cloned().collect(),
                _ => Vec::new(),
            };
            let mut bvec = Vec::with_capacity(blocks.len());
            for (blk, &d) in blocks.into_iter().zip(&loop_weights) {
                let w = weight_graph::effective_weight(pw, d);
                let (scores, parked, stretches) =
                    analyze_block(&blk, w, &mut touched, &mut val_to_var);
                for &(v, s) in &scores {
                    scores_total[v] = scores_total[v].saturating_add(s);
                }
                for &v in &parked {
                    parked_counts[v] += 1;
                }
                bvec.push((blk, w, scores, parked, Arc::new(stretches)));
            }
            raw_blocks.push((target, bvec, src_blocks, loop_weights, edges, pw));
        }
        let (ranked_top, forced) = top_ranked(&scores_total, &parked_counts);
        let mut moves_total = [0u64; K_COUNT];
        let mut targets = Vec::with_capacity(raw_blocks.len());
        for (target, bvec, src_blocks, loop_weights, edges, pw) in raw_blocks {
            let mut blocks = Vec::with_capacity(bvec.len());
            for (block, w, scores, parked, stretches) in bvec {
                let moves_by_k = block_moves_for_top(&stretches, &ranked_top, nvars);
                for (tot, &mv) in moves_total.iter_mut().zip(&moves_by_k) {
                    *tot = tot.saturating_add(mv);
                }
                blocks.push(Arc::new(BlockData {
                    block,
                    w,
                    scores,
                    parked,
                    stretches,
                    moves_by_k,
                }));
            }
            targets.push(Arc::new(TargetModel {
                target,
                blocks,
                src_blocks,
                loop_weights,
                edges,
                pw,
            }));
        }
        Some(SpillModel {
            nvars,
            targets,
            scores_total,
            parked_counts,
            ranked_top,
            forced,
            moves_total,
            writes: writes.map(Arc::new),
            deps: m
                .procs
                .iter()
                .chain([&m.main])
                .map(weight_graph::loop_deps)
                .collect(),
            callees: m
                .procs
                .iter()
                .chain([&m.main])
                .map(weight_graph::callees_of)
                .collect(),
        })
    }

    /// Compute the [`Layout`] with `slots` temporary slots and resident floor
    /// `min_resident`, identical to [`Layout::spilled_for_min`].
    pub(crate) fn layout(&self, slots: u32, min_resident: usize) -> Result<Layout, Error> {
        let lo = self.forced.max(min_resident).clamp(WIDEST, MAX_RESIDENT);
        let mut best = (u64::MAX, MAX_RESIDENT);
        for k in (lo..=MAX_RESIDENT).rev() {
            let moves = self.moves_total[k - WIDEST];
            if moves < best.0 {
                best = (moves, k);
            }
        }
        let k = best.1;
        let mut chosen = self.ranked_top[..k].to_vec();
        chosen.sort_unstable();
        let mut res = [0u16; MAX_RESIDENT];
        for (p, &v) in chosen.iter().enumerate() {
            res[p] = v as u16;
        }
        Layout::spilled_raw(self.nvars, slots, k, res)
    }

    pub(super) fn finalize_ranking(
        &mut self,
        old_ranked_top: &[usize; MAX_RESIDENT],
        need_resum_scores: bool,
        need_resum_moves: [bool; K_COUNT],
    ) {
        if need_resum_scores {
            self.scores_total.fill(0);
            for tm in &self.targets {
                for bd in &tm.blocks {
                    for &(v, s) in &bd.scores {
                        self.scores_total[v] = self.scores_total[v].saturating_add(s);
                    }
                }
            }
        }
        let (new_ranked_top, new_forced) = top_ranked(&self.scores_total, &self.parked_counts);
        self.forced = new_forced;
        let affected = if new_ranked_top != *old_ranked_top {
            self.ranked_top = new_ranked_top;
            rank_affected_vars(old_ranked_top, &new_ranked_top)
        } else {
            Vec::new()
        };
        if !affected.is_empty() {
            self.moves_total = [0u64; K_COUNT];
            for tm_arc in &mut self.targets {
                let mut changed_any = false;
                let mut updated = Vec::new();
                for (bi, bd_arc) in tm_arc.blocks.iter().enumerate() {
                    let moves_by_k = if bd_arc.touches_any(&affected) {
                        block_moves_for_top(&bd_arc.stretches, &self.ranked_top, self.nvars)
                    } else {
                        bd_arc.moves_by_k
                    };
                    for (tot, &mv) in self.moves_total.iter_mut().zip(&moves_by_k) {
                        *tot = tot.saturating_add(mv);
                    }
                    if moves_by_k != bd_arc.moves_by_k {
                        if !changed_any {
                            changed_any = true;
                            updated = tm_arc.blocks.clone();
                        }
                        let mut bd = (**bd_arc).clone();
                        bd.moves_by_k = moves_by_k;
                        updated[bi] = Arc::new(bd);
                    }
                }
                if changed_any {
                    Arc::make_mut(tm_arc).blocks = updated;
                }
            }
        } else if need_resum_moves.iter().any(|&b| b) {
            for (ki, &need) in need_resum_moves.iter().enumerate() {
                if need {
                    self.moves_total[ki] = self
                        .targets
                        .iter()
                        .flat_map(|tm| &tm.blocks)
                        .fold(0u64, |a, bd| a.saturating_add(bd.moves_by_k[ki]));
                }
            }
        }
    }

    fn apply_same_shape_diffs(&self, diffs: Vec<DiffEntry>) -> SpillModel {
        if diffs.is_empty() {
            return self.clone();
        }
        let mut next = self.clone();
        let mut need_resum_scores = false;
        let mut need_resum_moves = [false; K_COUNT];
        let mut touched = Vec::with_capacity(16);
        let mut val_to_var: IdMap<Value, usize> = IdMap::default();
        for (ti, bi, new_blk, src_blk) in diffs {
            let old_bd = &self.targets[ti].blocks[bi];
            let w = old_bd.w;
            for &(v, s) in &old_bd.scores {
                if next.scores_total[v] == u64::MAX {
                    need_resum_scores = true;
                } else if let Some(sub) = next.scores_total[v].checked_sub(s) {
                    next.scores_total[v] = sub;
                } else {
                    need_resum_scores = true;
                }
            }
            for &v in &old_bd.parked {
                next.parked_counts[v] -= 1;
            }
            let (scores, parked, stretches) =
                analyze_block(&new_blk, w, &mut touched, &mut val_to_var);
            for &(v, s) in &scores {
                next.scores_total[v] = next.scores_total[v].saturating_add(s);
            }
            for &v in &parked {
                next.parked_counts[v] += 1;
            }
            let stretches = Arc::new(stretches);
            let moves_by_k = block_moves_for_top(&stretches, &self.ranked_top, self.nvars);
            for ki in 0..K_COUNT {
                if next.moves_total[ki] == u64::MAX {
                    need_resum_moves[ki] = true;
                } else if let Some(sub) = next.moves_total[ki].checked_sub(old_bd.moves_by_k[ki]) {
                    next.moves_total[ki] = sub.saturating_add(moves_by_k[ki]);
                } else {
                    need_resum_moves[ki] = true;
                }
            }
            let tm = Arc::make_mut(&mut next.targets[ti]);
            if let Some(sb) = src_blk {
                tm.src_blocks[bi] = sb;
            }
            tm.blocks[bi] = Arc::new(BlockData {
                block: new_blk,
                w,
                scores,
                parked,
                stretches,
                moves_by_k,
            });
        }
        next.finalize_ranking(&self.ranked_top, need_resum_scores, need_resum_moves);
        next
    }

    /// Incrementally update this model using already-resolved changed targets
    /// (with identical CFG shape and calls), avoiding duplicate backward
    /// inversion.
    pub(crate) fn update_same_shape_resolved(
        &self,
        m: &Module,
        proc: Option<usize>,
        resolved: &[ResolvedTarget<'_>],
    ) -> Result<SpillModel, ()> {
        let fresh = self.same_loops(m, proc, resolved)?;
        let mut diffs = Vec::new();
        for (ti, tm) in self.targets.iter().enumerate() {
            if !target_changed(tm.target, proc) {
                continue;
            }
            let (code, src_blocks) = resolved[ti].as_ref().ok_or(())?;
            if code.blocks.len() != tm.blocks.len() {
                return Err(());
            }
            if matches!(tm.target, Target::Proc(_, Dir::Backward)) {
                if src_blocks.len() != tm.src_blocks.len() {
                    return Err(());
                }
                for bi in 0..code.blocks.len() {
                    if !Arc::ptr_eq(&tm.src_blocks[bi], &src_blocks[bi]) {
                        diffs.push((
                            ti,
                            bi,
                            Arc::clone(&code.blocks[bi]),
                            Some(Arc::clone(&src_blocks[bi])),
                        ));
                    }
                }
            } else {
                for (bi, (old_bd, new_blk)) in tm.blocks.iter().zip(&code.blocks).enumerate() {
                    if !Arc::ptr_eq(&old_bd.block, new_blk) {
                        diffs.push((ti, bi, Arc::clone(new_blk), None));
                    }
                }
            }
        }
        let mut next = self.apply_same_shape_diffs(diffs);
        (next.writes, next.deps, next.callees) = fresh;
        Ok(next)
    }

    /// Incrementally update this model for module `m` differing only in
    /// procedure `proc` (with identical CFG shape and calls), returning the
    /// exact [`Layout::spilled_for`] layout for `slots` and the updated model.
    pub(crate) fn update(
        &self,
        m: &Module,
        proc: Option<usize>,
        slots: u32,
    ) -> Result<(Layout, SpillModel), ()> {
        if m.vars.len() != self.nvars {
            return Err(());
        }
        let mut diffs = Vec::new();
        for (ti, tm) in self.targets.iter().enumerate() {
            if !target_changed(tm.target, proc) {
                continue;
            }
            match tm.target {
                Target::Proc(i, Dir::Backward) => {
                    let fwd = m.procs.get(i).ok_or(())?;
                    let n = fwd.blocks.len();
                    if n != tm.blocks.len() {
                        return Err(());
                    }
                    for bi in 0..n {
                        let fwd_blk = &fwd.blocks[n - 1 - bi];
                        if !Arc::ptr_eq(&tm.src_blocks[bi], fwd_blk) {
                            let inv_blk = Arc::new(recant_mir::invert::block(fwd_blk));
                            diffs.push((ti, bi, inv_blk, Some(Arc::clone(fwd_blk))));
                        }
                    }
                }
                Target::Main => {
                    if m.main.blocks.len() != tm.blocks.len() {
                        return Err(());
                    }
                    for (bi, (old_bd, new_blk)) in tm.blocks.iter().zip(&m.main.blocks).enumerate()
                    {
                        if !Arc::ptr_eq(&old_bd.block, new_blk) {
                            diffs.push((ti, bi, Arc::clone(new_blk), None));
                        }
                    }
                }
                Target::Proc(i, Dir::Forward) => {
                    let fwd = m.procs.get(i).ok_or(())?;
                    if fwd.blocks.len() != tm.blocks.len() {
                        return Err(());
                    }
                    for (bi, (old_bd, new_blk)) in tm.blocks.iter().zip(&fwd.blocks).enumerate() {
                        if !Arc::ptr_eq(&old_bd.block, new_blk) {
                            diffs.push((ti, bi, Arc::clone(new_blk), None));
                        }
                    }
                }
            }
        }
        let min_res = Layout::min_resident_for(self.nvars, 0);
        let next = self.apply_same_shape_diffs(diffs);
        let layout = next.layout(slots, min_res).map_err(|_| ())?;
        Ok((layout, next))
    }
}

#[cfg(test)]
#[path = "spill_cache_tests.rs"]
mod tests;
