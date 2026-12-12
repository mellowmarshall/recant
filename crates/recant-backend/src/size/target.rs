//! One target's size by block ([`super`]): every pass of its far
//! fixpoint ([`super::pass`]), and the recount that emits again only the
//! blocks whose code may change.

use super::Whole;
use super::pass::{Pass, Piece, charge};
use crate::emitted::Emitted;
use crate::far::Far;
use crate::flow::{Graph, ProcCode};
use crate::long;
use crate::regs::Layout;
use crate::{Error, Target, callees};
use recant_mir::ir::{Block, Dir, Link, Module, Proc, Region};
use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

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
    /// The first block of `code` (target `t`) that does not fit the
    /// registers, by emission position (`None`: none in this target),
    /// where the blocks at positions `again` may have changed: each of
    /// them at or before the old one is emitted under the registers, in
    /// order. The other blocks' code is the same, so they fit as before;
    /// an emission's errors do not depend on the far labels (module docs).
    fn first(
        &self,
        code: &Proc,
        (t, graph): (Target, &Graph),
        again: &BTreeSet<usize>,
    ) -> Result<Option<usize>, Whole> {
        let none = Far::new();
        let mut pc = ProcCode::counting(code, graph, t, self.regs, (&none, long::NONE));
        for &k in again
            .iter()
            .take_while(|k| self.first.is_none_or(|f| **k <= f))
        {
            match pc.block(k) {
                Err(Error::TooManyTemporaries { .. }) => return Ok(Some(k)),
                Err(_) => return Err(Whole::Emit),
                // the old first block now fits: the next is not known
                Ok(_) if Some(k) == self.first => return Err(Whole::Spill),
                Ok(e) => charge(&e),
            }
        }
        Ok(self.first)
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
    /// Where each label that an offset names is, from the target's start.
    pub(super) at: HashMap<String, u32>,
    /// The label pairs of its `ADDI r31` offsets.
    pub(super) links: Vec<(String, String)>,
}

impl Part {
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
                    new_src
                        .iter()
                        .map(|b| Arc::new(recant_mir::invert::block(b)))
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
        let links: Vec<(String, String)> = last.iter().flat_map(|p| p.links.clone()).collect();
        // the labels the offsets name: its own, and the entry and exit
        // that its callers' offsets name
        let (entry, exit) = (target.entry(), target.exit());
        let mut named: HashSet<&str> = HashSet::from([entry.as_str(), exit.as_str()]);
        named.extend(links.iter().flat_map(|(a, b)| [a.as_str(), b.as_str()]));
        let (mut at, mut len) = (HashMap::new(), 0);
        for p in last {
            for (l, o) in &p.labels {
                if named.contains(l.as_str()) {
                    at.insert(l.clone(), len + o);
                }
            }
            len += p.len;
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
            at,
            links,
        }
    }

    /// Whether `code` keeps this target's block count, CFG shape, and calls.
    pub(super) fn same_shape_and_calls(&self, code: &Proc, stops: bool) -> bool {
        callees(code).eq(self.calls.iter().copied())
            && changed(&self.blocks, &code.blocks, &self.graph, stops).is_ok()
    }

    /// This target with R-MIR code `code`, its blocks emitted again only
    /// where their code may change (module docs), and, where `fit` is
    /// given, the emission position of its first block that does not fit
    /// the registers ([`Fit::first`]). The far fixpoint runs again (module
    /// docs): each block is emitted again once, and that emission is
    /// reused in each later pass whose far labels answer its reads the
    /// same ([`crate::emitted::Reads::hold`]; the passes have no long
    /// calls).
    pub(super) fn again(
        &self,
        code: &Proc,
        src_blocks: Vec<Arc<Block>>,
        layout: Layout,
        fit: Option<Fit>,
    ) -> Result<(Part, Option<usize>), Whole> {
        if callees(code).ne(self.calls.iter().copied()) {
            return Err(Whole::Calls);
        }
        let again = changed(&self.blocks, &code.blocks, &self.graph, layout.stops())?;
        let first = match fit {
            Some(f) => f.first(code, (self.target, &self.graph), &again)?,
            None => None,
        };
        let mut slots = self.slots.clone();
        let mut last: HashMap<usize, Arc<Emitted>> = HashMap::new();
        let mut passes: Vec<Pass> = Vec::new();
        let mut far = Arc::clone(&self.passes[0].far);
        for i in 0.. {
            let mut pc =
                ProcCode::counting(code, &self.graph, self.target, layout, (&far, long::NONE));
            // the old pass under these far labels, where each block that
            // does not change keeps its piece; where there is none, a block
            // keeps its piece of the pass before where that piece's reads
            // hold (`crate::emitted::Reads`), and is emitted again where
            // they do not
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
                        // a block's temporary slots are those of its first
                        // spilled emission: the frame's size and the far
                        // labels do not change them (`crate::compile`)
                        if i == 0 && layout.is_spilled() {
                            slots[k] = e.slots;
                        }
                        charge(&e);
                        let e = Arc::new(e);
                        last.insert(k, Arc::clone(&e));
                        e
                    }
                };
                // a guard: under the old pass's far labels, the shape and
                // calls checks give the same pairs and offsets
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
                // the first pass has no far labels, as the old first pass
                (None, None) => return Err(Whole::Far),
            };
            let add = pass.grows().map_err(|_| Whole::Far)?;
            passes.push(pass);
            if add.is_empty() {
                break;
            }
            far = Arc::new(far.union(&add).cloned().collect());
        }
        // the code's blocks, shared with it (`recant_mir::ir::Proc`)
        let part = Part::new(
            self.target,
            (code.blocks.clone(), src_blocks, Arc::clone(&self.graph)),
            self.calls.clone(),
            passes,
            slots,
        );
        Ok((part, first))
    }
}

