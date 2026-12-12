//! One target's size by block ([`super`]): every pass of its far
//! fixpoint ([`super::pass`]), and the recount that emits again only the
//! blocks whose code may change.

use super::Whole;
use super::pass::{Pass, Piece, charge};
use super::shape::changed;
use crate::emitted::Emitted;
use crate::far::Far;
use crate::flow::{Graph, ProcCode};
use crate::long;
use crate::regs::Layout;
use crate::{Error, Target, callees};
use recant_mir::ir::{Block, Dir, Module, Proc};
use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

/// Outcome of probing a target under the registers-only layout during recount.
pub(super) enum FitProbe {
    /// A changed block at emission position `k` fails with `TooManyTemporaries`.
    Found(usize),
    /// All probed blocks fit and the old first spilling block (if any) was not
    /// among the re-emitted blocks.
    Unchanged(Option<usize>),
    /// The old first spilling block `k` in this target now fits registers.
    OldFits(usize),
}

/// In a spilled program, a target at or before the first block that does
/// not fit the registers ([`super::Sizes::of`]'s first emission, under
/// the registers layout, stops there).
pub(super) struct Fit {
    /// The registers-only layout.
    pub(super) regs: Layout,
    /// That block's emission position, when it is in this target.
    pub(super) first: Option<usize>,
}

impl Fit {
    /// Probe `again` blocks at or before `self.first` under `self.regs`.
    pub(super) fn probe(
        &self,
        code: &Proc,
        (t, graph): (Target, &Graph),
        again: &BTreeSet<usize>,
        allow_old_fits: bool,
    ) -> Result<FitProbe, Whole> {
        let none = Far::new();
        let mut pc = ProcCode::counting(code, graph, t, self.regs, (&none, long::NONE));
        for &k in again
            .iter()
            .take_while(|k| self.first.is_none_or(|f| **k <= f))
        {
            match pc.block(k) {
                Err(Error::TooManyTemporaries { .. }) => return Ok(FitProbe::Found(k)),
                Err(_) => return Err(Whole::Emit),
                Ok(e) if Some(k) == self.first => {
                    if !allow_old_fits {
                        return Err(Whole::Spill);
                    }
                    charge(&e);
                    return Ok(FitProbe::OldFits(k));
                }
                Ok(e) => charge(&e),
            }
        }
        Ok(FitProbe::Unchanged(self.first))
    }
}

/// One target's emitted code, counted.
#[derive(Clone, Debug)]
pub(super) struct Part {
    pub(super) target: Target,
    /// Its R-MIR code's blocks (a recount shares the blocks that do not
    /// change).
    blocks: Vec<Arc<Block>>,
    src_blocks: Vec<Arc<Block>>,
    /// How they are joined, shared by a recount that keeps it.
    graph: Arc<Graph>,
    /// Its far fixpoint's passes; the last is its code.
    pub(super) passes: Vec<Pass>,
    /// The temporary slots of each block's first spilled emission, in
    /// emission order (no far labels; empty in a registers-only program).
    pub(super) slots: Vec<u32>,
    /// The targets it calls, in order.
    calls: Vec<Target>,
    /// Its instructions.
    pub(super) len: u32,
    pub(super) entry_label: String,
    pub(super) exit_label: String,
    pub(super) entry_off: Option<u32>,
    pub(super) exit_off: Option<u32>,
    /// Whether this target's intra-target `ADDI r31` offsets fit (`Err` if a
    /// referenced local label is missing).
    pub(super) own_links_fit: Result<bool, ()>,
    /// External `ADDI r31` link targets with `(target_label, min_from_off, max_from_off)`.
    pub(super) ext_links: Vec<(String, u32, u32)>,
}

fn find_label_offset(pieces: &[Arc<Piece>], label: &str) -> Option<u32> {
    let mut out = None;
    let mut start = 0u32;
    for p in pieces {
        for (l, o) in &p.labels {
            if l == label {
                out = Some(start + *o);
            }
        }
        start += p.len;
    }
    out
}

impl Part {
    pub(super) fn blocks(&self) -> &[Arc<Block>] {
        &self.blocks
    }

