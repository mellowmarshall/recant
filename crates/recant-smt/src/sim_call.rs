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

use crate::backend_struct::{Effect, Span};
use crate::machine::Code;
use crate::pisa::{Mach, PisaError};
use crate::pisa_hook::{At, Hook, Replaced};
use crate::pisa_stack::Stack;
use crate::pisa_word::{Bin, Cond, Val, Words};
use crate::rmir::EncodeError;
use crate::rmir_block::{Called, Calls};
use crate::rmir_state::Side;
use crate::rmir_word::{Known, Words as RWords, undoing};
use crate::sim_jumps::{Jumps, jumped};
use crate::smtlib::{Script, Sort, and, app, eq, lit, not};
use recant_backend::Target;
use recant_backend::regs::{Home, LINK_WORDS, link, stack};
use recant_emu::isa::Reg;
use recant_mir::ir::{Dir, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};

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
    /// In a run with flags and memory: the flags and the memory's array
    /// it is given.
    pub(crate) state: Option<(Vec<String>, Option<String>)>,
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
    /// The condition register.
    pub(crate) cond: u32,
    /// The program's memory size, in a program with memory or flags
    /// ([`crate::sim_state`]).
    pub(crate) msize: Option<u32>,
    /// What the hook made of the calls it replaced.
    pub(crate) made: Made,
    /// The statements' code the structural check covers, by its first
    /// index ([`crate::backend_struct`]): run as its effect, not word by
    /// word (empty: every word runs).
    pub(crate) spans: &'a BTreeMap<u32, Span>,
    /// The branch pairs' paths, landings and come-froms' stops, run as
    /// their flow lemmas say ([`crate::sim_jumps`]; empty: every word
    /// runs).
    pub(crate) jumps: &'a Jumps,
    /// The updates its spans defined, so that the backward run of the
    /// segment ([`crate::sim_back`]) folds them back.
    pub(crate) known: Known,
}

/// What a [`Segment`] hook made of the calls it replaced.
#[derive(Clone, Debug, Default)]
pub(crate) struct Made {
    /// The notes of the replaced calls' stops, by [`Replaced::Note`].
    pub(crate) notes: Vec<Note>,
    /// For each note, the summary it is an outcome of (in `summaries`).
    pub(crate) noted: Vec<usize>,
    /// Every call the hook replaced, in order.
    pub(crate) summaries: Vec<Summary>,
    /// What each call site must meet (each `guard ⇒ entry relation`).
    pub(crate) obligations: Vec<String>,
}

/// A call the forward hook replaced: the machine at the callee's entry
/// (after its entry `SWAPBR`) and the machine it put at the callee's exit
/// (before its return `SWAPBR`) for a callee that returns. The backward
/// run of a segment ([`crate::sim_back`]) undoes the call with these.
#[derive(Clone, Debug)]
pub(crate) struct Summary {
    /// The call site (its `SWAPBR`).
    pub(crate) site: u32,
    /// The machine after the callee's entry `SWAPBR`.
    pub(crate) entry: Mach,
    /// The machine at the callee's return `SWAPBR`.
    pub(crate) exit: Mach,
}

impl Hook for Segment<'_> {
    fn at(&mut self, w: &mut Words, guard: &str, m: &Mach, fresh: bool) -> Result<At, PisaError> {
        if m.calls.is_empty() {
            if !fresh && self.cuts.contains(&m.pc) {
                return Ok(At::Cut);
            }
            if let Some(r) = self.jumps.get(&m.pc).and_then(|j| jumped(m, j)) {
                return Ok(At::Replace(r));
            }
            let place = Place {
                homes: self.homes,
                frame: self.frame,
                cond: self.cond,
            };
            let run = match self.spans.get(&m.pc) {
                Some(sp) => effect(w, &mut self.known, place, m, (m.pc, sp), Dir::Forward),
                None => None,
            };
            return Ok(match run {
                Some(r) => At::Replace(vec![(Cond::K(true), r)]),
                None => At::Step,
            });
        }
        if fresh {
            return Ok(At::Step);
        }
        match self.callees.get(&m.pc) {
            Some(c) => self.summary(w, guard, m, *c),
            None => Ok(At::Step),
        }
    }
}

