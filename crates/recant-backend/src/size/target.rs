//! One target's size by block ([`super`]): every pass of its far
//! fixpoint, each block's count in it, and the recount that emits again
//! only the blocks whose code may change.

use super::Whole;
use crate::emitted::Emitted;
use crate::far::{self, Far};
use crate::flow::ProcCode;
use crate::long;
use crate::regs::Layout;
use crate::{Error, Target, callees};
use recant_emu::asm::extent;
use recant_emu::asm_operand::Labels;
use recant_mir::ir::{Block, Link, Proc};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// One block's emitted code, counted.
#[derive(Debug)]
struct Piece {
    /// Its instructions.
    len: u32,
    /// Where each label a pair or offset of its target names is, from the
    /// block's start.
    labels: Vec<(String, u32)>,
    /// Its near conditional pairs ([`Emitted::shorts`]).
    shorts: Vec<(String, String)>,
    /// Its call and return offsets ([`Emitted::links`]).
    links: Vec<(String, String)>,
}

/// One emission of a target, a pass of its far fixpoint.
#[derive(Clone, Debug)]
struct Pass {
    /// The far labels it is emitted with.
    far: Far,
    /// The labels its pairs and offsets name, and the target's entry and
    /// exit.
    named: Arc<HashSet<String>>,
    /// Its blocks, in emission order.
    pieces: Vec<Arc<Piece>>,
}

impl Pass {
    /// Target `t`'s code `code` under `layout` and `far`, by block (the
    /// error, with the emission position of the block that fails).
    fn emit(code: &Proc, t: Target, layout: Layout, far: &Far) -> Result<Pass, (Error, usize)> {
        let mut pc = ProcCode::new(code, t, layout, (far, long::NONE));
        let mut raw = Vec::new();
        for k in 0..pc.order().len() {
            let e = pc.block(k).map_err(|e| (e, k))?;
            let (labels, len) = count(&e).map_err(|e| (e, k))?;
            raw.push((e, labels, len));
        }
        let mut named: HashSet<String> = HashSet::from([t.entry(), t.exit()]);
        for (e, _, _) in &raw {
            let pairs = e.shorts.iter().chain(&e.links);
            named.extend(pairs.flat_map(|(a, b)| [a, b]).cloned());
        }
        let pieces = raw
            .into_iter()
            .map(|(e, labels, len)| Arc::new(piece(e, labels, len, &named)))
            .collect();
        Ok(Pass {
            far: far.clone(),
            named: Arc::new(named),
            pieces,
        })
    }

    /// The labels this pass adds to its far labels ([`far::grows`]).
    fn grows(&self) -> Result<Far, Error> {
        let mut at = HashMap::new();
        let mut start = 0;
        for p in &self.pieces {
            for (l, o) in &p.labels {
                at.insert(l.as_str(), start + o);
            }
            start += p.len;
        }
        let shorts: Vec<(String, String)> =
            self.pieces.iter().flat_map(|p| p.shorts.clone()).collect();
        far::grows(&self.far, &shorts, |l| at.get(l).copied())
    }
}

/// A block's emitted code: its labels and instructions (the first pass of
/// the assembler), charged as compiled instructions in each pass that
/// emits it (so a target with far labels is charged once a pass).
fn count(e: &Emitted) -> Result<(Labels, u32), Error> {
    let (labels, len) = extent(&e.text).map_err(|e| Error::TooFar { msg: e.to_string() })?;
    recant_meter::charge(recant_meter::Unit::Compile, u64::from(len));
    Ok((labels, len))
}

fn piece(e: Emitted, labels: Labels, len: u32, named: &HashSet<String>) -> Piece {
    Piece {
        len,
        labels: labels
            .into_iter()
            .filter(|(l, _)| named.contains(l))
            .collect(),
        shorts: e.shorts,
        links: e.links,
    }
}

/// A block emitted again, counted, for the passes that reuse it
/// ([`Part::again`]).
struct Counted {
    e: Emitted,
    labels: Labels,
    len: u32,
}

