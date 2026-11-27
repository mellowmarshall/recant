//! Pass 3, slice 1 (issues #879, #27, #36): opt-in intra-block reversible
//! R-MIR DAG scheduler.
//!
//! Reorders instructions within barrier-free segments of each basic block
//! (`Instr::Update`, `Instr::Swap`, `Instr::Mem`, stopping at `Instr::Flag`,
//! `Instr::Call`, and `If`/`Loop` block boundaries) using a deterministic beam
//! scheduler ([`beam`]) over the exact data-dependence DAG ([`dag::Dag`]).
//!
//! **Exact bijection preservation.** Every topological ordering of
//! [`dag::Dag`] preserves RAW, WAR, and WAW on all store slots, memory access
//! order, flag barriers, and call order, so every scheduled block is an exact
//! forward AND backward bijection on all 32-bit stores and data memories, with
//! zero SSA value renaming.
//!
//! **Adiabatic objective.** Schedules maximize greedy adjacent Invariant-9
//! dual-issue pairs (`W_A ∩ (R_B ∪ W_B) = ∅ ∧ W_B ∩ (R_A ∪ W_A) = ∅`,
//! matching `recant-core-model::bundle`), prioritizing pairs that avoid shared
//! backend temporary registers, and break ties by reducing peak per-slot
//! capacitance weight, heavy functional sub-island collisions (`Mul`, `Mem`,
//! `Add`, `Shift`), and sum-of-squares slot load variance (UNCALIBRATED `[I]`
//! weights until `#23` closes).
//!
//! **Guards and opt-in status.** Every transformed module is guarded by
//! `dag::Dag::verify_order`, `recant_mir::wf::check`, `recant_mir::park::check`,
//! and forward + backward sampled interpreter agreement (`crate::sample`).
//! This pass is opt-in and does NOT alter `crate::pipeline::optimize`.

pub mod beam;
pub mod dag;

use crate::ancilla;
use crate::sample;
pub use beam::{ScheduleScore, schedule_block};
use dag::Dag;
use recant_mir::interp::run;
use recant_mir::ir::{Block, Dir, Instr, Link, Module, Proc, Value};
use recant_mir::{park, wf};
use std::collections::HashMap;
use std::sync::Arc;

/// Configuration for the deterministic beam/list DAG scheduler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SchedConfig {
    /// Beam width for normal segments (`len <= max_beam_segment`).
    pub beam_width: usize,
    /// Segment length ceiling for full `beam_width`.
    pub max_beam_segment: usize,
    /// Beam width fallback for large segments (`len > max_beam_segment`).
    pub large_beam_width: usize,
}

impl Default for SchedConfig {
    fn default() -> SchedConfig {
        SchedConfig {
            beam_width: 16,
            max_beam_segment: 64,
            large_beam_width: 4,
        }
    }
}

/// Per-block summary returned in [`SchedReport`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockReport {
    /// Procedure name (`"main"` or table procedure).
    pub proc: String,
    /// Block index within the procedure.
    pub block: usize,
    /// Instruction count in the block body.
    pub instrs: usize,
    /// Whether the block's instruction order changed.
    pub changed: bool,
    /// Score before scheduling.
    pub before: ScheduleScore,
    /// Score after scheduling.
    pub after: ScheduleScore,
}

/// Module-level summary of [`schedule`] / [`schedule_with`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SchedReport {
    /// Basic blocks inspected across `main` and all table procedures.
    pub blocks_visited: usize,
    /// Basic blocks whose instruction order strictly improved and changed.
    pub blocks_changed: usize,
    /// Total Invariant-9 dual-issue pairs before scheduling.
    pub pairs_before: usize,
    /// Total Invariant-9 dual-issue pairs after scheduling.
    pub pairs_after: usize,
    /// Clean (temp-free) Invariant-9 dual-issue pairs before scheduling.
    pub clean_pairs_before: usize,
    /// Clean (temp-free) Invariant-9 dual-issue pairs after scheduling.
    pub clean_pairs_after: usize,
    /// Max per-slot capacitance weight across all blocks before scheduling.
    pub peak_load_before: u32,
    /// Max per-slot capacitance weight across all blocks after scheduling.
    pub peak_load_after: u32,
    /// Total heavy sub-island collisions before scheduling.
    pub heavy_collisions_before: usize,
    /// Total heavy sub-island collisions after scheduling.
    pub heavy_collisions_after: usize,
    /// Per-block breakdown.
    pub blocks: Vec<BlockReport>,
}