/// Where a span runs: the variables' homes, the frame's last data word,
/// and the condition register.
#[derive(Clone, Copy)]
pub(crate) struct Place<'a> {
    pub(crate) homes: &'a [Home],
    pub(crate) frame: u32,
    pub(crate) cond: u32,
}

impl Place<'_> {
    /// Does `m` meet a span's start (or, backward, its end): BR 0, and
    /// every register but the homes, r30 and r31 (and, with `cond` false,
    /// the condition register), and every frame word but the homes, 0?
    fn clean(&self, m: &Mach, cond: bool) -> bool {
        let homes = self.homes;
        let regs = (1..30u32).filter(|r| !homes.contains(&Home::Reg(Reg::from_bits(*r))));
        let words = (1..=self.frame).filter(|a| !homes.contains(&Home::Word(*a)));
        m.br == 0
            && regs
                .into_iter()
                .filter(|r| cond || *r != self.cond)
                .all(|r| m.regs[r as usize] == Val::C(0))
            && words.into_iter().all(|a| m.word(a) == Val::C(0))
    }
}

/// The machine after the span `sp` from `m` run in `dir`: forward, its
/// effect on the homes, at `sp.end`; backward (`m` at `sp.end`), the
/// effect undone, at `start`. `None` when `m` does not meet the span's
/// start (backward, its end; [`Place::clean`]), when its expression reads
/// past the homes, or (backward) when an update reads the home it
/// updates. An update's word comes from `known`, so the update undoing it
/// gives back the word before. Condition code from 0 needs the condition
/// register 0; to 0, it needs the register to hold the condition's word,
/// as the same term.
pub(crate) fn effect(
    w: &mut Words,
    known: &mut Known,
    place: Place,
    m: &Mach,
    (start, sp): (u32, &Span),
    dir: Dir,
) -> Option<Replaced> {
    let homes = place.homes;
    let get = |h: &Home| match h {
        Home::Reg(r) => m.regs[r.index()].clone(),
        Home::Word(a) => m.word(*a),
    };
    let env: HashMap<Value, String> = homes
        .iter()
        .enumerate()
        .map(|(i, h)| (Value(i as u32), get(h).term()))
        .collect();
    let flags = HashMap::new();
    let words = RWords {
        proc: "span",
        env: &env,
        flags: &flags,
    };
    let mut out = m.clone();
    out.pc = match dir {
        Dir::Forward => sp.end,
        Dir::Backward => start,
    };
    let mut set = |h: Home, v: Val| match h {
        Home::Reg(r) => out.regs[r.index()] = v,
        Home::Word(a) => _ = out.mem.insert(a, v),
    };
    match &sp.effect {
        Effect::Cond(e, tail) => {
            if !place.clean(m, false) {
                return None;
            }
            let x = words.expr(e).ok()?;
            let c = &mut out.regs[place.cond as usize];
            match *tail == (dir == Dir::Forward) {
                true if *c == Val::C(0) => *c = Val::T(x),
                false if c.term() == x => *c = Val::C(0),
                _ => return None,
            }
        }
        _ if !place.clean(m, true) => return None,
        Effect::Update(op, k, e) => {
            if dir == Dir::Backward && reads(e, *k) {
                return None;
            }
            let e = words.expr(e).ok()?;
            let op = match dir {
                Dir::Forward => *op,
                Dir::Backward => undoing(*op),
            };
            let t = known.update(w.s, op, &get(&homes[*k]).term(), &e);
            set(homes[*k], Val::T(t));
        }
        Effect::Swap(a, b) => {
            let (va, vb) = (get(&homes[*a]), get(&homes[*b]));
            set(homes[*a], vb);
            set(homes[*b], va);
        }
    }
    Some(Replaced::Run(out))
}