impl Counted {
    /// Its piece in a pass whose pairs and offsets name `named`.
    fn piece(&self, named: &HashSet<String>) -> Piece {
        Piece {
            len: self.len,
            labels: self
                .labels
                .iter()
                .filter(|(l, _)| named.contains(*l))
                .map(|(l, o)| (l.clone(), *o))
                .collect(),
            shorts: self.e.shorts.clone(),
            links: self.e.links.clone(),
        }
    }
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
    /// The first block of `code` (target `t`) that does not fit the
    /// registers, by emission position (`None`: none in this target),
    /// where the blocks at positions `again` may have changed: each of
    /// them at or before the old one is emitted under the registers, in
    /// order. The other blocks' code is the same, so they fit as before;
    /// an emission's errors do not depend on the far labels (module docs).
    fn first(
        &self,
        code: &Proc,
        t: Target,
        again: &BTreeSet<usize>,
    ) -> Result<Option<usize>, Whole> {
        let none = Far::new();
        let mut pc = ProcCode::new(code, t, self.regs, (&none, long::NONE));
        for &k in again
            .iter()
            .take_while(|k| self.first.is_none_or(|f| **k <= f))
        {
            match pc.block(k).and_then(|e| count(&e)) {
                Err(Error::TooManyTemporaries { .. }) => return Ok(Some(k)),
                Err(_) => return Err(Whole::Emit),
                // the old first block now fits: the next is not known
                Ok(_) if Some(k) == self.first => return Err(Whole::Spill),
                Ok(_) => {}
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
        far::fixpoint_by(
            |far| {
                Pass::emit(&code, t, layout, far).map_err(|(e, k)| {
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
        let blocks = code.blocks.into_iter().map(Arc::new).collect();
        Ok(Part::new(t, blocks, calls, passes, slots))
    }

    fn new(
        target: Target,
        blocks: Vec<Arc<Block>>,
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
        let (blocks, edited) = changed(&self.blocks, &code.blocks)?;
        let no_far = (&self.passes[0].far, long::NONE);
        let pos = {
            let pc = ProcCode::new(code, self.target, layout, no_far);
            let mut pos = vec![0; code.blocks.len()];
            for (k, b) in pc.order().iter().enumerate() {
                pos[*b] = k;
            }
            pos
        };
        let again: BTreeSet<usize> = blocks.iter().map(|b| pos[*b]).collect();
        let first = match fit {
            Some(f) => f.first(code, self.target, &again)?,
            None => None,
        };
        let mut slots = self.slots.clone();
        let mut last: HashMap<usize, Arc<Counted>> = HashMap::new();
        let mut passes = Vec::new();
        for (i, old) in self.passes.iter().enumerate() {
            let mut pc = ProcCode::new(code, self.target, layout, (&old.far, long::NONE));
            let mut pass = old.clone();
            for &k in &again {
                let e = match last.get(&k) {
                    Some(e) if e.e.reads.hold(&old.far, long::NONE) => Arc::clone(e),
                    _ => {
                        let e = pc.block(k).map_err(|_| Whole::Emit)?;
                        // a block's temporary slots are those of its first
                        // spilled emission: the frame's size and the far
                        // labels do not change them (`crate::compile`)
                        if i == 0 && layout.is_spilled() {
                            slots[k] = e.slots;
                        }
                        let (labels, len) = count(&e).map_err(|_| Whole::Emit)?;
                        let c = Arc::new(Counted { e, labels, len });
                        last.insert(k, Arc::clone(&c));
                        c
                    }
                };
                // a guard: the shape and calls checks give the same pairs
                // and offsets, so the labels they name (`named`) are the same
                if e.e.shorts != old.pieces[k].shorts || e.e.links != old.pieces[k].links {
                    return Err(Whole::Far);
                }
                pass.pieces[k] = Arc::new(e.piece(&old.named));
            }
            let want: Far = match self.passes.get(i + 1) {
                Some(next) => next.far.difference(&old.far).cloned().collect(),
                None => Far::new(),
            };
            if pass.grows().ok() != Some(want) {
                return Err(Whole::Far);
            }
            passes.push(pass);
        }
        // the blocks that did not change are shared, the others copied
        let mut shared = self.blocks.clone();
        for k in edited {
            shared[k] = Arc::new(code.blocks[k].clone());
        }
        let part = Part::new(self.target, shared, self.calls.clone(), passes, slots);
        Ok((part, first))
    }
}

/// The R-MIR indices of the blocks of `new` whose code may differ from
/// `old`'s (module docs): each changed block, and the other ends of the
/// labels of its changed head or tail; and the changed blocks alone.
fn changed(old: &[Arc<Block>], new: &[Block]) -> Result<(Vec<usize>, Vec<usize>), Whole> {
    let shape = |l: &Link| (std::mem::discriminant(l), l.labels().to_vec());
    if old.len() != new.len()
        || old
            .iter()
            .zip(new)
            .any(|(a, b)| shape(&a.head) != shape(&b.head) || shape(&a.tail) != shape(&b.tail))
    {
        return Err(Whole::Shape);
    }
    let (mut from, mut to) = (HashMap::new(), HashMap::new());
    for (k, b) in new.iter().enumerate() {
        from.extend(b.tail.labels().iter().map(|l| (*l, k)));
        to.extend(b.head.labels().iter().map(|l| (*l, k)));
    }
    let calls = |b: &Block| -> Vec<Target> {
        callees(&Proc {
            name: String::new(),
            blocks: vec![b.clone()],
        })
        .collect()
    };
    let (mut out, mut edited) = (Vec::new(), Vec::new());
    for (k, (a, b)) in old.iter().zip(new).enumerate() {
        if **a == *b {
            continue;
        }
        edited.push(k);
        if calls(a) != calls(b) {
            return Err(Whole::Calls);
        }
        out.push(k);
        if a.head != b.head {
            out.extend(b.head.labels().iter().filter_map(|l| from.get(l)));
        }
        if a.tail != b.tail {
            out.extend(b.tail.labels().iter().filter_map(|l| to.get(l)));
        }
    }
    Ok((out, edited))
}
