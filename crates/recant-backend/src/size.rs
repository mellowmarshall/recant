//! The size of a compiled program, recounted when one procedure changes
//! (issue #185): the number of instructions [`crate::compile`] gives,
//! without emitting the blocks that did not change.
//!
//! [`crate::compile`] emits each target (`main`, a procedure, an inverted
//! procedure) on its own, under one layout, and joins them; a target's
//! code is its blocks' code in emission order
//! ([`crate::flow::ProcCode::block`]). A far label is a near pair of the
//! same target ([`crate::far`]), so the far fixpoint of the whole program
//! is each target's own fixpoint. [`Sizes::of`] keeps, for each target,
//! every pass of its fixpoint: the far labels and each block's count, the
//! labels its pairs and offsets name, and its pairs and offsets.
//!
//! **A block's code** depends only on its own R-MIR block, the labels of
//! every block's head and tail (which give the emission order, the
//! fall-throughs and the plans), the blocks at the other end of its head's
//! and tail's labels (a landing computes the jump's condition again), the
//! layout, the far labels, whether the target calls, and the calls before
//! it. No other state crosses a block: the head sets the registers'
//! values, and each statement's code is assigned on its own
//! ([`crate::spill::assign`]).
//!
//! [`Sizes::recount`] emits again only the blocks whose code may change
//! (the changed blocks, and the other ends of a changed head's or tail's
//! labels), once, and keeps the other blocks' counts. A block's emission
//! is reused in each later pass of the far fixpoint whose far labels answer
//! its reads the same ([`crate::emitted::Reads::hold`]), and emitted again
//! in a pass where they do not. Each block is counted as it is emitted
//! ([`crate::emitted::Emitted::len`]), not measured from its text, and the
//! blocks' graph ([`crate::flow::Graph`]) is the old one. It gives the
//! count of a whole compile only where that count is the same, and else
//! takes the whole compile ([`Whole`] names each case; `tests/size.rs`
//! drives each one):
//!
//! - **The shape.** The blocks and every head's and tail's kind and labels
//!   are the same, and so are each fork condition's layout predicates
//!   (`prefers_negate`; for a loop, `single_trip` and `is_nonzero_eq`), on
//!   which the emission order depends; the targets called, and each changed
//!   block's calls, are the same (so the targets, their order and every
//!   call site's label).
//! - **The layout.** A registers-only program stays one when the blocks
//!   emitted again fit the registers. A spilled program stays one with the
//!   same frame when the largest number of temporary slots does not
//!   change. Its first block that does not fit the registers (none when
//!   the variables do not fit them) is found again (issue #226): the
//!   blocks emitted again at or before it are emitted under the registers
//!   too, in emission order, and the first that does not fit is the new
//!   one; when all of them fit, it is the old one, unless the old one is
//!   among them (then the next one is not known). A program in the
//!   scratch layout, or a spilled one that may take it (#1046,
//!   [`crate::scratch`]), takes the whole compile.
//! - **The far labels.** The recount runs the target's far fixpoint
//!   ([`crate::far::fixpoint_by`]) again: each pass adds the labels that
//!   its pairs, with the new counts, put out of reach
//!   (`size::pass`, [`crate::far::grows`] by block). A pass under the far
//!   labels of an old pass keeps the old pass's other blocks, whose
//!   emission under them is the same, where each block emitted again has
//!   the same pairs and offsets. A pass under other far labels keeps each
//!   block's emission of the pass before where its reads hold, and emits
//!   it again where they do not.
//! - **The errors.** [`Sizes::of`] runs each target's whole fixpoint
//!   before the next target, where [`crate::compile`] emits every target
//!   in each pass; both find the same first error because an emission's
//!   errors do not depend on the far labels (the far forms add no
//!   temporaries and [`crate::far::inst`] does not fail).
//! - **The offsets.** Each call and return offset (`ADDI r31`) is checked
//!   again from the targets' new starts, as [`crate::compile`] checks it;
//!   where one does not fit (a long call, [`crate::long`]), the count is
//!   the whole compile's.
//!   `BRA` and `CBRA` offsets are within a target; the program is shorter
//!   than their field reaches. The immediates the selection emits are typed
//!   to their fields ([`crate::op`]).

mod long;
mod pass;
mod recount;
mod recount_spill;
mod shape;
mod target;