    pub(super) fn src_blocks(&self) -> &[Arc<Block>] {
        &self.src_blocks
    }

    pub(super) fn graph(&self) -> &Arc<Graph> {
        &self.graph
    }

    pub(super) fn calls(&self) -> &[Target] {
        &self.calls
    }

    pub(super) fn proc_view(&self) -> Proc {
        Proc {
            borrowed: Vec::new(),
            name: String::new(),
            blocks: self.blocks.clone(),
        }
    }

    /// Target `t`'s code under `layout` (the error, with the emission
    /// position of the block that fails).
    pub(super) fn emit(
        code: Proc,
        src_blocks: Vec<Arc<Block>>,
        t: Target,
        layout: Layout,
        slots: Vec<u32>,
    ) -> Result<Part, (Error, usize)> {
        let graph = Arc::new(Graph::of(&code, layout.stops()));
        let pass0 = Pass::emit(&code, &graph, t, layout, &Far::new())?;
        Part::emit_from_pass0(code, src_blocks, graph, t, layout, pass0, slots)
    }

    /// Emit spilled target `t` using a pre-built `graph`, recording per-block
    /// temporary slots on pass 0.
    pub(super) fn emit_spilled(
        code: Proc,
        src_blocks: Vec<Arc<Block>>,
        graph: Arc<Graph>,
        t: Target,
        layout: Layout,
    ) -> Result<Part, (Error, usize)> {
        let none = Far::new();
        let mut pc = ProcCode::counting(&code, &graph, t, layout, (&none, long::NONE));
        let nblocks = graph.order().len();
        let mut pieces = Vec::with_capacity(nblocks);
        let mut slots = Vec::with_capacity(nblocks);
        for k in 0..nblocks {
            let e = pc.block(k).map_err(|e| (e, k))?;
            slots.push(e.slots);
            charge(&e);
            pieces.push(Arc::new(Piece::from_emitted(e)));
        }
        let pass0 = Pass::new(Arc::new(Far::new()), pieces);
        Part::emit_from_pass0(code, src_blocks, graph, t, layout, pass0, slots)
    }

    pub(super) fn emit_from_pass0(
        code: Proc,
        src_blocks: Vec<Arc<Block>>,
        graph: Arc<Graph>,
        t: Target,
        layout: Layout,
        pass0: Pass,
        slots: Vec<u32>,
    ) -> Result<Part, (Error, usize)> {
        let mut passes = vec![pass0];
        let mut far = Far::new();
        loop {
            let add = passes.last().unwrap().grows().map_err(|e| (e, 0))?;
            if add.is_empty() {
                break;
            }
            far.extend(add);
            let prev = passes.last().unwrap();
            let next = Pass::emit_from_prev(prev, &code, &graph, t, layout, &far)?;
            passes.push(next);
        }
        let calls = callees(&code).collect();
        Ok(Part::new(
            t,
            (code.blocks, src_blocks, graph),
            calls,
            passes,
            slots,
        ))
    }

    /// Re-emit only the blocks at emission positions `redo` in pass 0 under
    /// `layout`, keeping all other pass-0 pieces and running the far fixpoint
    /// from the updated pass 0.
    pub(super) fn reemit_blocks(
        &self,
        code: &Proc,
        src_blocks: Vec<Arc<Block>>,
        layout: Layout,
        redo: &BTreeSet<usize>,
    ) -> Result<Part, Error> {
        let none = Far::new();
        let mut pc =
            ProcCode::counting(code, &self.graph, self.target, layout, (&none, long::NONE));
        let mut pieces = self.passes[0].pieces.clone();
        let mut slots = self.slots.clone();
        for &k in redo {
            let e = pc.block(k)?;
            if layout.is_spilled() {
                slots[k] = e.slots;
            }
            charge(&e);
            pieces[k] = Arc::new(Piece::from_emitted(e));
        }
        let pass0 = Pass::new(Arc::new(Far::new()), pieces);
        Part::emit_from_pass0(
            code.clone(),
            src_blocks,
            Arc::clone(&self.graph),
            self.target,
            layout,
            pass0,
            slots,
        )
        .map_err(|(e, _)| e)
    }

