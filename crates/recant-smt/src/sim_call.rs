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
//!
//! The site's and the entry's `SWAPBR`s, and the return's, run as the
//! call's transfer lemma says ([`crate::sim_transfer`]). In the backward
//! form ([`crate::sim_inverse`]) the hook runs backward: a path enters a
//! callee at its return `SWAPBR` and goes on after its entry `SWAPBR`, by
//! the callee's backward claim.

use crate::backend_struct::Span;
use crate::machine::Code;
use crate::pisa::{Mach, PisaError};
use crate::pisa_hook::{At, Hook, Replaced};
use crate::pisa_stack::Stack;
use crate::pisa_word::{Bin, Cond, Val, Words};
use crate::rmir::EncodeError;
use crate::rmir_block::{Called, Calls};
use crate::rmir_state::Side;
use crate::rmir_word::Known;
use crate::sim_effect::{Place, effect_owned};
use crate::sim_jumps::{Jumps, jumped};
use crate::smtlib::{Script, Sort, and, app, eq, lit, not};
use recant_backend::Target;
use recant_backend::regs::{Home, LINK_WORDS, link, stack};
use recant_mir::ir::Dir;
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
    /// The index after its entry `SWAPBR`, where its certificate starts.
    pub(crate) begin: u32,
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
    /// The direction of the run: backward in the backward form
    /// ([`crate::sim_inverse`]), where a path's place is its PC, past the
    /// index it undoes next, and a call is entered at its callee's exit.
    pub(crate) dir: Dir,
    /// The indices where a path stops (outside calls).
    pub(crate) cuts: &'a BTreeSet<u32>,
    /// A procedure's end (backward: after its entry `SWAPBR`), where a
    /// backward path stops even before its first step.
    pub(crate) end: Option<u32>,
    /// Each code by the index where a call enters it: after its entry
    /// `SWAPBR` (backward: its return `SWAPBR`).
    pub(crate) callees: &'a BTreeMap<u32, Callee>,
    /// The block's call sites (their `SWAPBR`), in order.
    pub(crate) sites: Vec<u32>,
    /// The block's R-MIR calls, in order.
    pub(crate) calls: &'a [Call],
    /// The variables' homes.
    pub(crate) homes: &'a [Home],
    /// Bitmask of home registers (`Relation::reg_mask`).
    pub(crate) reg_mask: u32,
    /// Map from frame word address to variable index (`Relation::word_vars`).
    pub(crate) word_vars: &'a [Option<usize>],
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
    /// The first pool register (`Layout::first_temp`).
    pub(crate) first: u32,
    /// The statements' code the structural check covers, by its first
    /// index ([`crate::backend_struct`]): run as its effect, not word by
    /// word (empty: every word runs).
    pub(crate) spans: &'a BTreeMap<u32, Span>,
    /// The branch pairs' paths, landings and come-froms' stops, run as
    /// their flow lemmas say ([`crate::sim_jumps`]; empty: every word
    /// runs).
    pub(crate) jumps: &'a Jumps,
    /// The call code's stretches, run as their lemmas say
    /// ([`crate::sim_links`]; empty: every word runs).
    pub(crate) links: &'a crate::sim_links::Links,
    /// The call code's transfers, run as their lemmas say
    /// ([`crate::sim_transfer`]; empty: every word runs).
    pub(crate) transfers: &'a crate::sim_transfer::Transfers,
    /// Backward (the backward form), the branch pairs' paths by their end,
    /// and the spans by their end ([`crate::sim_undo`]; empty: every word
    /// runs).
    pub(crate) landings: &'a crate::sim_jumps::Landings,
    /// Backward, the path ends' stops where their cases do not cover
    /// every machine ([`crate::backend_flow_back`], #444).
    pub(crate) back_stops: &'a crate::sim_backend::BackStops,
    /// The parked stops of the pairs on a home register, forward by path
    /// start and backward by path end ([`crate::backend_flow_park`]).
    pub(crate) parks: &'a crate::backend_flow_park::Parks,
    pub(crate) ends: &'a BTreeMap<u32, (u32, &'a Span)>,
    /// The updates its spans defined, so that the backward run of the
    /// segment ([`crate::sim_back`]) folds them back.
    pub(crate) known: Known,
    /// The span starts reached whose span did not run as its effect.
    pub(crate) fell_back: usize,
    /// The branch pairs' path starts reached, BR 0, whose path did not
    /// run as its lemma says: its words ran (#386).
    pub(crate) paths_run: usize,
    /// The stretch starts reached, BR 0, whose stretch did not run as
    /// its lemma says: its words ran (#396).
    pub(crate) links_run: usize,
    /// The transfer starts reached, BR 0, whose transfer did not run as
    /// its lemma says: its words ran (#418).
    pub(crate) transfers_run: usize,
    /// The link `EXCH`s reached, BR 0, not run as their lemma says: their
    /// words ran (#418).
    pub(crate) exchs_run: usize,
    /// Backward (the backward form): the ends taken as their lemma or
    /// effect says from every machine, and those taken under a guard,
    /// whose other case ran by the encoding (#427).
    pub(crate) taken: usize,
    pub(crate) guarded: usize,
    /// Backward: the span ends taken under a guard whose other case stops
    /// as its backward stop lemmas say, no word run (#433).
    pub(crate) stopped: usize,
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
    /// What each span run as its effect must meet of its zero set (each
    /// `guard ⇒ its homes 0`, [`crate::sim_zero`]).
    pub(crate) zero: Vec<String>,
    /// Each stop a span run as its effect made past the span's first
    /// word, and the machine at the span's start: the backward run from
    /// the stop gives that machine back by R-STEP, every word before the
    /// stop having run forward without one ([`crate::sim_back`]).
    pub(crate) inside: Vec<(Mach, Mach)>,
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
        self.at_owned(w, guard, m.clone(), fresh).map(|(a, _)| a)
    }

    fn at_owned(
        &mut self,
        w: &mut Words,
        guard: &str,
        m: Mach,
        fresh: bool,
    ) -> Result<(At, Option<Mach>), PisaError> {
        // backward, `m` is at the next index to undo: the path's own PC is
        // past it
        let pc = match self.dir {
            Dir::Forward => m.pc,
            Dir::Backward => m.pc.wrapping_add(if m.br == 0 { 1 } else { m.br }),
        };
        if m.calls.is_empty() {
            if !fresh && m.br == 0 && self.cuts.contains(&pc) {
                return Ok((At::Cut, Some(m)));
            }
            if self.dir == Dir::Backward {
                // the end block's empty segment ([`crate::sim_inverse`]): it
                // starts at the code's start
                if m.br == 0 && Some(pc) == self.end {
                    return Ok((At::Cut, Some(m)));
                }
                let (r, m) = self.undone_owned(w, guard, m, pc);
                return Ok((r.map_or(At::Step, At::Replace), m));
            }
            if let Some(r) = self.transfer(&m) {
                return Ok((At::Replace(r), Some(m)));
            }
            if let Some(r) = self.parks.pairs.ran(&m) {
                return Ok((At::Replace(r), Some(m)));
            }
            if let Some(j) = self.jumps.get(&m.pc) {
                match jumped(&m, j, self.parks.fwd.get(&m.pc)) {
                    Some(r) => return Ok((At::Replace(r), Some(m))),
                    None if m.br == 0 => self.paths_run += 1,
                    None => {}
                }
            }
            if let Some(st) = self.links.from.get(&m.pc) {
                match crate::sim_links::ran(w, &m, st) {
                    Some(r) => return Ok((At::Replace(r), Some(m))),
                    None if m.br == 0 => self.links_run += 1,
                    None => {}
                }
            }
            let place = Place {
                homes: self.homes,
                reg_mask: self.reg_mask,
                word_vars: self.word_vars,
                frame: self.frame,
                cond: self.cond,
                flags: self.msize.is_some(),
                stops: false,
            };
            let m_pc = m.pc;
            let (run, orig) = match self.spans.get(&m_pc) {
                Some(sp) => {
                    let needs = crate::sim_zero::span_needs(&m, sp, (self.homes, self.first));
                    let below = crate::sim_range::span_below(&m, sp, (self.homes, self.first));
                    let (run, orig) =
                        effect_owned(w, &mut self.known, place, m, (m_pc, sp), Dir::Forward);
                    if run.is_some() && !needs.is_empty() {
                        self.made.zero.push(app("=>", &[guard, &and(&needs)]));
                    }
                    // an unmasked access reads below its bound (#793)
                    self.made
                        .zero
                        .extend(below.map(|b| app("=>", &[guard, &b])));
                    let run_ = run.as_deref().unwrap_or_default();
                    let at = (self.homes, self.first);
                    let leaves = crate::sim_zero::leaves(guard, sp, run_, at);
                    self.made.zero.extend(leaves);
                    (run, orig)
                }
                None => (None, Some(m)),
            };
            if run.is_none() && self.spans.contains_key(&m_pc) {
                self.fell_back += 1;
            }
            if let Some(r) = &run {
                for (_, x) in r {
                    if let Replaced::Stop(_, here) = x
                        && here.pc != m_pc
                        && let Some(orig_m) = &orig
                    {
                        self.made.inside.push((here.clone(), orig_m.clone()));
                    }
                }
            }
            return Ok(match run {
                Some(r) => (At::Replace(r), orig),
                None => (At::Step, orig),
            });
        }
        if fresh || (self.dir == Dir::Backward && m.br != 0) {
            return Ok((At::Step, Some(m)));
        }
        if let Some(r) = self.transfer(&m) {
            return Ok((At::Replace(r), Some(m)));
        }
        if self.dir == Dir::Backward {
            let (r, m) = self.undone_owned(w, guard, m, pc);
            if let Some(r) = r {
                return Ok((At::Replace(r), m));
            }
            let m = m.expect("undone fallback preserves machine");
            return match self.callees.get(&pc) {
                Some(c) => self.summary(w, guard, &m, *c).map(|a| (a, Some(m))),
                None => Ok((At::Step, Some(m))),
            };
        }
        match self.callees.get(&pc) {
            Some(c) => self.summary(w, guard, &m, *c).map(|a| (a, Some(m))),
            None => Ok((At::Step, Some(m))),
        }
    }
}

