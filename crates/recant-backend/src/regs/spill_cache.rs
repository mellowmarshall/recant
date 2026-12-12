//! Incremental spill-layout cache for [`crate::size::Sizes::local`].
//!
//! Computes the exact same resident ranking and resident count as
//! [`super::Layout::spilled_for`], caching per-block access scores, park flags,
//! pre-selected stretches, and per-`k` move totals keyed by `Arc<Block>`
//! identity. When a candidate mutates one block without changing CFG shape or
//! calls, only that block is re-analyzed.

use super::pressure::{self, K_COUNT, Piece, WIDEST};
use super::weight::{self, Visit};
use super::{LAST_FREE, Layout, MAX_RESIDENT};
use crate::{Error, Target};
use recant_mir::ids::IdMap;
use recant_mir::ir::{Block, Dir, FlagOp, Instr, Module, Value};
use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Debug)]
struct BlockData {
    block: Arc<Block>,
    w: u64,
    scores: Vec<(usize, u64)>,
    parked: Vec<usize>,
    stretches: Arc<Vec<Vec<Piece>>>,
    moves_by_k: [u64; K_COUNT],
}

#[derive(Clone, Debug)]
struct TargetModel {
    target: Target,
    blocks: Vec<Arc<BlockData>>,
    src_blocks: Vec<Arc<Block>>,
}

/// Cached per-block spill scoring and pressure model for a spilled module with
/// more than [`MAX_RESIDENT`] variables.
#[derive(Clone, Debug)]
pub(crate) struct SpillModel {
    nvars: usize,
    targets: Vec<TargetModel>,
    scores_total: Vec<u64>,
    parked_counts: Vec<u32>,
    ranked_top: [usize; MAX_RESIDENT],
    forced: usize,
    moves_total: [u64; K_COUNT],
}

type AnalyzedBlock = (Vec<(usize, u64)>, Vec<usize>, Vec<Vec<Piece>>);