    pub(super) fn resolve_code<'a>(
        &self,
        m: &'a Module,
    ) -> Option<(Cow<'a, Proc>, Vec<Arc<Block>>)> {
        match self.target {
            Target::Main => Some((Cow::Borrowed(&m.main), Vec::new())),
            Target::Proc(i, Dir::Forward) => m.procs.get(i).map(|p| (Cow::Borrowed(p), Vec::new())),
            Target::Proc(i, Dir::Backward) => {
                let fwd = m.procs.get(i)?;
                let n = fwd.blocks.len();
                let new_src: Vec<Arc<Block>> = fwd.blocks.iter().rev().cloned().collect();
                let blocks = if n == self.src_blocks.len() && n == self.blocks.len() {
                    (0..n)
                        .map(|bi| {
                            if Arc::ptr_eq(&self.src_blocks[bi], &new_src[bi]) {
                                Arc::clone(&self.blocks[bi])
                            } else {
                                Arc::new(recant_mir::invert::block(&new_src[bi]))
                            }
                        })
                        .collect()
                } else {
                    let mut by_src: HashMap<usize, &Arc<Block>> =
                        HashMap::with_capacity(self.src_blocks.len());
                    for (src, inv) in self.src_blocks.iter().zip(&self.blocks) {
                        by_src.insert(Arc::as_ptr(src) as usize, inv);
                    }
                    new_src
                        .iter()
                        .map(|b| match by_src.get(&(Arc::as_ptr(b) as usize)) {
                            Some(&inv) => Arc::clone(inv),
                            None => Arc::new(recant_mir::invert::block(b)),
                        })
                        .collect()
                };
                Some((
                    Cow::Owned(Proc {
                        borrowed: fwd.borrowed.clone(),
                        name: fwd.name.clone(),
                        blocks,
                    }),
                    new_src,
                ))
            }
        }
    }

    fn new(
        target: Target,
        (blocks, src_blocks, graph): (Vec<Arc<Block>>, Vec<Arc<Block>>, Arc<Graph>),
        calls: Vec<Target>,
        passes: Vec<Pass>,
        slots: Vec<u32>,
    ) -> Part {
        let last = passes.last().map(|p| p.pieces.as_slice()).unwrap_or(&[]);
        let (entry_label, exit_label) = (target.entry(), target.exit());
        let (mut entry_off, mut exit_off, mut len) = (None, None, 0u32);
        for p in last {
            for (l, o) in &p.labels {
                if l == &entry_label {
                    entry_off = Some(len + *o);
                } else if l == &exit_label {
                    exit_off = Some(len + *o);
                }
            }
            len += p.len;
        }
        let mut own_links_fit: Result<bool, ()> = Ok(true);
        let mut ext_links: Vec<(String, u32, u32)> = Vec::new();
        let mut start = 0u32;
        for p in last {
            for (to, from) in &p.links {
                let from_off = p
                    .labels
                    .iter()
                    .rev()
                    .find(|(l, _)| l == from)
                    .map(|(_, o)| start + *o)
                    .or_else(|| (from == &entry_label).then_some(entry_off).flatten())
                    .or_else(|| (from == &exit_label).then_some(exit_off).flatten())
                    .or_else(|| find_label_offset(last, from));
                let Some(b) = from_off else {
                    own_links_fit = Err(());
                    continue;
                };
                if to == &exit_label && from == &entry_label {
                    match exit_off {
                        Some(a) => {
                            if let Ok(ok) = &mut own_links_fit {
                                *ok &= i16::try_from(i64::from(a) - i64::from(b)).is_ok();
                            }
                        }
                        None => own_links_fit = Err(()),
                    }
                } else if let Some((_, lo, hi)) = ext_links.iter_mut().find(|(t, _, _)| t == to) {
                    *lo = (*lo).min(b);
                    *hi = (*hi).max(b);
                } else {
                    ext_links.push((to.clone(), b, b));
                }
            }
            start += p.len;
        }
        Part {
            target,
            blocks,
            src_blocks,
            graph,
            passes,
            slots,
            calls,
            len,
            entry_label,
            exit_label,
            entry_off,
            exit_off,
            own_links_fit,
            ext_links,
        }
    }

    /// Whether `code` keeps this target's block count, CFG shape, and calls.
    pub(super) fn same_shape_and_calls(&self, code: &Proc, stops: bool) -> bool {
        callees(code).eq(self.calls.iter().copied())
            && changed(&self.blocks, &code.blocks, &self.graph, stops).is_ok()
    }

    /// Incremental re-emission for [`super::Sizes::local`].
    pub(super) fn again(
        &self,
        code: &Proc,
        src_blocks: Vec<Arc<Block>>,
        layout: Layout,
        fit: Option<Fit>,
    ) -> Result<(Part, Option<usize>), Whole> {
        let (part, probe) = self.again_inner(code, src_blocks, layout, fit, false)?;
        let first = match probe {
            FitProbe::Found(k) => Some(k),
            FitProbe::Unchanged(f) => f,
            FitProbe::OldFits(_) => return Err(Whole::Spill),
        };
        Ok((part, first))
    }

    /// Incremental re-emission for [`super::Sizes::recount`], preserving
    /// `FitProbe::OldFits` instead of failing immediately with `Whole::Spill`.
    pub(super) fn again_recount(
        &self,
        code: &Proc,
        src_blocks: Vec<Arc<Block>>,
        layout: Layout,
        fit: Option<Fit>,
    ) -> Result<(Part, FitProbe), Whole> {
        self.again_inner(code, src_blocks, layout, fit, true)
    }

    fn again_inner(
        &self,
        code: &Proc,
        src_blocks: Vec<Arc<Block>>,
        layout: Layout,
        fit: Option<Fit>,
        allow_old_fits: bool,
    ) -> Result<(Part, FitProbe), Whole> {
        if callees(code).ne(self.calls.iter().copied()) {
            return Err(Whole::Calls);
        }
        let again = changed(&self.blocks, &code.blocks, &self.graph, layout.stops())?;
        let probe = match fit {
            Some(f) => f.probe(code, (self.target, &self.graph), &again, allow_old_fits)?,
            None => FitProbe::Unchanged(None),
        };
        let mut slots = self.slots.clone();
        let mut last: HashMap<usize, Arc<Emitted>> = HashMap::new();
        let mut passes: Vec<Pass> = Vec::new();
        let mut far = Arc::clone(&self.passes[0].far);
        for i in 0.. {
            let mut pc =
                ProcCode::counting(code, &self.graph, self.target, layout, (&far, long::NONE));
            let old = self.passes.get(i).filter(|o| o.far == far);
            let mut redo = again.clone();
            if let (None, Some(p)) = (old, passes.last()) {
                let stale = |k: &usize| !p.pieces[*k].reads.hold(&far, long::NONE);
                redo.extend((0..p.pieces.len()).filter(stale));
            }
            let mut new = Vec::new();
            for &k in &redo {
                let e = match last.get(&k) {
                    Some(e) if e.reads.hold(&far, long::NONE) => Arc::clone(e),
                    _ => {
                        let e = pc.block(k).map_err(|_| Whole::Emit)?;
                        if i == 0 && layout.is_spilled() {
                            slots[k] = e.slots;
                        }
                        charge(&e);
                        let e = Arc::new(e);
                        last.insert(k, Arc::clone(&e));
                        e
                    }
                };
                if let Some(o) = old
                    && (e.shorts != o.pieces[k].shorts
                        || e.links != o.pieces[k].links
                        || e.calls != o.pieces[k].calls)
                {
                    return Err(Whole::Far);
                }
                new.push((k, Arc::new(Piece::of(&e))));
            }
            let pass = match (old, passes.last()) {
                (Some(o), _) => o.with(new).ok_or(Whole::Far)?,
                (None, Some(p)) => p.redone(Arc::clone(&far), new),
                (None, None) => return Err(Whole::Far),
            };
            let add = pass.grows().map_err(|_| Whole::Far)?;
            passes.push(pass);
            if add.is_empty() {
                break;
            }
            far = Arc::new(far.union(&add).cloned().collect());
        }
        let part = Part::new(
            self.target,
            (code.blocks.clone(), src_blocks, Arc::clone(&self.graph)),
            self.calls.clone(),
            passes,
            slots,
        );
        Ok((part, probe))
    }
}