use crate::far::Far;
use crate::flow::{Graph, ProcCode};
use crate::regs::{Layout, MAX_RESIDENT, SpillModel};
use crate::{Error, Target, callees, compile};
use pass::{Pass, Piece, charge_len};
use recant_mir::ir::{Block, Dir, Instr, Link, Module, Proc};
use recant_mir::wf::Checked;
use std::collections::HashMap;
use std::sync::Arc;
use target::{Fit, Part};

/// A program at most this long has every `BRA`/`CBRA` offset in its
/// 26-bit field.
const NEAR: u32 = 1 << 24;

/// Why [`Sizes::local`] does not give the count, so that
/// [`Sizes::recount`] takes the whole compile (module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whole {
    /// The number of variables differs.
    Vars,
    /// The targets called, or a changed block's calls, differ.
    Calls,
    /// The blocks, or a head's or tail's kind or labels, differ.
    Shape,
    /// A block emitted again does not emit under the layout.
    Emit,
    /// In a spilled program, the first block that does not fit the
    /// registers is emitted again and now fits them.
    Spill,
    /// The largest number of temporary slots changes.
    Slots,
    /// Under an old pass's far labels, a block emitted again has other
    /// pairs or offsets; or a pair's label is not where it was.
    Far,
    /// A call or return offset does not fit, or the program is longer
    /// than [`NEAR`].
    Links,
}

/// A compiled program's size, by target.
#[derive(Clone, Debug)]
pub struct Sizes {
    layout: Layout,
    /// The targets in emission order.
    parts: Vec<Arc<Part>>,
    /// For a spilled program, the first block that does not fit the
    /// registers, as (target, emission position) (`None`: the variables
    /// alone do not fit them).
    first_spill: Option<(usize, usize)>,
    /// Cached per-block spill scoring/pressure model for `Sizes::local` when
    /// `layout.is_spilled()` and `vars > MAX_RESIDENT`.
    spill: Option<SpillModel>,
    /// The whole compile's instructions, where a call or return offset
    /// does not fit (the compile has long calls, [`crate::long`]).
    whole: Option<usize>,
}

/// Incremental count result distinguishing an exact compiled instruction
/// count from a proven `Error::TooFar` link overflow.
#[derive(Clone, Debug)]
pub enum Count {
    /// Compiled instruction count matches [`crate::compile`].
    Exact(Sizes),
    /// Link overflow proven by [`long::count`] without running [`crate::compile`].
    TooFar(Sizes),
}

impl Count {
    /// Exact instruction count, or `None` when [`Count::TooFar`].
    pub fn len(&self) -> Option<usize> {
        match self {
            Count::Exact(s) => Some(s.len()),
            Count::TooFar(_) => None,
        }
    }

    /// Whether the exact instruction count is `Some(0)`.
    pub fn is_empty(&self) -> bool {
        self.len() == Some(0)
    }

    /// Incrementally recount `c` (differing from this count's module only in `proc`).
    pub fn recount(&self, c: &Checked, proc: Option<usize>) -> Result<Count, Error> {
        match self {
            Count::Exact(s) => s.recount_incremental(c, proc, false, true),
            Count::TooFar(s) => s.recount_incremental(c, proc, true, true),
        }
    }
}

impl Sizes {
    /// Compute [`Count`] for `c`, preserving [`Count::TooFar`] when
    /// [`long::count`] proves an `ADDI r31` link overflow.
    pub fn count_of(c: &Checked) -> Result<Count, Error> {
        Sizes::of_inner(c, true)
    }

    /// The sizes of the whole compile of `c` ([`crate::compile`]), from one
    /// emission of each target, or an error where it gives one.
    pub fn of(c: &Checked) -> Result<Sizes, Error> {
        match Sizes::of_inner(c, false)? {
            Count::Exact(s) => Ok(s),
            Count::TooFar(_) => unreachable!("allow_too_far is false"),
        }
    }