fn analyze_block(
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

fn block_moves_for_top(
    stretches: &[Vec<Piece>],
    ranked_top: &[usize; MAX_RESIDENT],
    nvars: usize,
) -> [u64; K_COUNT] {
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

fn top_ranked(scores: &[u64], parked_counts: &[u32]) -> ([usize; MAX_RESIDENT], usize) {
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

fn target_changed(t: Target, proc: Option<usize>) -> bool {
    match (t, proc) {
        (Target::Main, None) => true,
        (Target::Proc(i, _), Some(j)) => i == j,
        _ => false,
    }
}

impl SpillModel {
    /// Build a spill model for `m` when `m.vars.len() > MAX_RESIDENT`.
    pub(crate) fn of(m: &Module) -> Option<SpillModel> {
        let nvars = m.vars.len();
        if nvars <= MAX_RESIDENT {
            return None;
        }
        let raw = weight::target_block_weights(m);
        let mut scores_total = vec![0u64; nvars];
        let mut parked_counts = vec![0u32; nvars];
        let mut raw_blocks = Vec::with_capacity(raw.len());
        let mut touched = Vec::with_capacity(16);
        let mut val_to_var: IdMap<Value, usize> = IdMap::default();
        for (target, blocks, weights) in raw {
            let src_blocks = match target {
                Target::Proc(i, Dir::Backward) => m.procs[i].blocks.iter().rev().cloned().collect(),
                _ => Vec::new(),
            };
            let mut bvec = Vec::with_capacity(blocks.len());
            for (blk, w) in blocks.into_iter().zip(weights) {
                let (scores, parked, stretches) =
                    analyze_block(&blk, w, &mut touched, &mut val_to_var);
                for &(v, s) in &scores {
                    scores_total[v] = scores_total[v].saturating_add(s);
                }
                for &v in &parked {
                    parked_counts[v] += 1;
                }
                let stretches = Arc::new(stretches);
                bvec.push((blk, w, scores, parked, stretches));
            }
            raw_blocks.push((target, bvec, src_blocks));
        }
        let (ranked_top, forced) = top_ranked(&scores_total, &parked_counts);
        let mut moves_total = [0u64; K_COUNT];
        let mut targets = Vec::with_capacity(raw_blocks.len());
        for (target, bvec, src_blocks) in raw_blocks {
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
            targets.push(TargetModel {
                target,
                blocks,
                src_blocks,
            });
        }
        Some(SpillModel {
            nvars,
            targets,
            scores_total,
            parked_counts,
            ranked_top,
            forced,
            moves_total,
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
        if diffs.is_empty() {
            let layout = self.layout(slots, min_res).map_err(|_| ())?;
            return Ok((layout, self.clone()));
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
            if let Some(sb) = src_blk {
                next.targets[ti].src_blocks[bi] = sb;
            }
            next.targets[ti].blocks[bi] = Arc::new(BlockData {
                block: new_blk,
                w,
                scores,
                parked,
                stretches,
                moves_by_k,
            });
        }
        if need_resum_scores {
            next.scores_total.fill(0);
            for tm in &next.targets {
                for bd in &tm.blocks {
                    for &(v, s) in &bd.scores {
                        next.scores_total[v] = next.scores_total[v].saturating_add(s);
                    }
                }
            }
        }
        let (new_ranked_top, new_forced) = top_ranked(&next.scores_total, &next.parked_counts);
        next.forced = new_forced;
        if new_ranked_top != self.ranked_top {
            next.ranked_top = new_ranked_top;
            next.moves_total = [0u64; K_COUNT];
            for tm in &mut next.targets {
                for bd_arc in &mut tm.blocks {
                    let moves_by_k =
                        block_moves_for_top(&bd_arc.stretches, &next.ranked_top, next.nvars);
                    for (tot, &mv) in next.moves_total.iter_mut().zip(&moves_by_k) {
                        *tot = tot.saturating_add(mv);
                    }
                    let mut bd = (**bd_arc).clone();
                    bd.moves_by_k = moves_by_k;
                    *bd_arc = Arc::new(bd);
                }
            }
        } else if need_resum_moves.iter().any(|&b| b) {
            for (ki, &need) in need_resum_moves.iter().enumerate() {
                if need {
                    next.moves_total[ki] = next
                        .targets
                        .iter()
                        .flat_map(|tm| &tm.blocks)
                        .fold(0u64, |a, bd| a.saturating_add(bd.moves_by_k[ki]));
                }
            }
        }
        let layout = next.layout(slots, min_res).map_err(|_| ())?;
        Ok((layout, next))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use recant_mir::ir::{Expr, Link, Proc, UpdateOp, Value};

    fn spilled_module(nvars: usize, hot_var: usize, hot_reps: usize) -> Module {
        let head_vals: Vec<Value> = (0..nvars as u32).map(Value).collect();
        let mut live = head_vals.clone();
        let mut body = Vec::new();
        for next in (nvars as u32..).take(hot_reps) {
            let dst = Value(next);
            body.push(Instr::Update {
                op: UpdateOp::Xor,
                dst,
                src: live[hot_var],
                e: Expr::Val(live[(hot_var + 1) % nvars]),
            });
            live[hot_var] = dst;
        }
        let b0 = Arc::new(Block {
            head: Link::Ends(head_vals),
            body,
            tail: Link::Ends(live),
        });
        Module {
            vars: (0..nvars).map(|i| format!("v{i}")).collect(),
            procs: Vec::new(),
            main: Proc {
                borrowed: Vec::new(),
                name: "main".into(),
                blocks: vec![b0],
            },
        }
    }

    #[test]
    fn incremental_spill_model_matches_full_spilled_for() {
        let base = spilled_module(34, 0, 10);
        let model = SpillModel::of(&base).expect("spilled model");
        let min_res = Layout::min_resident_for(base.vars.len(), 0);
        assert_eq!(
            model.layout(2, min_res).unwrap(),
            Layout::spilled_for(&base, 2).unwrap()
        );
        // Same-rank mutation (more touches on already-hot var 0)
        let same_rank = spilled_module(34, 0, 12);
        let (l1, m1) = model.update(&same_rank, None, 2).expect("update 1");
        assert_eq!(l1, Layout::spilled_for(&same_rank, 2).unwrap());
        // Rank-changing mutation (make previously cold var 30 hottest)
        let rank_change = spilled_module(34, 30, 50);
        let (l2, _) = m1.update(&rank_change, None, 2).expect("update 2");
        assert_eq!(l2, Layout::spilled_for(&rank_change, 2).unwrap());
    }
}
