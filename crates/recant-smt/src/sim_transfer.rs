//! The call code's transfers as the simulation certificates run them
//! (#418): a call's `SWAPBR`s into its callee and back, and `main`'s
//! `HALT`, each by its lemma ([`crate::backend_transfer`]), with no word
//! of it run.
//!
//! **Forward** ([`Transfers::ran`]). At a call's site with BR 0, outside
//! calls, `c - p` in r31 and r31's flag the live literal, the hook puts
//! the path at the callee's begin `c + 1` with the site on the calls in
//! progress (where the call summary takes it, [`crate::sim_call`]); at
//! the callee's exit inside that call, with `p - e` in r31, at `p + 1`
//! with the site taken off; at `main`'s `HALT` with BR 0 it stops there
//! with `THalt`. **Backward** ([`Transfers::undone`]). At `p + 1` with
//! BR 0 outside calls, or at `c + 1` inside the site's call, with the same
//! link and flag, the hook puts the path at the transfer's start: by the
//! lemma the forward run from that machine reaches this one, every step
//! running, none a horizon, so by R-STEP (`fwd_then_bwd`,
//! spec/isa/LAWS.bend) the backward run from here gives it back, as for a
//! stretch ([`crate::sim_links`]). **A saving entry's or exit's link
//! `EXCH`** ([`Transfers::exch`]): at it (backward: past it) with BR 0,
//! outside calls, `LINK_WORDS` in r30 over a free stack base, r30's and
//! r31's flags the live literal, the hook exchanges r31 and the stack word
//! where that word is in the memory, and stops with `TMem` there where it
//! is not, as its lemma says (backward: the run by R-STEP, the `EXCH`
//! undone is the `EXCH`; the `TMem` stop as the encoding gives it, since
//! R-STEP covers runs, not stops, and the query's bytes are the
//! encoding's). Elsewhere the words run, counted
//! ([`crate::sim_backend::fallbacks`]).

use crate::backend_flow::Placed;
use crate::backend_transfer::Transfer;
use crate::pisa::{Mach, Why};
use crate::pisa_hook::Replaced;
use crate::pisa_word::{Cond, Val};
use crate::smtlib::{app, lit, not};
use recant_backend::regs::{LINK_WORDS, link, stack};
use recant_backend::rules::flows::flow;
use std::collections::{BTreeMap, BTreeSet};

/// The transfers of a program's call code, by where each starts and ends.
#[derive(Clone, Debug, Default)]
pub(crate) struct Transfers {
    /// By site: into the callee.
    into: BTreeMap<u32, Transfer>,
    /// By the callee's exit and the site: back.
    back: BTreeMap<(u32, u32), Transfer>,
    /// Backward, by `p + 1`: back undone.
    back_end: BTreeMap<u32, Transfer>,
    /// Backward, by `c + 1` and the site: into undone.
    into_end: BTreeMap<(u32, u32), Transfer>,
    /// `main`'s `HALT`.
    halt: Option<u32>,
    /// The link `EXCH`s of the saving entries and exits.
    pub(crate) exchs: BTreeSet<u32>,
}

/// The transfers of the placed call code `placed` and `main`'s `HALT` at
/// `halt`.
pub(crate) fn transfers(placed: &BTreeSet<Placed>, halt: u32) -> Result<Transfers, String> {
    let mut t = Transfers {
        halt: Some(halt),
        ..Transfers::default()
    };
    for x in crate::backend_transfer::transfers(placed)? {
        t.into.insert(x.site, x);
        t.back.insert((x.exit, x.site), x);
        t.back_end.insert(x.site + 1, x);
        t.into_end.insert((x.entry + 1, x.site), x);
    }
    for pl in placed {
        let line = match pl.inst.flow.as_str() {
            "entry-save" => 2,
            "exit-save" => 0,
            _ => continue,
        };
        if flow(&pl.inst.flow).is_some()
            && let Some(at) = pl.at.first()
        {
            t.exchs.insert(at + line);
        }
    }
    Ok(t)
}

/// Is `m` where a transfer runs as its lemma says: BR 0, `l` in r31 and
/// r31's flag the live literal?
fn takes(m: &Mach, l: u32) -> bool {
    let lk = link().index();
    m.br == 0 && m.regs[lk] == Val::C(l) && m.park[lk] == crate::machine::live()
}

/// What a hook does at a transfer: run it as its lemma says, or not
/// (its words run: counted when it is one).
pub(crate) enum Taken {
    Ran(Vec<(Cond, Replaced)>),
    Words,
    No,
}