/// Does `e` read position `k`?
fn reads(e: &recant_mir::ir::Expr, k: usize) -> bool {
    use recant_mir::ir::Expr;
    match e {
        Expr::Lit(_) => false,
        Expr::Val(v) => v.0 as usize == k,
        Expr::Bin(_, a, b) => reads(a, k) || reads(b, k),
        Expr::Not(a) | Expr::Shift(_, a, _) => reads(a, k),
    }
}

impl Segment<'_> {
    fn note(&mut self, n: Note) -> Replaced {
        let made = &mut self.made;
        made.notes.push(n);
        made.noted.push(made.summaries.len());
        Replaced::Note(made.notes.len() - 1)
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
        if let Some((parks, mem)) = &call.state {
            pre.extend(crate::sim_state::given(self.homes, m, parks, mem));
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
            // the certificate checks that DATA_WORDS words follow the start
            None => pre.push(bool_term(k == self.start)),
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
        self.made.obligations.push(app("=>", &[guard, &and(&pre)]));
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
        if let (Some(o), Some(size)) = (&call.called.machine, self.msize) {
            crate::sim_state::gives(self.homes, &mut out, o, size);
        }
        let (ok, assert, full) = (&call.called.ok, &call.called.assert, &call.full);
        let fuel = and(&[not(ok), not(assert), not(full)]);
        let outcomes = vec![
            (
                Cond::S(and(&[ok.clone(), not(full)])),
                Replaced::Run(out.clone()),
            ),
            (
                Cond::S(and(&[assert.clone(), not(full)])),
                self.note(Note::Assert(j)),
            ),
            (Cond::S(full.clone()), self.note(Note::Full)),
            (Cond::S(fuel), self.note(Note::Fuel)),
        ];
        self.made.summaries.push(Summary {
            site,
            entry: m.clone(),
            exit: out,
        });
        Ok(At::Replace(outcomes))
    }
}

/// `true` or `false`.
fn bool_term(b: bool) -> String {
    b.to_string()
}

/// The R-MIR calls of a block: free outcomes, kept for the call sites.
pub(crate) struct Cut {
    /// The names' prefix.
    pub(crate) tag: String,
    /// The calls, in order.
    pub(crate) calls: Vec<Call>,
    /// The free words and `Bool`s declared.
    pub(crate) inputs: Vec<String>,
}

impl Calls for Cut {
    fn call(
        &mut self,
        s: &mut Script,
        dir: Dir,
        proc: usize,
        (args, parks, side): (&[String], &[String], &Side),
    ) -> Result<Called, EncodeError> {
        let j = self.calls.len();
        let mut decl = |name: String, sort| {
            let d = s.declare(&name, sort);
            self.inputs.push(d.clone());
            d
        };
        let ok = decl(format!("{}_c{j}_ok", self.tag), Sort::Bool);
        let stops = decl(format!("{}_c{j}_assert", self.tag), Sort::Bool);
        let full = decl(format!("{}_c{j}_full", self.tag), Sort::Bool);
        let results = (0..args.len())
            .map(|i| decl(format!("{}_c{j}_r{i}", self.tag), Sort::Bv(32)))
            .collect();
        let name = format!("{}_c{j}", self.tag);
        let machine =
            crate::sim_invert_calls::free_outcome(s, &mut self.inputs, &name, args.len(), side);
        // with flags and memory: `assert` is any core stop (`SFuel` claims nothing)
        let assert = match &machine {
            Some(o) => and(&[not(&ok), not(&eq(&o.stop, &Code::Fuel.lit()))]),
            None => and(&[not(&ok), stops]),
        };
        let state = side
            .machine
            .then(|| (parks.to_vec(), side.mem.as_ref().map(|m| m.array.clone())));
        let called = Called {
            assert,
            ok,
            results,
            machine,
        };
        self.calls.push(Call {
            target: Target::Proc(proc, dir),
            args: args.to_vec(),
            called: called.clone(),
            full,
            state,
        });
        Ok(called)
    }
}

#[cfg(test)]
#[path = "sim_call_guards.rs"]
mod guards;
