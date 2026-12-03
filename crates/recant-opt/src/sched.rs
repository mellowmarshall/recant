//! Pass 3, slices 1 to 3 (issues #879, #909, #920, #941, #27, #36): opt-in
//! intra-block reversible R-MIR DAG scheduler.
//!
//! Reorders instructions within barrier-free segments of each basic block
//! (`Instr::Update`, `Instr::Swap`, `Instr::Mem`, and exact-footprint
//! `Instr::Call`s, stopping at `Instr::Flag`, barrier calls, and `If`/`Loop`
//! block boundaries) using a deterministic beam scheduler ([`beam`]) over the
//! exact data-dependence DAG ([`dag::Dag`]). Slice 2 replaces the blanket call
//! barrier with exact callee register hazards from
//! [`crate::call_ancilla::summarize`] ([`calls`]), keeping a full barrier for
//! unknown, recursive, impure (`Mem`/`Flag`), or non-in-place call sites.
//! Slice 3 schedules each chain of blocks joined by assertion-only diamonds
//! (native array bounds checks and `local`/`delocal` zero checks) as one
//! superblock, with each exit assertion an ordered guard node ([`guards`]).
//!
//! **Exact bijection preservation.** Every topological ordering of
//! [`dag::Dag`] preserves RAW, WAR, and WAW on all store slots (including
//! every slot a callee reads or writes), the total order of memory accesses
//! and calls, and flag and call barriers, so every scheduled block is an
//! exact forward AND backward bijection on all 32-bit stores and data
//! memories. The order is applied with [`calls::rethread`]: an order that
//! moves nothing across a call needs no SSA renaming (it is the identity
//! there), and an update that crosses an exact call consumes and reads the
//! live value of its slot at its new position (a call consumes one value per
//! slot, even for slots its callee never touches, whose words it leaves
//! unchanged), so the rethreaded block stays well formed (`wf::check`).
//!
//! **Adiabatic objective.** Schedules maximize greedy adjacent Invariant-9
//! dual-issue pairs (`W_A ∩ (R_B ∪ W_B) = ∅ ∧ W_B ∩ (R_A ∪ W_A) = ∅`,
//! matching `recant-core-model::bundle`), prioritizing pairs that avoid shared
//! backend temporary registers, never raise the original order's peak
//! register-file operand reads in one issue group except to gain pairs
//! (#941), and break ties by reducing peak per-slot capacitance weight,
//! heavy functional sub-island collisions (`Mul`, `Mem`, `Add`, `Shift`), and
//! sum-of-squares slot load variance (UNCALIBRATED `[I]` weights: no `#23` gate
//! criterion covers them). A procedure's last block pairs its trailing slot with the
//! return epilogue ([`dag::Exit`]).
//!
//! **Guards and opt-in status.** Every transformed module is guarded by
//! `dag::Dag::verify_order`, `recant_mir::wf::check`, `recant_mir::park::check`,
//! and forward + backward sampled interpreter agreement (`crate::sample`;
//! segments that contain calls run with the module's procedure table).
//! This pass is opt-in and does NOT alter `crate::pipeline::optimize`.

pub mod beam;
pub mod calls;
pub mod dag;
pub mod guards;
mod issue;
mod validation;

use crate::ancilla;
use crate::sample;
pub use beam::{ScheduleScore, schedule_block};
use calls::Footprints;
use dag::{Dag, Exit};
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

impl SchedReport {
    /// Add one block's summary to the module totals.
    fn add(&mut self, r: BlockReport) {
        self.blocks_visited += 1;
        self.blocks_changed += usize::from(r.changed);
        self.pairs_before += r.before.pairs;
        self.pairs_after += r.after.pairs;
        self.clean_pairs_before += r.before.clean_pairs;
        self.clean_pairs_after += r.after.clean_pairs;
        self.peak_load_before = self.peak_load_before.max(r.before.peak_load);
        self.peak_load_after = self.peak_load_after.max(r.after.peak_load);
        self.heavy_collisions_before += r.before.heavy_collisions;
        self.heavy_collisions_after += r.after.heavy_collisions;
        self.blocks.push(r);
    }
}

/// Fuel for sampled runs of segments that contain calls (each call level
/// costs one unit; callee loops get the remaining fuel as their budget).
const CALL_FUEL: u32 = 64;

