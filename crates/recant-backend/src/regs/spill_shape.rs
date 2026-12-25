//! Shape-changing and call-changing incremental updates for [`SpillModel`]
//! when the module's reachable target list is unchanged.

use super::pressure::K_COUNT;
use super::spill_cache::{
    BlockData, ResolvedTarget, SpillModel, TargetModel, analyze_block, block_moves_for_top,
    target_changed,
};
use super::weight_graph;
use crate::Target;
use recant_mir::ids::IdMap;
use recant_mir::ir::{Dir, Module, Value};
use std::collections::HashMap;
use std::sync::Arc;

type TargetMeta = (Vec<u64>, Vec<(Target, u64)>);

/// A module's write sets, and by procedure the bits of them its loop
/// weights read and its callees ([`SpillModel`]'s fields).
pub(super) type Fresh = (
    Option<Arc<Vec<Vec<bool>>>>,
    Vec<Vec<(usize, usize)>>,
    Vec<Vec<usize>>,
);

struct FreshProc {
    writes: Option<Arc<Vec<Vec<bool>>>>,
    proc_idx: usize,
    deps_k: Vec<(usize, usize)>,
    callees_k: Vec<usize>,
    fwd_scan: weight_graph::Scan,
}

impl SpillModel {
    /// Incrementally update this model when `proc` may have changed its CFG
    /// shape or call sites while keeping the exact same reachable target list
    /// and order.
    pub(crate) fn update_shape_resolved(
        &self,
        m: &Module,
        proc: Option<usize>,
        resolved: &[ResolvedTarget<'_>],
    ) -> Result<SpillModel, ()> {
        let fp = self.fresh_proc(m, proc, resolved)?;
        let rows = fp.writes.as_deref().map_or(&[][..], Vec::as_slice);
        let mut next = self.shape_update(proc, resolved, rows, &fp.fwd_scan)?;
        next.writes = fp.writes;
        next.deps[fp.proc_idx] = fp.deps_k;
        next.callees[fp.proc_idx] = fp.callees_k;
        Ok(next)
    }

    fn shape_update(
        &self,
        proc: Option<usize>,
        resolved: &[ResolvedTarget<'_>],
        writes: &[Vec<bool>],
        fwd_scan: &weight_graph::Scan,
    ) -> Result<SpillModel, ()> {
        let mut changed_meta: Vec<Option<TargetMeta>> = vec![None; self.targets.len()];
        let mut any_changed = false;
        let mut edges_changed = false;
        for (ti, tm) in self.targets.iter().enumerate() {
            if !target_changed(tm.target, proc) {
                continue;
            }
            let (code, _) = resolved[ti].as_ref().ok_or(())?;
            any_changed = true;
            let loop_weights = match tm.target {
                Target::Proc(_, Dir::Backward) => weight_graph::block_loops(code, writes),
                Target::Main | Target::Proc(_, Dir::Forward) => {
                    weight_graph::block_loops_from(code, fwd_scan, writes)
                }
            };
            let edges = weight_graph::call_edges(code, &loop_weights);
            if edges != tm.edges {
                edges_changed = true;
            }
            changed_meta[ti] = Some((loop_weights, edges));
        }
        if !any_changed {
            return Ok(self.clone());
        }
        let new_pws: Vec<u64> = if edges_changed {
            let targets: Vec<Target> = self.targets.iter().map(|tm| tm.target).collect();
            let all_edges: Vec<Vec<(Target, u64)>> = self
                .targets
                .iter()
                .enumerate()
                .map(|(ti, tm)| match &changed_meta[ti] {
                    Some((_, edges)) => edges.clone(),
                    None => tm.edges.clone(),
                })
                .collect();
            weight_graph::proc_weights_from_edges(&targets, &all_edges)
        } else {
            self.targets.iter().map(|tm| tm.pw).collect()
        };

        let mut next = self.clone();
        let mut need_resum_scores = false;
        let mut need_resum_moves = [false; K_COUNT];
        let mut touched = Vec::with_capacity(16);
        let mut val_to_var: IdMap<Value, usize> = IdMap::default();

        for (ti, &new_pw) in new_pws.iter().enumerate() {
            let meta = changed_meta[ti].take();
            if meta.is_none() && new_pw == self.targets[ti].pw {
                continue;
            }
            let old_tm = &self.targets[ti];
            for old_bd in &old_tm.blocks {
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
                for ki in 0..K_COUNT {
                    if next.moves_total[ki] == u64::MAX {
                        need_resum_moves[ki] = true;
                    } else if let Some(sub) =
                        next.moves_total[ki].checked_sub(old_bd.moves_by_k[ki])
                    {
                        next.moves_total[ki] = sub;
                    } else {
                        need_resum_moves[ki] = true;
                    }
                }
            }

            let mut old_by_ptr: HashMap<usize, &Arc<BlockData>> =
                HashMap::with_capacity(old_tm.blocks.len());
            for old_bd in &old_tm.blocks {
                old_by_ptr.insert(Arc::as_ptr(&old_bd.block) as usize, old_bd);
            }

            let (blocks_iter, src_blocks, loop_weights, edges) = match meta {
                Some((loop_weights, edges)) => {
                    let (code, src_blocks) = resolved[ti].as_ref().ok_or(())?;
                    (code.blocks.clone(), src_blocks.clone(), loop_weights, edges)
                }
                None => (
                    old_tm
                        .blocks
                        .iter()
                        .map(|bd| Arc::clone(&bd.block))
                        .collect(),
                    old_tm.src_blocks.clone(),
                    old_tm.loop_weights.clone(),
                    old_tm.edges.clone(),
                ),
            };

            let mut new_blocks = Vec::with_capacity(blocks_iter.len());
            for (blk, &d) in blocks_iter.into_iter().zip(&loop_weights) {
                let w = weight_graph::effective_weight(new_pw, d);
                let bd_arc = match old_by_ptr.get(&(Arc::as_ptr(&blk) as usize)) {
                    Some(&old_bd) if old_bd.w == w => Arc::clone(old_bd),
                    _ => {
                        let (scores, parked, stretches) =
                            analyze_block(&blk, w, &mut touched, &mut val_to_var);
                        let stretches = Arc::new(stretches);
                        let moves_by_k =
                            block_moves_for_top(&stretches, &self.ranked_top, self.nvars);
                        Arc::new(BlockData {
                            block: blk,
                            w,
                            scores,
                            parked,
                            stretches,
                            moves_by_k,
                        })
                    }
                };
                for &(v, s) in &bd_arc.scores {
                    next.scores_total[v] = next.scores_total[v].saturating_add(s);
                }
                for &v in &bd_arc.parked {
                    next.parked_counts[v] += 1;
                }
                for ki in 0..K_COUNT {
                    next.moves_total[ki] =
                        next.moves_total[ki].saturating_add(bd_arc.moves_by_k[ki]);
                }
                new_blocks.push(bd_arc);
            }

            next.targets[ti] = Arc::new(TargetModel {
                target: old_tm.target,
                blocks: new_blocks,
                src_blocks,
                loop_weights,
                edges,
                pw: new_pw,
            });
        }

        next.finalize_ranking(&self.ranked_top, need_resum_scores, need_resum_moves);
        Ok(next)
    }
}

impl SpillModel {
    fn fresh_proc(
        &self,
        m: &Module,
        proc: Option<usize>,
        resolved: &[ResolvedTarget<'_>],
    ) -> Result<FreshProc, ()> {
        let k = proc.unwrap_or(m.procs.len());
        if m.vars.len() != self.nvars
            || resolved.len() != self.targets.len()
            || self.deps.len() != m.procs.len() + 1
        {
            return Err(());
        }
        let code = proc.map_or(&m.main, |i| &m.procs[i]);
        let fwd_scan = weight_graph::Scan::of(code);
        let deps_k = weight_graph::loop_deps_from(code, &fwd_scan);
        let callees_k = weight_graph::callees_of(code);
        let all_empty = deps_k.is_empty()
            && self
                .deps
                .iter()
                .enumerate()
                .all(|(idx, d)| idx == k || d.is_empty());
        if all_empty {
            return Ok(FreshProc {
                writes: None,
                proc_idx: k,
                deps_k,
                callees_k,
                fwd_scan,
            });
        }
        let kept = match (&self.writes, proc) {
            (Some(_), None) => true,
            (Some(w), Some(i)) => {
                !on_cycle_with(&self.callees, k, &callees_k, i)
                    && recant_mir::cost::proc_writes(code, self.nvars, w) == w[i]
            }
            (None, _) => false,
        };
        if kept {
            return Ok(FreshProc {
                writes: self.writes.clone(),
                proc_idx: k,
                deps_k,
                callees_k,
                fwd_scan,
            });
        }
        let writes = recant_mir::cost::writes(m);
        if let Some(old) = &self.writes {
            let same =
                |&(c, x): &(usize, usize)| writes.get(c).map(|w| w[x]) == old.get(c).map(|w| w[x]);
            if !self.deps.iter().flatten().chain(&deps_k).all(same) {
                return Err(());
            }
        }
        Ok(FreshProc {
            writes: Some(Arc::new(writes)),
            proc_idx: k,
            deps_k,
            callees_k,
            fwd_scan,
        })
    }

    pub(super) fn same_loops(
        &self,
        m: &Module,
        proc: Option<usize>,
        resolved: &[ResolvedTarget<'_>],
    ) -> Result<Fresh, ()> {
        let fp = self.fresh_proc(m, proc, resolved)?;
        let rows = fp.writes.as_deref().map_or(&[][..], Vec::as_slice);
        for (tm, r) in self.targets.iter().zip(resolved) {
            if target_changed(tm.target, proc) {
                let (code, _) = r.as_ref().ok_or(())?;
                let loops = match tm.target {
                    Target::Proc(_, Dir::Backward) => weight_graph::block_loops(code, rows),
                    Target::Main | Target::Proc(_, Dir::Forward) => {
                        weight_graph::block_loops_from(code, &fp.fwd_scan, rows)
                    }
                };
                if loops != tm.loop_weights {
                    return Err(());
                }
            }
        }
        let mut deps = self.deps.clone();
        let mut callees = self.callees.clone();
        deps[fp.proc_idx] = fp.deps_k;
        callees[fp.proc_idx] = fp.callees_k;
        Ok((fp.writes, deps, callees))
    }
}

fn on_cycle_with(
    callees: &[Vec<usize>],
    override_idx: usize,
    override_callees: &[usize],
    i: usize,
) -> bool {
    let edges = |u: usize| -> &[usize] {
        if u == override_idx {
            override_callees
        } else {
            &callees[u]
        }
    };
    let mut seen = vec![false; callees.len()];
    let mut work = edges(i).to_vec();
    while let Some(c) = work.pop() {
        if c == i {
            return true;
        }
        if c < seen.len() && !std::mem::replace(&mut seen[c], true) {
            work.extend_from_slice(edges(c));
        }
    }
    false
}
