//! Static idle-span analysis for `crate::park_opt`.
//!
//! Park-flag states come directly from `recant_mir::park::trace_main`, and
//! `known_zero` tracking delegates to `crate::ancilla::ZeroTrack` (single
//! source of truth, Playbook §4).

use super::{ParkSpan, instr_work_steps};
use crate::ancilla::{self, ProcSummary, ZeroTrack};
use crate::call_ancilla;
use recant_mir::cost::Events;
use recant_mir::ir::{Block, Instr, Value};
use recant_mir::{park, park::Flag};
use std::collections::HashMap;

pub(super) struct BlockCtx<'a> {
    pub(super) block_idx: usize,
    pub(super) entry: bool,
    pub(super) zero: &'a [u32],
    /// Per-instruction park-flag states from `recant_mir::park::Trace::blocks`.
    pub(super) flags: &'a [Vec<Flag>],
    pub(super) sums: &'a [ProcSummary],
    pub(super) park_sums: &'a park::Sums,
    pub(super) callees: &'a [Events],
}

fn mark_touched(
    i: &Instr,
    n_vars: usize,
    slot: &HashMap<Value, usize>,
    ctx: &BlockCtx<'_>,
    touched: &mut [bool],
) {
    touched.fill(false);
    match i {
        Instr::Update { src, e, .. } => {
            touched[slot[src]] = true;
            e.each_value(&mut |v| touched[slot[&v]] = true);
        }
        Instr::Swap { src, .. } => {
            touched[slot[&src.0]] = true;
            touched[slot[&src.1]] = true;
        }
        Instr::Mem { src, addr, .. } => {
            touched[slot[src]] = true;
            addr.each_value(&mut |v| touched[slot[&v]] = true);
        }
        Instr::Flag { src, .. } => touched[slot[src]] = true,
        Instr::Call {
            dir,
            proc,
            args,
            results,
        } => {
            if call_ancilla::in_place(args, slot, n_vars)
                && results.len() == n_vars
                && ctx.sums.get(*proc).is_some_and(|ps| ps.pure_inplace)
            {
                let ps = &ctx.sums[*proc];
                let psum = ctx.park_sums.of(*dir, *proc);
                for (s, t) in touched.iter_mut().enumerate() {
                    let keeps =
                        psum.needs[s] == park::Need::Any && psum.gives[s] == park::Gives::Keeps(s);
                    *t = ps.touch[s] || !keeps;
                }
            } else {
                touched.fill(true);
            }
        }
    }
}

pub(super) fn analyze_block(b: &Block, ctx: &BlockCtx<'_>) -> Vec<ParkSpan> {
    let n_vars = b.head.values().len();
    let slot = ancilla::slots(b);
    let mut track = ZeroTrack::new(b, ctx.entry, ctx.zero);
    let entry_flags = &ctx.flags[0];
    let mut active: Vec<Option<(usize, u64, bool)>> = (0..n_vars)
        .map(|s| entry_flags[s].is_none().then_some((0, 0, track.is_zero(s))))
        .collect();
    let mut out = Vec::new();
    let mut touched = vec![false; n_vars];

    for (pos, i) in b.body.iter().enumerate() {
        mark_touched(i, n_vars, &slot, ctx, &mut touched);
        let step = instr_work_steps(i, ctx.callees);
        for s in 0..n_vars {
            if touched[s] {
                if let Some((start, steps, z)) = active[s].take()
                    && steps > 0
                {
                    out.push(ParkSpan {
                        block: ctx.block_idx,
                        slot: s,
                        start,
                        end: pos,
                        steps,
                        zero: z,
                    });
                }
            } else if let Some((_, steps, _)) = &mut active[s] {
                *steps = steps.saturating_add(step);
            }
        }
        let _ = track.step(pos, i, &slot, ctx.sums);
        let post_flags = &ctx.flags[pos + 1];
        for s in 0..n_vars {
            if touched[s] {
                active[s] = post_flags[s]
                    .is_none()
                    .then_some((pos + 1, 0, track.is_zero(s)));
            }
        }
    }

    for (s, span) in active.into_iter().enumerate() {
        if let Some((start, steps, z)) = span
            && steps > 0
        {
            out.push(ParkSpan {
                block: ctx.block_idx,
                slot: s,
                start,
                end: b.body.len(),
                steps,
                zero: z,
            });
        }
    }
    out
}