    fn of_inner(c: &Checked, allow_too_far: bool) -> Result<Count, Error> {
        let m = c.module();
        let n = m.vars.len();
        let parks = crate::parks(m);
        let stops = crate::has_mem_or_flag(m);
        let mem = |l: Layout| Ok(l.with_memory(0, parks)?.with_stops(stops));
        let targets = targets(m);
        let mut first_spill = None;
        if let Ok(l) = Layout::registers(n) {
            let l = mem(l)?;
            match parts(&targets, l, None) {
                Ok(parts) => return Sizes::checked_count(l, parts, None, None, c, allow_too_far),
                Err((Error::TooManyTemporaries { .. }, at)) => first_spill = Some(at),
                Err((e, _)) => return Err(e),
            }
            if crate::scratch::layout(m, 0).is_some()
                && let Ok(p) = compile(c)
                && p.layout.is_scratch()
            {
                let parts = parts(&targets, p.layout, None).map_err(|(e, _)| e)?;
                return Sizes::checked_count(p.layout, parts, None, None, c, allow_too_far);
            }
        }
        let spill = SpillModel::of(m);
        let try_spilled = |min_res: usize| -> Result<Count, Error> {
            let layout_for = |slots: u32| match &spill {
                Some(sm) => sm.layout(slots, min_res),
                None => Layout::spilled_for_min(m, slots, min_res),
            };
            let zero = mem(layout_for(0)?)?;
            let none = Far::new();
            let mut counted = Vec::with_capacity(targets.len());
            let mut most = 0u32;
            for (t, code, _) in &targets {
                let graph = Arc::new(Graph::of(code, stops));
                let mut pc = ProcCode::counting(code, &graph, *t, zero, (&none, crate::long::NONE));
                let nblocks = pc.order().len();
                let mut pieces = Vec::with_capacity(nblocks);
                let mut slots_t = Vec::with_capacity(nblocks);
                for k in 0..nblocks {
                    let e = pc.block(k)?;
                    most = most.max(e.slots);
                    slots_t.push(e.slots);
                    pieces.push(Arc::new(Piece::from_emitted(e)));
                }
                counted.push((graph, pieces, slots_t));
            }
            let l = mem(layout_for(most)?)?;
            let mut out = Vec::with_capacity(targets.len());
            for ((t, code, src_blocks), (graph, mut pieces, slots_t)) in targets.iter().zip(counted)
            {
                if *t == Target::Main && most > 0 && zero.stack_start() == 0 {
                    let main_calls = code
                        .blocks
                        .iter()
                        .any(|b| b.body.iter().any(|i| matches!(i, Instr::Call { .. })));
                    if main_calls {
                        let mut pc =
                            ProcCode::counting(code, &graph, *t, l, (&none, crate::long::NONE));
                        for (k, &bi) in graph.order().iter().enumerate() {
                            let b = &code.blocks[bi];
                            if matches!(b.head, Link::Ends(_)) || matches!(b.tail, Link::Ends(_)) {
                                let e = pc.block(k)?;
                                pieces[k] = Arc::new(Piece::from_emitted(e));
                            }
                        }
                    }
                }
                for p in &pieces {
                    charge_len(p.len);
                }
                let pass0 = Pass::new(Arc::new(Far::new()), pieces);
                let part = Part::emit_from_pass0(
                    code.clone(),
                    src_blocks.clone(),
                    graph,
                    *t,
                    l,
                    pass0,
                    slots_t,
                )
                .map_err(|(e, _)| e)?;
                out.push(Arc::new(part));
            }
            Sizes::checked_count(l, out, first_spill, spill.clone(), c, allow_too_far)
        };
        let min_res = Layout::min_resident_for(n, 0);
        match try_spilled(min_res) {
            Err(Error::TooManyTemporaries { .. } | Error::TooMuchMemory { .. })
                if min_res < MAX_RESIDENT =>
            {
                try_spilled(MAX_RESIDENT)
            }
            res => res,
        }
    }

    fn checked_count(
        layout: Layout,
        parts: Vec<Arc<Part>>,
        first_spill: Option<(usize, usize)>,
        spill: Option<SpillModel>,
        c: &Checked,
        allow_too_far: bool,
    ) -> Result<Count, Error> {
        let s = Sizes {
            layout,
            parts,
            first_spill,
            spill,
            whole: None,
        };
        match s.links_fit() {
            Ok(true) => Ok(Count::Exact(s)),
            _ => match self::long::count(s.layout, &s.parts) {
                self::long::LongCount::Exact(len) => {
                    charge_len(len);
                    Ok(Count::Exact(Sizes {
                        whole: Some(len as usize),
                        ..s
                    }))
                }
                self::long::LongCount::TooFar if allow_too_far => Ok(Count::TooFar(s)),
                self::long::LongCount::TooFar | self::long::LongCount::Fallback => {
                    compile(c).map(|p| {
                        Count::Exact(Sizes {
                            whole: Some(p.program.machine.prog.len()),
                            ..s
                        })
                    })
                }
            },
        }
    }

    /// The program's instructions.
    pub fn len(&self) -> usize {
        let parts = || self.parts.iter().map(|p| p.len as usize).sum();
        self.whole.unwrap_or_else(parts)
    }