/// The emission positions of the blocks of `new` whose code may differ
/// from `old`'s (module docs): each changed block, and the other ends of
/// the labels of its changed head or tail. A block shared with `old` is
/// the same block at once (the same pointer). Where every block keeps its
/// head's and tail's kind and labels, its fork conditions' layout
/// predicates (`prefers_negate`; for a loop, `single_trip`,
/// `is_nonzero_eq` and, with `stops`, `is_zero_eq`) and its calls, the
/// blocks' graph is `old`'s ([`Graph`]), so `graph` gives the positions
/// and the other ends.
fn changed(
    old: &[Arc<Block>],
    new: &[Arc<Block>],
    graph: &Graph,
    stops: bool,
) -> Result<BTreeSet<usize>, Whole> {
    let shape = |l: &Link| {
        let fork = match l {
            Link::Fork(f) => {
                // A loop fork's condition also decides whether its return
                // part is deferred (`flow::order::defer_return`).
                let looped = f.region == Region::Loop;
                Some((
                    f.region,
                    crate::flow::order::prefers_negate(&f.cond),
                    looped && crate::regs::single_trip(&f.cond),
                    looped && crate::select::is_nonzero_eq(&f.cond),
                    looped && stops && crate::select::is_zero_eq(&f.cond),
                ))
            }
            _ => None,
        };
        (std::mem::discriminant(l), l.labels().to_vec(), fork)
    };
    let calls = |b: &Arc<Block>| -> Vec<Target> {
        callees(&Proc {
            borrowed: Vec::new(),
            name: String::new(),
            blocks: vec![Arc::clone(b)],
        })
        .collect()
    };
    if old.len() != new.len() {
        return Err(Whole::Shape);
    }
    let diff: Vec<usize> = (0..new.len())
        .filter(|k| !Arc::ptr_eq(&old[*k], &new[*k]) && old[*k] != new[*k])
        .collect();
    let (a, b) = (|k: &usize| &old[*k], |k: &usize| &new[*k]);
    if diff
        .iter()
        .any(|k| shape(&a(k).head) != shape(&b(k).head) || shape(&a(k).tail) != shape(&b(k).tail))
    {
        return Err(Whole::Shape);
    }
    let mut out = BTreeSet::new();
    for k in &diff {
        let (a, b) = (a(k), b(k));
        if calls(a) != calls(b) {
            return Err(Whole::Calls);
        }
        out.insert(graph.pos(*k));
        if a.head != b.head {
            out.extend(graph.ends(b.head.labels(), false));
        }
        if a.tail != b.tail {
            out.extend(graph.ends(b.tail.labels(), true));
        }
        if stops {
            out.extend(threads(new, graph, b));
        }
    }
    Ok(out)
}

/// In a module with stops, the emission positions whose code may change
/// with whether a block next to the changed block `b` is threaded
/// (`flow::thread`): the blocks at the other ends of `b`'s labels and,
/// for each of them with a jump head and tail (a block that may be
/// threaded, or `b` itself), the blocks at the other ends of its labels.
/// The test reads the blocks, their forks' layout predicates and the far
/// labels, as the emitter does; this set covers every block it names.
fn threads(blocks: &[Arc<Block>], graph: &Graph, b: &Block) -> Vec<usize> {
    let jumps = |x: &Block| matches!((&x.head, &x.tail), (Link::Jump(..), Link::Jump(..)));
    let near = |x: &Block| {
        let ends = graph.ends(x.head.labels(), false);
        ends.chain(graph.ends(x.tail.labels(), true))
            .collect::<Vec<_>>()
    };
    let mut out = near(b);
    for k in out.clone() {
        let x = &blocks[graph.order()[k]];
        if jumps(x) {
            out.extend(near(x));
        }
    }
    out
}