/// Build a standalone single-block module for sampled segment verification.
/// A segment with calls takes the whole store and the procedure table of
/// `ctx`; any other segment takes only its touched slots and no procedures.
fn segment_module(
    ctx: Option<&Module>,
    inputs: &[Value],
    body: &[Instr],
    outputs: &[Value],
) -> Module {
    let (vars, procs) = match ctx {
        Some(m) => (m.vars.clone(), m.procs.clone()),
        None => (
            (0..inputs.len()).map(|i| format!("s{i}")).collect(),
            Vec::new(),
        ),
    };
    Module {
        vars,
        procs,
        main: Proc {
            borrowed: Vec::new(),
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

/// Zero most slots of every other random call-segment sample so callee entry
/// assertions (zero-bracketed locals, loop indices) also pass on real paths.
fn zero_mask(stores: &mut [Vec<u32>], n_vars: usize) {
    for (k, st) in stores.iter_mut().enumerate().skip(2) {
        if k % 2 == 0 {
            for (v, w) in st.iter_mut().take(n_vars).enumerate() {
                if (k + v) % 3 != 0 {
                    *w = 0;
                }
            }
        }
    }
}

/// Guard a reordered and rethreaded block `new` ([`calls::rethread`]) of
/// module `m` by verifying every changed barrier-free segment against the
/// original with `crate::sample::agrees` (when small, memory-free, call-free,
/// and identically named) plus forward and backward interpreter runs.
fn verify_block_sampled(
    m: &Module,
    calls: &Footprints,
    orig: &Block,
    new: &Block,
    order: &[usize],
) -> bool {
    let dag = Dag::build(orig, calls);
    let (slot_a, slot_b) = (ancilla::slots(orig), ancilla::slots(new));
    let mut cur_a = orig.head.values().to_vec();
    let mut cur_b = new.head.values().to_vec();
    let mut pos = 0usize;
    let step = |cur_a: &mut Vec<Value>, cur_b: &mut Vec<Value>, k: usize| {
        advance_live(cur_a, &slot_a, &orig.body[k]);
        advance_live(cur_b, &slot_b, &new.body[k]);
    };

    for seg in dag.segments() {
        while pos < seg.start {
            step(&mut cur_a, &mut cur_b, pos);
            pos += 1;
        }
        let (in_a, in_b) = (cur_a.clone(), cur_b.clone());
        while pos < seg.end {
            step(&mut cur_a, &mut cur_b, pos);
            pos += 1;
        }

        let changed = (seg.start..seg.end).any(|i| order[i] != i);
        if !changed {
            continue;
        }

        let old_seg = &orig.body[seg.start..seg.end];
        let new_seg = &new.body[seg.start..seg.end];
        let has_call = old_seg.iter().any(|i| matches!(i, Instr::Call { .. }));
        let mut touched: Vec<usize> = if has_call {
            (0..dag.vars).collect()
        } else {
            (seg.start..seg.end)
                .flat_map(|i| {
                    dag.nodes[i]
                        .reads
                        .iter()
                        .chain(&dag.nodes[i].writes)
                        .copied()
                })
                .collect()
        };
        touched.sort_unstable();
        touched.dedup();
        if touched.is_empty() {
            continue;
        }
        let pick = |cur: &[Value]| -> Vec<Value> { touched.iter().map(|&s| cur[s]).collect() };
        let (inputs_a, outputs_a) = (pick(&in_a), pick(&cur_a));
        let (inputs_b, outputs_b) = (pick(&in_b), pick(&cur_b));
        let has_mem = old_seg.iter().any(|i| matches!(i, Instr::Mem { .. }));

        let ctx = has_call.then_some(m);
        let mut ma = segment_module(ctx, &inputs_a, old_seg, &outputs_a);
        let mut mb = segment_module(ctx, &inputs_b, new_seg, &outputs_b);
        if has_call {
            validation::prune_pair(&mut ma, &mut mb);
        }
        let Ok(ca) = wf::check(&ma) else { return false };
        let checked = if has_call {
            ca.kept().recheck(&mb, None).0
        } else {
            wf::check(&mb)
        };
        let Ok(cb) = checked else { return false };

        if !has_mem
            && !has_call
            && inputs_a == inputs_b
            && touched.len() <= 12
            && !sample::agrees(&inputs_a, &outputs_a, old_seg, new_seg, &outputs_b)
        {
            return false;
        }

        let mem_words = if has_mem { 64 } else { 0 };
        let mut addr_vars = vec![false; touched.len()];
        if has_mem {
            for ins in old_seg {
                if let Instr::Mem { addr, .. } = ins {
                    addr.each_value(&mut |v| {
                        if let Some(&s) = slot_a.get(&v)
                            && let Ok(pos) = touched.binary_search(&s)
                        {
                            addr_vars[pos] = true;
                        }
                    });
                }
            }
        }
        let mut stores = sampled_stores(touched.len(), mem_words, &addr_vars, 24);
        let fuel = if has_call {
            zero_mask(&mut stores, touched.len());
            CALL_FUEL
        } else {
            1
        };
        for st in &stores {
            let fa = run(&ca, Dir::Forward, fuel, 0, st);
            let fb = run(&cb, Dir::Forward, fuel, 0, st);
            if fa != fb {
                return false;
            }
            let ba = run(&ca, Dir::Backward, fuel, 0, st);
            let bb = run(&cb, Dir::Backward, fuel, 0, st);
            if ba != bb {
                return false;
            }
            if let Ok(end) = &fa
                && run(&cb, Dir::Backward, fuel, 0, end) != Ok(st.clone())
            {
                return false;
            }
        }
    }
    true
}

fn unchanged_report(m: &Module, calls: &Footprints) -> SchedReport {
    let mut rep = SchedReport::default();
    for p in m.procs.iter().chain([&m.main]) {
        let mut chained: Vec<Option<BlockReport>> = vec![None; p.blocks.len()];
        for chain in guards::chains(p) {
            for r in guards::unchanged(m, p, &chain, calls) {
                let bi = r.block;
                chained[bi] = Some(r);
            }
        }
        for (bi, b) in p.blocks.iter().enumerate() {
            if let Some(r) = chained[bi].take() {
                rep.add(r);
                continue;
            }
            let dag = block_dag(m, p, b, calls);
            let orig: Vec<usize> = (0..b.body.len()).collect();
            let s = ScheduleScore::of_order(&dag, &orig);
            rep.add(BlockReport {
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

/// The DAG of block `b` of procedure `p` of `m`, with its procedure exit.
fn block_dag(m: &Module, p: &Proc, b: &Block, calls: &Footprints) -> Dag {
    let mut dag = Dag::build(b, calls);
    dag.exit = Exit::of(m, p, &b.tail);
    dag
}

/// Schedule block `bi` of procedure `p` alone, returning its report and its
/// new block when the order changed and passed every guard.
fn schedule_one(
    m: &Module,
    p: &Proc,
    bi: usize,
    calls: &Footprints,
    cfg: &SchedConfig,
) -> (BlockReport, Option<Block>) {
    let b = &p.blocks[bi];
    let (order, before, after) = beam::schedule_dag(&block_dag(m, p, b, calls), cfg);
    let new = order
        .iter()
        .enumerate()
        .any(|(i, &o)| i != o)
        .then(|| calls::rethread(b, &order))
        .filter(|nb| verify_block_sampled(m, calls, b, nb, &order));
    let rep = BlockReport {
        proc: p.name.clone(),
        block: bi,
        instrs: b.body.len(),
        changed: new.is_some(),
        before,
        after: if new.is_some() { after } else { before },
    };
    (rep, new)
}

/// Pass 3 intra-block reversible DAG scheduler with default [`SchedConfig`].
///
/// Opt-in: does not modify `crate::pipeline::optimize`. Returns the module
/// unchanged if `wf::check` or `park::check` fails.
///
/// **Imprecise-trap note.** Independent register updates may move across a
/// memory instruction, an exact-footprint call, or an assertion guard
/// ([`guards`]) within a barrier-free segment: R-MIR outcomes remain
/// identical (a stop carries no state, and memory accesses, calls, and
/// guards keep their relative order, so the first stop is the same), though
/// intermediate emulator register values at the exact trapping PC can differ
/// on an out-of-bounds memory fault, a failed assertion (`TCome`), or a stop
/// inside a callee.
pub fn schedule(m: &Module) -> (Module, SchedReport) {
    schedule_with(m, &SchedConfig::default())
}

/// Pass 3 intra-block reversible DAG scheduler with explicit [`SchedConfig`].
///
/// Call sites are scheduled by exact callee footprints
/// ([`Footprints::of`]); a module that fails `wf::check` is reported with
/// every call kept as a barrier ([`Footprints::opaque`]).
pub fn schedule_with(m: &Module, cfg: &SchedConfig) -> (Module, SchedReport) {
    let Ok(checked) = wf::check(m) else {
        return (m.clone(), unchanged_report(m, &Footprints::opaque()));
    };
    let calls = Footprints::of(m);
    if m.any_expr(recant_mir::ir::Expr::can_assert) || park::check(&checked).is_err() {
        return (m.clone(), unchanged_report(m, &calls));
    }

    let mut out = m.clone();
    let mut rep = SchedReport::default();
    let procs: Vec<&Proc> = m.procs.iter().chain([&m.main]).collect();
    for (pi, p) in procs.into_iter().enumerate() {
        let mut reports: Vec<Option<BlockReport>> = vec![None; p.blocks.len()];
        let mut new_blocks: Vec<(usize, Block)> = Vec::new();
        for chain in guards::chains(p) {
            let (blocks, reps) = guards::schedule_chain(m, p, &chain, &calls, cfg);
            for r in reps {
                let bi = r.block;
                reports[bi] = Some(r);
            }
            let changed = blocks
                .into_iter()
                .flat_map(|bs| chain.members.iter().copied().zip(bs));
            new_blocks.extend(changed.filter(|(bi, nb)| *nb != *p.blocks[*bi]));
        }
        for (bi, slot) in reports.iter_mut().enumerate() {
            if slot.is_none() {
                let (r, nb) = schedule_one(m, p, bi, &calls, cfg);
                *slot = Some(r);
                new_blocks.extend(nb.map(|nb| (bi, nb)));
            }
        }
        let target = out.procs.get_mut(pi).unwrap_or(&mut out.main);
        for (bi, nb) in new_blocks {
            target.blocks[bi] = Arc::new(nb);
        }
        reports.into_iter().flatten().for_each(|r| rep.add(r));
    }

    if rep.blocks_changed == 0 {
        return (m.clone(), rep);
    }

    let ok = wf::check(&out).is_ok_and(|c| park::check(&c).is_ok());
    if !ok {
        return (m.clone(), unchanged_report(m, &calls));
    }
    (out, rep)
}