    /// Whether the program has no instructions (it always has `main`'s).
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The sizes of `c`, a module that differs from this one's only in
    /// procedure `proc` (`None`: `main`): the blocks whose code may change
    /// emitted again, the others' counts kept, where that gives the whole
    /// compile's count (module docs); else the whole compile
    /// ([`Sizes::of`]).
    pub fn recount(&self, c: &Checked, proc: Option<usize>) -> Result<Sizes, Error> {
        match self.recount_incremental(c, proc, false, false)? {
            Count::Exact(s) => Ok(s),
            Count::TooFar(_) => unreachable!("allow_too_far is false"),
        }
    }

    /// [`Sizes::recount`] without the whole compile: where the counts kept
    /// may not be the whole compile's, why ([`Whole`]).
    pub fn local(&self, m: &Module, proc: Option<usize>) -> Result<Sizes, Whole> {
        let sizes = self.local_parts(m, proc)?;
        match sizes.links_fit() {
            Ok(true) => Ok(sizes),
            _ => Err(Whole::Links),
        }
    }

    fn local_parts(&self, m: &Module, proc: Option<usize>) -> Result<Sizes, Whole> {
        let changed = |t: Target| match (t, proc) {
            (Target::Main, None) => true,
            (Target::Proc(i, _), Some(j)) => i == j,
            _ => false,
        };
        if m.vars.len() != self.layout.vars() {
            return Err(Whole::Vars);
        }
        // whether a compile takes the scratch layout (#1046) is the whole
        // compile's to say: a scratch program, or a spilled one it may fit
        let may_scratch = self.layout.is_spilled() && crate::scratch::layout(m, 0).is_some();
        if self.layout.is_scratch() || may_scratch {
            return Err(Whole::Spill);
        }
        let parks = crate::parks(m);
        let stops = crate::has_mem_or_flag(m);
        if parks != self.layout.parks() || stops != self.layout.stops() {
            return Err(Whole::Spill);
        }
        let mem = |l: Layout| {
            l.with_memory(0, parks)
                .map(|l| l.with_stops(stops))
                .map_err(|_| Whole::Spill)
        };
        let mut resolved = vec![None; self.parts.len()];
        for (i, p) in self.parts.iter().enumerate() {
            if changed(p.target) {
                resolved[i] = p.resolve_code(m);
            }
        }
        let mut next_spill = None;
        if self.layout.is_spilled() {
            let fast_ok = self.spill.as_ref().is_some()
                && self
                    .parts
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| changed(p.target))
                    .all(|(i, p)| {
                        resolved[i]
                            .as_ref()
                            .is_some_and(|(code, _)| p.same_shape_and_calls(code, stops))
                    });
            let (layout_ok, updated) = if fast_ok {
                match self
                    .spill
                    .as_ref()
                    .unwrap()
                    .update(m, proc, self.layout.temp_slots())
                {
                    Ok((l, sm)) => (mem(l).ok() == Some(self.layout), Some(sm)),
                    Err(()) => (
                        Layout::spilled_for(m, self.layout.temp_slots())
                            .map_err(|_| Whole::Spill)
                            .and_then(mem)
                            .ok()
                            == Some(self.layout),
                        None,
                    ),
                }
            } else {
                (
                    Layout::spilled_for(m, self.layout.temp_slots())
                        .map_err(|_| Whole::Spill)
                        .and_then(mem)
                        .ok()
                        == Some(self.layout),
                    None,
                )
            };
            if !layout_ok {
                return Err(Whole::Spill);
            }
            next_spill = updated;
        }
        let mut parts = self.parts.clone();
        let mut first_spill = self.first_spill;
        for (i, p) in parts.iter_mut().enumerate() {
            if !target_changed(p.target, proc) {
                continue;
            }
            // in a spilled program, a target at or before the first block
            // that does not fit the registers finds it again
            let fit = match first_spill {
                Some((f, k)) if self.layout.is_spilled() && i <= f => Some(Fit {
                    regs: mem(Layout::registers(m.vars.len()).map_err(|_| Whole::Spill)?)?,
                    first: (i == f).then_some(k),
                }),
                _ => None,
            };
            let (code, src_blocks) = resolved[i].take().ok_or(Whole::Calls)?;
            let (part, first) = p.again(&code, src_blocks, self.layout, fit)?;
            *p = Arc::new(part);
            if let Some(k) = first {
                first_spill = Some((i, k));
            }
        }
        if self.layout.is_spilled()
            && parts
                .iter()
                .flat_map(|p| &p.slots)
                .copied()
                .max()
                .unwrap_or(0)
                != self.layout.temp_slots()
        {
            return Err(Whole::Slots);
        }
        Ok(Sizes {
            layout: self.layout,
            parts,
            first_spill,
            spill: next_spill,
            whole: None,
        })
    }

    #[cfg(test)]
    fn long_len(&self) -> Option<u32> {
        match self::long::count(self.layout, &self.parts) {
            self::long::LongCount::Exact(len) => Some(len),
            self::long::LongCount::TooFar | self::long::LongCount::Fallback => None,
        }
    }

    fn charge_passes(&self) {
        let mut total = 0u64;
        for part in &self.parts {
            for pass in &part.passes {
                for piece in &pass.pieces {
                    total += u64::from(piece.len);
                }
            }
        }
        recant_meter::charge(recant_meter::Unit::Compile, total);
    }

    /// Whether every call and return offset fits its signed 16-bit
    /// immediate, as [`crate::compile`] checks it, and the program is
    /// within [`NEAR`] (`Err`: a label an offset names is missing).
    fn links_fit(&self) -> Result<bool, ()> {
        let mut start = 0u32;
        let mut starts = Vec::with_capacity(self.parts.len());
        let mut fit = true;
        let mut has_ext = false;
        for p in &self.parts {
            starts.push(start);
            match p.own_links_fit {
                Ok(ok) => fit &= ok,
                Err(()) => return Err(()),
            }
            has_ext |= !p.ext_links.is_empty();
            start += p.len;
        }
        fit &= start <= NEAR;
        if !has_ext {
            return Ok(fit);
        }
        let mut at = HashMap::with_capacity(self.parts.len() * 2);
        for (p, &s) in self.parts.iter().zip(&starts) {
            if let Some(o) = p.entry_off {
                at.insert(p.entry_label.as_str(), i64::from(s + o));
            }
            if let Some(o) = p.exit_off {
                at.insert(p.exit_label.as_str(), i64::from(s + o));
            }
        }
        for (p, &s) in self.parts.iter().zip(&starts) {
            for (to, lo, hi) in &p.ext_links {
                let Some(&a) = at.get(to.as_str()) else {
                    return Err(());
                };
                fit &= i16::try_from(a - i64::from(s + *lo)).is_ok()
                    && i16::try_from(a - i64::from(s + *hi)).is_ok();
            }
        }
        Ok(fit)
    }
}