impl Transfers {
    /// A link `EXCH` at `m` (its PC the next index) in a run in direction
    /// `dir` (backward, the `EXCH` before it), `mem` words of data memory:
    /// as its lemma says (module doc).
    pub(crate) fn exch(&self, m: &Mach, back: bool, mem: usize) -> Taken {
        let at = m.pc;
        if !m.calls.is_empty() || !self.exchs.contains(&at) {
            return Taken::No;
        }
        let (lk, sp) = (link().index(), stack().index());
        let live = crate::machine::live();
        let takes = m.br == 0
            && m.regs[sp] == Val::C(LINK_WORDS)
            && m.park[lk] == live
            && m.park[sp] == live
            && m.stack.as_ref().is_some_and(|st| st.reg == stack().bits());
        let Some(st) = m.stack.as_ref().filter(|_| takes) else {
            return if m.br == 0 { Taken::Words } else { Taken::No };
        };
        let k = lit(32, u64::from(LINK_WORDS));
        let inside = app(
            "bvult",
            &[&app("bvadd", &[&st.base, &k]), &lit(32, mem as u64)],
        );
        let mut out = m.clone();
        let word = st.words.get(&LINK_WORDS).cloned().unwrap_or(Val::C(0));
        out.regs[lk] = word;
        if let Some(s) = out.stack.as_mut() {
            s.words.insert(LINK_WORDS, m.regs[lk].clone());
        }
        // forward at `at + 1`; backward the path's own PC is `at`; a stop
        // keeps the machine before the step (backward, its PC past `at`)
        let mut here = m.clone();
        (out.pc, here.pc) = match back {
            false => (at + 1, at),
            true => (at, at + 1),
        };
        Taken::Ran(vec![
            (Cond::S(inside.clone()), Replaced::Run(out)),
            (Cond::S(not(&inside)), Replaced::Stop(Why::TMem, here)),
        ])
    }

    /// Forward, at `m` (its PC the next index).
    pub(crate) fn ran(&self, m: &Mach) -> Taken {
        let site = m.calls.last().copied();
        let (t, l, to) = match site {
            None if self.halt == Some(m.pc) => {
                return match m.br == 0 {
                    true => {
                        Taken::Ran(vec![(Cond::K(true), Replaced::Stop(Why::THalt, m.clone()))])
                    }
                    false => Taken::No,
                };
            }
            None => match self.into.get(&m.pc) {
                Some(t) => (t, t.into(), t.entry + 1),
                None => return Taken::No,
            },
            Some(s) => match self.back.get(&(m.pc, s)) {
                Some(t) => (t, t.back(), t.site + 1),
                None => return Taken::No,
            },
        };
        if !takes(m, l) {
            return if m.br == 0 { Taken::Words } else { Taken::No };
        }
        let mut out = m.clone();
        out.pc = to;
        match site {
            None => out.calls.push(t.site),
            Some(_) => _ = out.calls.pop(),
        }
        Taken::Ran(vec![(Cond::K(true), Replaced::Run(out))])
    }