impl Segment<'_> {
    /// Forward, a call's transfer or `main`'s `HALT` at `m` as its lemma
    /// says ([`crate::sim_transfer`]); its words run where it does not
    /// (counted), and a link `EXCH` reached is counted.
    fn transfer(&mut self, m: &Mach) -> Option<Vec<(Cond, Replaced)>> {
        use crate::sim_transfer::Taken;
        if self.dir == Dir::Backward {
            return None;
        }
        match self.transfers.exch(m, false, self.mem) {
            Taken::Ran(r) => return Some(r),
            Taken::Words => self.exchs_run += 1,
            Taken::No => {}
        }
        match self.transfers.ran(m) {
            Taken::Ran(r) => Some(r),
            Taken::Words => {
                self.transfers_run += 1;
                None
            }
            Taken::No => None,
        }
    }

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
        // backward, the R-MIR call of the inverse runs the code of the
        // other direction (`call p` undone is `uncall p`)
        let target = match (self.dir, callee.target) {
            (Dir::Backward, Target::Proc(i, d)) => Target::Proc(i, d.flip()),
            (_, t) => t,
        };
        let mut pre = vec![bool_term(call.target == target), bool_term(m.br == 0)];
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
        let home_reg = |r: u32| r < 32 && (self.reg_mask & (1u32 << r)) != 0;
        for r in (1..32).filter(|r| !home_reg(*r) && *r != sp && *r != lk) {
            pre.push(eq(&m.reg(r).term(), &zero));
        }
        let home_word = |a: u32| self.word_vars.get(a as usize).copied().flatten().is_some();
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
        // the callee's exit relation (backward: its entry relation, at its
        // begin, the R-MIR call of the inverse's end words in the homes)
        let to = match self.dir {
            Dir::Forward => callee.exit,
            Dir::Backward => callee.begin,
        };
        let mut out = Mach::new(to, vec![Val::C(0); 32]);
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