/// Build a standalone single-block module for sampled segment verification.
fn segment_module(inputs: &[Value], body: &[Instr], outputs: &[Value]) -> Module {
    Module {
        vars: (0..inputs.len()).map(|i| format!("s{i}")).collect(),
        procs: Vec::new(),
        main: Proc {
            name: "sched_seg".to_string(),
            blocks: vec![Arc::new(Block {
                head: Link::Ends(inputs.to_vec()),
                body: body.to_vec(),
                tail: Link::Ends(outputs.to_vec()),
            })],
        },
    }
}

/// Deterministic splitmix64 starts for forward & backward sampled verification.
///
/// When `mem_words > 0`, three quarters of the random samples bound variables in
/// `addr_vars` below `mem_words` so in-bounds memory accesses are verified
/// alongside out-of-bounds `Stop::Mem` fault agreement.
fn sampled_stores(
    n_vars: usize,
    mem_words: usize,
    addr_vars: &[bool],
    count: usize,
) -> Vec<Vec<u32>> {
    let mut s: u64 = 0x5c4e_d879;
    let mut next = move || {
        s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) as u32
    };
    let total = n_vars + mem_words;
    let mut out = Vec::with_capacity(count + 2);
    out.push(vec![0; total]);
    out.push(vec![u32::MAX; total]);
    for sample_idx in 0..count {
        let bound_addrs = mem_words > 0 && sample_idx < (count * 3) / 4;
        let mut st = Vec::with_capacity(total);
        for v in 0..n_vars {
            let val = next();
            if bound_addrs && addr_vars.get(v).copied().unwrap_or(false) {
                st.push(val % (mem_words as u32));
            } else {
                st.push(val);
            }
        }
        for _ in 0..mem_words {
            st.push(next());
        }
        out.push(st);
    }
    out
}

/// Advance the per-slot live values across one instruction.
fn advance_live(cur: &mut [Value], slot: &HashMap<Value, usize>, ins: &Instr) {
    match ins {
        Instr::Update { dst, src, .. }
        | Instr::Mem { dst, src, .. }
        | Instr::Flag { dst, src, .. } => {
            if let Some(&s) = slot.get(src) {
                cur[s] = *dst;
            }
        }
        Instr::Swap { dst, src } => {
            if let Some(&a) = slot.get(&src.0) {
                cur[a] = dst.0;
            }
            if let Some(&c) = slot.get(&src.1) {
                cur[c] = dst.1;
            }
        }
        Instr::Call { results, .. } => {
            for (s, &v) in results.iter().enumerate() {
                if s < cur.len() {
                    cur[s] = v;
                }
            }
        }
    }
}

/// Guard a reordered block by verifying every changed barrier-free segment
/// against the original with `crate::sample::agrees` (when small and
/// memory-free) plus forward and backward interpreter runs.
fn verify_block_sampled(orig: &Block, new_body: &[Instr], order: &[usize]) -> bool {
    let dag = Dag::build(orig);
    let slot = ancilla::slots(orig);
    let mut cur = orig.head.values().to_vec();
    let mut pos = 0usize;

    for seg in dag.segments() {
        while pos < seg.start {
            advance_live(&mut cur, &slot, &orig.body[pos]);
            pos += 1;
        }
        let seg_in = cur.clone();
        while pos < seg.end {
            advance_live(&mut cur, &slot, &orig.body[pos]);
            pos += 1;
        }
        let seg_out = cur.clone();

        let changed = (seg.start..seg.end).any(|i| order[i] != i);
        if !changed {
            continue;
        }

        let old_seg = &orig.body[seg.start..seg.end];
        let new_seg = &new_body[seg.start..seg.end];
        let mut touched: Vec<usize> = (seg.start..seg.end)
            .flat_map(|i| {
                dag.nodes[i]
                    .reads
                    .iter()
                    .chain(&dag.nodes[i].writes)
                    .copied()
            })
            .collect();
        touched.sort_unstable();
        touched.dedup();
        if touched.is_empty() {
            continue;
        }
        let inputs: Vec<Value> = touched.iter().map(|&s| seg_in[s]).collect();
        let outputs: Vec<Value> = touched.iter().map(|&s| seg_out[s]).collect();
        let has_mem = old_seg.iter().any(|i| matches!(i, Instr::Mem { .. }));

        let ma = segment_module(&inputs, old_seg, &outputs);
        let mb = segment_module(&inputs, new_seg, &outputs);
        let (Ok(ca), Ok(cb)) = (wf::check(&ma), wf::check(&mb)) else {
            return false;
        };

        if !has_mem
            && touched.len() <= 12
            && !sample::agrees(&inputs, &outputs, old_seg, new_seg, &outputs)
        {
            return false;
        }

        let mem_words = if has_mem { 64 } else { 0 };
        let mut addr_vars = vec![false; touched.len()];
        if has_mem {
            for ins in old_seg {
                if let Instr::Mem { addr, .. } = ins {
                    addr.each_value(&mut |v| {
                        if let Some(&s) = slot.get(&v)
                            && let Ok(pos) = touched.binary_search(&s)
                        {
                            addr_vars[pos] = true;
                        }
                    });
                }
            }
        }
        let stores = sampled_stores(touched.len(), mem_words, &addr_vars, 24);
        for st in &stores {
            let fa = run(&ca, Dir::Forward, 1, 0, st);
            let fb = run(&cb, Dir::Forward, 1, 0, st);
            if fa != fb {
                return false;
            }
            let ba = run(&ca, Dir::Backward, 1, 0, st);
            let bb = run(&cb, Dir::Backward, 1, 0, st);
            if ba != bb {
                return false;
            }
            if let Ok(end) = &fa
                && run(&cb, Dir::Backward, 1, 0, end) != Ok(st.clone())
            {
                return false;
            }
        }
    }
    true
}