    /// Backward, at `m` whose own PC is `pc` (past the index it undoes
    /// next).
    pub(crate) fn undone(&self, m: &Mach, pc: u32) -> Taken {
        let site = m.calls.last().copied();
        let (t, l, to) = match site {
            None => match self.back_end.get(&pc) {
                Some(t) => (t, t.back(), t.exit),
                None => return Taken::No,
            },
            Some(s) => match self.into_end.get(&(pc, s)) {
                Some(t) => (t, t.into(), t.site),
                None => return Taken::No,
            },
        };
        if !takes(m, l) {
            return if m.br == 0 { Taken::Words } else { Taken::No };
        }
        let mut out = m.clone();
        out.pc = to;
        match site {
            None => out.calls.push(t.site),
            Some(_) => _ = out.calls.pop(),
        }
        Taken::Ran(vec![(Cond::K(true), Replaced::Run(out))])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A call at site 10 of a callee with entry 20 and exit 30.
    fn call() -> Transfers {
        let t = Transfer {
            site: 10,
            entry: 20,
            exit: 30,
        };
        Transfers {
            into: [(10, t)].into(),
            back: [((30, 10), t)].into(),
            back_end: [(11, t)].into(),
            into_end: [((21, 10), t)].into(),
            halt: Some(40),
            exchs: [50].into(),
        }
    }

    fn at(pc: u32, r31: u32) -> Mach {
        let mut m = Mach::new(pc, vec![Val::C(0); 32]);
        m.regs[31] = Val::C(r31);
        m
    }

    fn run(t: Taken) -> Mach {
        match t {
            Taken::Ran(r) => match &r[..] {
                [(Cond::K(true), Replaced::Run(m))] => m.clone(),
                _ => panic!("one run"),
            },
            _ => panic!("taken"),
        }
    }

    /// The hook's checks have no reachable near miss (r30 and r31 are
    /// never a home, and no step parks them), so they are pinned here: a
    /// transfer is taken, forward and backward, only with BR 0, its link
    /// in r31 and r31's flag the live literal, and moves the site onto or
    /// off the calls in progress; `HALT` stops with `THalt`.
    #[test]
    fn a_transfer_is_taken_only_from_its_link() {
        let t = call();
        let into = run(t.ran(&at(10, 10)));
        assert_eq!((into.pc, &into.calls[..]), (21, &[10][..]));
        let mut e = at(30, 10u32.wrapping_sub(30));
        e.calls = vec![10];
        let back = run(t.ran(&e));
        assert_eq!((back.pc, back.calls.len()), (11, 0));
        // backward: from `p + 1` to the exit inside the call, and from
        // `c + 1` to the site
        let b = run(t.undone(&at(10, 10u32.wrapping_sub(30)), 11));
        assert_eq!((b.pc, &b.calls[..]), (30, &[10][..]));
        let mut c1 = at(20, 10);
        c1.calls = vec![10];
        let s = run(t.undone(&c1, 21));
        assert_eq!((s.pc, s.calls.len()), (10, 0));
        // the wrong link, BR not 0, or a free flag on r31: the words run
        assert!(matches!(t.ran(&at(10, 11)), Taken::Words));
        let mut flying = at(10, 10);
        flying.br = 3;
        assert!(matches!(t.ran(&flying), Taken::No));
        let mut parked = at(10, 10);
        parked.park[31] = "f31".to_string();
        assert!(matches!(t.ran(&parked), Taken::Words));
        assert!(matches!(t.undone(&parked, 21), Taken::No));
        // another site's call: not this transfer back
        let mut other = e.clone();
        other.calls = vec![12];
        assert!(matches!(t.ran(&other), Taken::No));
        match t.ran(&at(40, 0)) {
            Taken::Ran(r) => {
                assert!(matches!(&r[..], [(_, Replaced::Stop(Why::THalt, m))] if m.pc == 40))
            }
            _ => panic!("HALT stops"),
        }
    }

    /// A link `EXCH` is taken only with BR 0, `LINK_WORDS` in r30 over a
    /// stack base and r30's and r31's flags live; it exchanges r31 and the
    /// stack word where that word is in the memory, and stops with `TMem`
    /// where it is not (both outcomes, each under its guard).
    #[test]
    fn a_link_exch_exchanges_or_fills_the_stack() {
        let t = call();
        let mut m = at(50, 7);
        m.regs[30] = Val::C(LINK_WORDS);
        m.stack = Some(crate::pisa_stack::Stack {
            reg: 30,
            base: "base".to_string(),
            frame: 4,
            words: [(LINK_WORDS, Val::C(9))].into(),
        });
        for back in [false, true] {
            let Taken::Ran(r) = t.exch(&m, back, 100) else {
                panic!("taken")
            };
            let [
                (Cond::S(g), Replaced::Run(out)),
                (Cond::S(h), Replaced::Stop(Why::TMem, here)),
            ] = &r[..]
            else {
                panic!("a run and a stop")
            };
            assert_eq!(h, &not(g));
            assert!(g.contains("base"), "{g}");
            assert_eq!(out.regs[31], Val::C(9));
            let st = out.stack.as_ref().expect("a stack");
            assert_eq!(st.words[&LINK_WORDS], Val::C(7));
            let pcs = match back {
                false => (51, 50),
                true => (50, 51),
            };
            assert_eq!((out.pc, here.pc), pcs);
        }
        let mut parked = m.clone();
        parked.park[30] = "f30".to_string();
        assert!(matches!(t.exch(&parked, false, 100), Taken::Words));
        let mut moved = m.clone();
        moved.regs[30] = Val::C(2);
        assert!(matches!(t.exch(&moved, false, 100), Taken::Words));
        let mut inside = m.clone();
        inside.calls = vec![10];
        assert!(matches!(t.exch(&inside, false, 100), Taken::No));
    }
}