pub(super) fn target_changed(t: Target, proc: Option<usize>) -> bool {
    match (t, proc) {
        (Target::Main, None) => true,
        (Target::Proc(i, _), Some(j)) => i == j,
        _ => false,
    }
}

/// The targets of `m` with their code, in the order [`crate::compile`]
/// finds them from `main`.
fn targets(m: &Module) -> Vec<(Target, Proc, Vec<Arc<Block>>)> {
    let mut found = vec![Target::Main];
    let mut out = Vec::new();
    let mut k = 0;
    while let Some(&t) = found.get(k) {
        k += 1;
        let Some(code) = t.code(m) else {
            continue;
        };
        for c in callees(&code) {
            if !found.contains(&c) {
                found.push(c);
            }
        }
        let src_blocks = match t {
            Target::Proc(i, Dir::Backward) => m.procs[i].blocks.iter().rev().cloned().collect(),
            _ => Vec::new(),
        };
        out.push((t, code.into_owned(), src_blocks));
    }
    out
}

type PartsResult = Result<Vec<Arc<Part>>, (Error, (usize, usize))>;

/// Each target's code under `layout` (with each block's slots of the
/// first spilled emission), or the first error, with the (target,
/// emission position) of the block that fails.
fn parts(
    targets: &[(Target, Proc, Vec<Arc<Block>>)],
    layout: Layout,
    slots: Option<Vec<Vec<u32>>>,
) -> PartsResult {
    let mut slots = slots.map(Vec::into_iter);
    let mut out = Vec::new();
    for (i, (t, code, src_blocks)) in targets.iter().enumerate() {
        let s = slots.as_mut().and_then(Iterator::next).unwrap_or_default();
        out.push(Arc::new(
            Part::emit(code.clone(), src_blocks.clone(), *t, layout, s)
                .map_err(|(e, k)| (e, (i, k)))?,
        ));
    }
    Ok(out)
}