fn unchanged_report(m: &Module) -> SchedReport {
    let mut rep = SchedReport::default();
    for p in m.procs.iter().chain([&m.main]) {
        for (bi, b) in p.blocks.iter().enumerate() {
            let dag = Dag::build(b);
            let orig: Vec<usize> = (0..b.body.len()).collect();
            let s = ScheduleScore::of_order(&dag, &orig);
            rep.blocks_visited += 1;
            rep.pairs_before += s.pairs;
            rep.pairs_after += s.pairs;
            rep.clean_pairs_before += s.clean_pairs;
            rep.clean_pairs_after += s.clean_pairs;
            rep.peak_load_before = rep.peak_load_before.max(s.peak_load);
            rep.peak_load_after = rep.peak_load_after.max(s.peak_load);
            rep.heavy_collisions_before += s.heavy_collisions;
            rep.heavy_collisions_after += s.heavy_collisions;
            rep.blocks.push(BlockReport {
                proc: p.name.clone(),
                block: bi,
                instrs: b.body.len(),
                changed: false,
                before: s,
                after: s,
            });
        }
    }
    rep
}

/// Pass 3 intra-block reversible DAG scheduler with default [`SchedConfig`].
///
/// Opt-in: does not modify `crate::pipeline::optimize`. Returns the module
/// unchanged if `wf::check` or `park::check` fails.
///
/// **Imprecise-trap note.** Independent register updates may move across a
/// memory instruction within a barrier-free segment: R-MIR outcomes remain
/// identical (`Err(Stop::Mem)` carries no state), though intermediate emulator
/// register values at the exact trapping PC can differ on an out-of-bounds
/// memory fault.
pub fn schedule(m: &Module) -> (Module, SchedReport) {
    schedule_with(m, &SchedConfig::default())
}

/// Pass 3 intra-block reversible DAG scheduler with explicit [`SchedConfig`].
pub fn schedule_with(m: &Module, cfg: &SchedConfig) -> (Module, SchedReport) {
    let Ok(checked) = wf::check(m) else {
        return (m.clone(), unchanged_report(m));
    };
    if park::check(&checked).is_err() {
        return (m.clone(), unchanged_report(m));
    }

    let mut out = m.clone();
    let mut rep = SchedReport::default();

    for p in out.procs.iter_mut().chain([&mut out.main]) {
        for (bi, b) in p.blocks.iter_mut().enumerate() {
            let (order, before, after) = schedule_block(b, cfg);
            let mut changed = order.iter().enumerate().any(|(i, &o)| i != o);
            let mut kept_score = before;
            if changed {
                let new_body: Vec<Instr> = order.iter().map(|&i| b.body[i].clone()).collect();
                if verify_block_sampled(b, &new_body, &order) {
                    Arc::make_mut(b).body = new_body;
                    kept_score = after;
                } else {
                    changed = false;
                }
            }
            rep.blocks_visited += 1;
            if changed {
                rep.blocks_changed += 1;
            }
            rep.pairs_before += before.pairs;
            rep.pairs_after += kept_score.pairs;
            rep.clean_pairs_before += before.clean_pairs;
            rep.clean_pairs_after += kept_score.clean_pairs;
            rep.peak_load_before = rep.peak_load_before.max(before.peak_load);
            rep.peak_load_after = rep.peak_load_after.max(kept_score.peak_load);
            rep.heavy_collisions_before += before.heavy_collisions;
            rep.heavy_collisions_after += kept_score.heavy_collisions;
            rep.blocks.push(BlockReport {
                proc: p.name.clone(),
                block: bi,
                instrs: b.body.len(),
                changed,
                before,
                after: kept_score,
            });
        }
    }

    if rep.blocks_changed == 0 {
        return (m.clone(), rep);
    }

    let ok = wf::check(&out).is_ok_and(|c| park::check(&c).is_ok());
    if !ok {
        return (m.clone(), unchanged_report(m));
    }
    (out, rep)
}
