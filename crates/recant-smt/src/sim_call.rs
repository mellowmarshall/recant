//! The PISA-T side of one segment of a backend simulation certificate
//! ([`crate::sim_backend`]): a [`Hook`] that stops every path at the
//! target's cut points and replaces every call by the callee's relation.
//!
//! A call site runs as R-CALL has it (`ADDI r31, c - p; p: SWAPBR r31`,
//! then the callee's entry `c: SWAPBR r31`). When a path reaches `c + 1`,
//! where the callee's own certificate starts, the hook checks the callee's
//! entry relation on the machine (an obligation of the segment) and puts
//! the path at the callee's exit `e` with the callee's exit relation: the
//! variables' homes hold the R-MIR call's end words, every other register
//! and data word is 0 but the caller's stack, r30 is back, and the link
//! register holds `(c - e) - L` for the link `L` it had at `c + 1`, so the
//! return `SWAPBR` jumps back to the site. Or the callee stops: on a false
//! assertion when the R-MIR call stops with `SAssert`, on a full stack, or
//! (when the R-MIR call runs out of fuel) anyhow.

use crate::pisa::{Mach, PisaError, Stack};
use crate::pisa_hook::{At, Hook, Replaced};
use crate::pisa_word::{Bin, Cond, Val, Words};
use crate::rmir_block::Called;
use crate::smtlib::{and, app, eq, lit, not};
use recant_backend::Target;
use recant_backend::regs::{Home, LINK_WORDS, link, stack};
use recant_emu::isa::Reg;
use std::collections::{BTreeMap, BTreeSet};

/// A target's code, as a call site's summary reads it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Callee {
    /// Which code.
    pub(crate) target: Target,
    /// Its entry minus its exit ([`crate::sim_relation::Code::back`]).
    pub(crate) back: u32,
    /// The index of its return `SWAPBR`.
    pub(crate) exit: u32,
}

/// An R-MIR call of the block, in order: the code it calls, its words,
/// its outcome, and the `Bool` that the callee finds the stack full.
pub(crate) struct Call {
    pub(crate) target: Target,
    pub(crate) args: Vec<String>,
    pub(crate) called: Called,
    pub(crate) full: String,
}

/// How a replaced call stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Note {
    /// The callee stopped on a false assertion (call `j` of the block).
    Assert(usize),
    /// The callee found the stack full.
    Full,
    /// The R-MIR call ran out of fuel: no claim.
    Fuel,
}

/// The hook of one segment.
pub(crate) struct Segment<'a> {
    /// The indices where a path stops (outside calls).
    pub(crate) cuts: &'a BTreeSet<u32>,
    /// Each code by the index after its entry `SWAPBR`.
    pub(crate) callees: &'a BTreeMap<u32, Callee>,
    /// The block's call sites (their `SWAPBR`), in order.
    pub(crate) sites: Vec<u32>,
    /// The block's R-MIR calls, in order.
    pub(crate) calls: &'a [Call],
    /// The variables' homes.
    pub(crate) homes: &'a [Home],
    /// The frame's last data word: the stack lies above it.
    pub(crate) frame: u32,
    /// `main`'s stack pointer at its calls: the first call's base.
    pub(crate) start: u32,
    /// The data memory's size.
    pub(crate) mem: usize,
    /// The notes of the replaced calls' stops, by [`Replaced::Note`].
    pub(crate) notes: Vec<Note>,
    /// What each call site must meet (each `guard ⇒ entry relation`).
    pub(crate) obligations: Vec<String>,
}

impl Hook for Segment<'_> {
    fn at(&mut self, w: &mut Words, guard: &str, m: &Mach, fresh: bool) -> Result<At, PisaError> {
        if fresh {
            return Ok(At::Step);
        }
        if m.calls.is_empty() {
            return Ok(match self.cuts.contains(&m.pc) {
                true => At::Cut,
                false => At::Step,
            });
        }
        match self.callees.get(&m.pc) {
            Some(c) => self.summary(w, guard, m, *c),
            None => Ok(At::Step),
        }
    }
}

