//! Threaded blocks (#791): a conditional jump straight into a conditional
//! entry through an empty block, as one `cond-pair` flow instance.
//!
//! R-MIR forbids a conditional jump straight to a conditional entry, so a
//! loop's back edge (or an empty `if` arm) is an empty block `B` between
//! them: `A`'s `BNZ c` and `B`'s `CBRA`, then `B`'s `BRA` and `C`'s
//! `CBNZ d`. In a memory module ([`Layout::stops`]), where both registers
//! are direct ([`super::ProcCode::direct_cond`]), `B` emits no word and
//! the pair is `s: BNZ c, t` at `A`'s tail and `t: CBNZ d, s` at `C`'s
//! head: `s` is the asm label `P_sL` of `B`'s head label, `t` the asm
//! label `P_tL` of its tail label. `B` is threaded when:
//!
//! - its head and tail are jumps with equal values, and its body is empty;
//! - its head label comes from a fork tail (`A`) and its tail label goes
//!   to a fork head (`C`), each the fork's jumping label (the one that
//!   does not fall through, [`super::ProcCode::plan`]);
//! - both forks branch on a resident register directly (no condition
//!   code), and neither label is in the far form ([`crate::far`]).
//!
//! The code is the same where `B` was not threaded: no register changes
//! on the way, and BR is 0 again at `C`'s head. `crate::size` re-emits a
//! block's neighbours across a threaded block (`size::target`).

use super::ProcCode;
use crate::regs::Layout;
use crate::rules::flows::FlowInst;
use recant_mir::ir::{Block, Label, Link};

/// The labels of a threaded block: its head's (`A`'s jump) and its
/// tail's (`C`'s entry).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Thread {
    /// The head's label, the conditional jump's.
    pub jump: Label,
    /// The tail's label, the conditional entry's.
    pub entry: Label,
}

/// The shape of a threaded block `b` alone (module doc): jump head and
/// tail with equal values, an empty body, in a module with stops.
pub fn shape(b: &Block, layout: Layout) -> Option<Thread> {
    match (&b.head, &b.tail) {
        (Link::Jump(jump, a), Link::Jump(entry, z))
            if layout.stops() && b.body.is_empty() && a == z =>
        {
            Some(Thread {
                jump: *jump,
                entry: *entry,
            })
        }
        _ => None,
    }
}

impl<'a> ProcCode<'a> {
    /// The `cond-pair` instance of the block at emission position `k`
    /// when it is threaded (module doc).
    pub(super) fn thread(&mut self, k: usize) -> Option<FlowInst> {
        let th = shape(self.at(k), self.layout)?;
        let (a, c) = (
            self.at(*self.graph.src.get(&th.jump)?),
            self.at(*self.graph.dst.get(&th.entry)?),
        );
        let (Link::Fork(f), Link::Fork(g)) = (&a.tail, &c.head) else {
            return None;
        };
        let (pf, pg) = (self.plan(f.labels), self.plan(g.labels));
        if pf.jump != th.jump || pg.jump != th.entry {
            return None;
        }
        let creg = self.direct_cond(f, pf.negate)?;
        let dreg = self.direct_cond(g, pg.negate)?;
        let (s, t) = (self.asm('s', th.jump), self.asm('t', th.entry));
        let far = self.ask.far(&s) | self.ask.far(&self.asm('s', th.entry));
        (!far).then(|| FlowInst::of("cond-pair", vec![creg, dreg], vec![s, t], 0))
    }

    /// The `cond-pair` instance of label `l` when it is a threaded block's
    /// head (`into`) or tail label.
    pub(super) fn threaded(&mut self, l: Label, into: bool) -> Option<FlowInst> {
        let k = match into {
            true => self.graph.dst.get(&l)?,
            false => self.graph.src.get(&l)?,
        };
        self.thread(*k)
    }
}
