//! One target's size by block ([`super`]): every pass of its far
//! fixpoint, each block's count in it, and the recount that emits again
//! only the blocks whose code may change.

use super::Whole;
use super::pass::{Pass, Piece, charge};
use crate::emitted::Emitted;
use crate::far::{self, Far};
use crate::flow::{Graph, ProcCode};
use crate::long;
use crate::regs::Layout;
use crate::{Error, Target, callees};
use recant_mir::ir::{Block, Link, Proc};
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
    /// How they are joined, shared by a recount that keeps it.
    graph: Arc<Graph>,
    /// Its far fixpoint's passes; the last is its code.
    passes: Vec<Pass>,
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
        t: Target,
        layout: Layout,
        slots: Vec<u32>,
    ) -> Result<Part, (Error, usize)> {
        let mut passes = Vec::new();
        let mut failed = 0;
        let graph = Arc::new(Graph::of(&code));
        far::fixpoint_by(
            |far| {
                Pass::emit(&code, &graph, t, layout, far).map_err(|(e, k)| {
                    failed = k;
                    e
                })
            },
            |_, p| {
                passes.push(p.clone());
                p.grows()
            },
        )
        .map_err(|e| (e, failed))?;
        let calls = callees(&code).collect();
        Ok(Part::new(t, (code.blocks, graph), calls, passes, slots))
    }

    fn new(
        target: Target,
        (blocks, graph): (Vec<Arc<Block>>, Arc<Graph>),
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
            graph,
            passes,
            slots,
            calls,
            len,
            at,
            links,
        }
    }

    /// This target with R-MIR code `code`, its blocks emitted again only
    /// where their code may change (module docs), and, where `fit` is
    /// given, the emission position of its first block that does not fit
    /// the registers ([`Fit::first`]). Each block is emitted once, and that
    /// emission is reused in each later pass whose far labels answer its
    /// reads the same ([`crate::emitted::Reads::hold`]; the passes have no
    /// long calls).
    pub(super) fn again(
        &self,
        code: &Proc,
        layout: Layout,
        fit: Option<Fit>,
    ) -> Result<(Part, Option<usize>), Whole> {
        if callees(code).ne(self.calls.iter().copied()) {
            return Err(Whole::Calls);
        }
        let again = changed(&self.blocks, &code.blocks, &self.graph)?;
        let first = match fit {
            Some(f) => f.first(code, (self.target, &self.graph), &again)?,
            None => None,
        };
        let mut slots = self.slots.clone();
        let mut last: HashMap<usize, Arc<Emitted>> = HashMap::new();
        let mut passes = Vec::new();
        for (i, old) in self.passes.iter().enumerate() {
            let mut pc = ProcCode::counting(
                code,
                &self.graph,
                self.target,
                layout,
                (&old.far, long::NONE),
            );
            let mut new = Vec::new();
            for &k in &again {
                let e = match last.get(&k) {
                    Some(e) if e.reads.hold(&old.far, long::NONE) => Arc::clone(e),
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
                // a guard: the shape and calls checks give the same pairs
                // and offsets, so the labels they name (`named`) are the same
                if e.shorts != old.pieces[k].shorts || e.links != old.pieces[k].links {
                    return Err(Whole::Far);
                }
                new.push((k, Arc::new(Piece::of(&e, &old.named))));
            }
            let pass = old.with(new).ok_or(Whole::Far)?;
            let want: Far = match self.passes.get(i + 1) {
                Some(next) => next.far.difference(&old.far).cloned().collect(),
                None => Far::new(),
            };
            if pass.grows().ok() != Some(want) {
                return Err(Whole::Far);
            }
            passes.push(pass);
        }
        // the code's blocks, shared with it (`recant_mir::ir::Proc`)
        let part = Part::new(
            self.target,
            (code.blocks.clone(), Arc::clone(&self.graph)),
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
/// head's and tail's kind and labels and its calls, the blocks' graph is
/// `old`'s ([`Graph`]), so `graph` gives the positions and the other ends.
fn changed(
    old: &[Arc<Block>],
    new: &[Arc<Block>],
    graph: &Graph,
) -> Result<BTreeSet<usize>, Whole> {
    let shape = |l: &Link| (std::mem::discriminant(l), l.labels().to_vec());
    let calls = |b: &Arc<Block>| -> Vec<Target> {
        callees(&Proc {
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
    }
    Ok(out)
}