impl Segment<'_> {
    fn note(&mut self, n: Note) -> Replaced {
        self.notes.push(n);
        Replaced::Note(self.notes.len() - 1)
    }

    /// The call of `callee` that the path at `m` (after the entry
    /// `SWAPBR`) makes, by the callee's relation.
    fn summary(
        &mut self,
        w: &mut Words,
        guard: &str,
        m: &Mach,
        callee: Callee,
    ) -> Result<At, PisaError> {
        let refuse = |what: String| PisaError::Unsupported { at: m.pc, what };
        let site = m.calls.last().copied().unwrap_or(0);
        let j =
            self.sites.iter().position(|s| *s == site).ok_or_else(|| {
                refuse(format!("a call from index {site}, not a site of the block"))
            })?;
        let call = self
            .calls
            .get(j)
            .ok_or_else(|| refuse(format!("call site {j} has no R-MIR call")))?;
        let (sp, lk) = (stack().bits(), link().bits());
        let zero = lit(32, 0);
        let mut pre = vec![
            bool_term(call.target == callee.target),
            bool_term(m.br == 0),
        ];
        let at_home = |h: &Home| match h {
            Home::Reg(r) => m.reg(r.bits()),
            Home::Word(a) => m.word(*a),
        };
        pre.extend(
            self.homes
                .iter()
                .zip(&call.args)
                .map(|(h, a)| eq(&at_home(h).term(), a)),
        );
        let home_reg = |r: u32| self.homes.contains(&Home::Reg(Reg::from_bits(r)));
        for r in (1..32).filter(|r| !home_reg(*r) && *r != sp && *r != lk) {
            pre.push(eq(&m.reg(r).term(), &zero));
        }
        let home_word = |a: u32| self.homes.contains(&Home::Word(a));
        for (_, v) in m.mem.iter().filter(|(a, _)| !home_word(**a)) {
            pre.push(eq(&v.term(), &zero));
        }
        // the callee's base: `main`'s stack start, or the caller's base
        // plus its own link words; at least the frame, in memory
        let Val::C(k) = m.reg(sp) else {
            return Err(refuse(
                "a call with a stack pointer that is a term".to_string(),
            ));
        };
        let mut post_stack = None;
        match &m.stack {
            None => pre.push(bool_term(
                k == self.start && self.frame <= k && (k as usize) < self.mem,
            )),
            Some(st) => {
                pre.push(bool_term(k == LINK_WORDS));
                let base = app("bvadd", &[&st.base, &lit(32, u64::from(k))]);
                pre.push(app("bvule", &[&lit(32, u64::from(self.frame)), &base]));
                pre.push(app("bvult", &[&base, &lit(32, self.mem as u64)]));
                for (_, v) in st.words.iter().filter(|(o, _)| **o > k) {
                    pre.push(eq(&v.term(), &zero));
                }
                post_stack = Some(Stack {
                    words: st.words.range(..=k).map(|(o, v)| (*o, v.clone())).collect(),
                    ..st.clone()
                });
            }
        }
        self.obligations.push(app("=>", &[guard, &and(&pre)]));
        // the callee's exit relation
        let mut out = Mach::new(callee.exit, vec![Val::C(0); 32]);
        out.calls.clone_from(&m.calls);
        out.stack = post_stack;
        out.regs[sp as usize] = Val::C(k);
        out.regs[lk as usize] = w.bin(Bin::Sub, &Val::C(callee.back), &m.reg(lk));
        for (h, r) in self.homes.iter().zip(&call.called.results) {
            let v = Val::T(r.clone());
            match h {
                Home::Reg(x) => out.regs[x.index()] = v,
                Home::Word(a) => _ = out.mem.insert(*a, v),
            }
        }
        let (ok, assert, full) = (&call.called.ok, &call.called.assert, &call.full);
        let fuel = and(&[not(ok), not(assert), not(full)]);
        let outcomes = vec![
            (Cond::S(and(&[ok.clone(), not(full)])), Replaced::Run(out)),
            (
                Cond::S(and(&[assert.clone(), not(full)])),
                self.note(Note::Assert(j)),
            ),
            (Cond::S(full.clone()), self.note(Note::Full)),
            (Cond::S(fuel), self.note(Note::Fuel)),
        ];
        Ok(At::Replace(outcomes))
    }
}

/// `true` or `false`.
fn bool_term(b: bool) -> String {
    b.to_string()
}
