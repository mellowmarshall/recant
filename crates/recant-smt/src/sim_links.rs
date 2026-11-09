//! The call code's straight-line stretches as the simulation certificates
//! run them (#396): forward from a stretch's start to its end, backward
//! from its end to its start, each by the stretch's lemma, with no word of
//! the stretch run.
//!
//! **The stretches** ([`recant_backend::rules::flows::LinkAdd`],
//! [`crate::backend_link::stretches`]): a call's `ADDI r31` before and
//! after its `SWAPBR` (near or long), a procedure's exit `ADDI r31; NEG
//! r31` before its return `SWAPBR`, the `ADDI r30` of a saving entry and
//! exit, and `main`'s stack start and end. Each placed instance's lemma
//! ([`crate::backend_link::link_lemma`]), which both simulation
//! certificates carry (with park flags in a program with memory or park
//! flags), says: from any machine at the stretch's start with BR 0 (with
//! park flags: a free flag on every register, the stretch's register's
//! live), the run reaches the stretch's end with BR 0, the register plus
//! the offset (negated, for an exit), and every other register, flag and
//! data word unchanged. Its words name no other register, so the stack,
//! the calls in progress and the program's memory are free too.
//!
//! **Forward** ([`ran`]). At a stretch's start with BR 0 and the
//! register's flag the live literal, the hook puts the path at the
//! stretch's end with that machine. **Backward** ([`undone`]). At a
//! stretch's end with BR 0 and the flag live, the hook puts the path at
//! its start with the register `(±x) - add`: by the lemma the forward run
//! from that machine reaches this one, every step running, none a
//! horizon (the encoder models none), so by R-STEP (`fwd_then_bwd`,
//! spec/isa/LAWS.bend) the backward run from here gives it back, as for
//! a branch pair's path ([`crate::sim_jumps`]). Elsewhere (BR not 0, or a
//! flag that is not the live literal) the stretch's words run, counted
//! ([`crate::sim_backend::fallbacks`]).
//!
//! The `SWAPBR`s (the call's transfer, the entry and the return), a saving
//! entry's and exit's `EXCH` of the link with its stack word, and `main`'s
//! `HALT` are no stretch: they run by their own lemmas
//! ([`crate::sim_transfer`], #418).

use crate::backend_flow::Placed;
use crate::backend_link::Stretch;
use crate::pisa::Mach;
use crate::pisa_hook::Replaced;
use crate::pisa_word::{Bin, Cond, Val, Words};
use recant_backend::rules::flows::flow;
use std::collections::{BTreeMap, BTreeSet};

/// The stretches of the placed call code, by start and by end.
#[derive(Clone, Debug, Default)]
pub(crate) struct Links {
    pub(crate) from: BTreeMap<u32, Stretch>,
    pub(crate) to: BTreeMap<u32, Stretch>,
}

/// Every stretch of the placed instances `placed`; a start or an end that
/// two stretches share is left out (its words run).
pub(crate) fn links(placed: &BTreeSet<Placed>) -> Links {
    let mut all = Vec::new();
    for pl in placed {
        let Some(f) = flow(&pl.inst.flow) else {
            continue;
        };
        if let Ok(st) = crate::backend_link::stretches(f, pl) {
            all.extend(st);
        }
    }
    let once = |key: fn(&Stretch) -> u32| {
        let mut n: BTreeMap<u32, usize> = BTreeMap::new();
        all.iter().for_each(|s| *n.entry(key(s)).or_default() += 1);
        all.iter()
            .filter(|s| n[&key(s)] == 1)
            .map(|s| (key(s), *s))
            .collect::<BTreeMap<_, _>>()
    };
    Links {
        from: once(|s| s.from),
        to: once(|s| s.to),
    }
}

/// Is `m` where a stretch runs as its lemma says: BR 0, and the flag of
/// the stretch's register the live literal (with every flag live, words
/// alone, it always is)?
fn takes(m: &Mach, st: &Stretch) -> bool {
    m.br == 0 && m.park[st.reg as usize] == crate::machine::live()
}

/// Forward: the stretch `st` from its start `m`, its register plus the
/// offset (negated, for an exit), at its end. `None` where it does not
/// run as its lemma says ([`takes`]).
pub(crate) fn ran(w: &mut Words, m: &Mach, st: &Stretch) -> Option<Vec<(Cond, Replaced)>> {
    if !takes(m, st) {
        return None;
    }
    let r = st.reg as usize;
    let mut out = m.clone();
    let sum = w.bin(Bin::Add, &m.regs[r], &Val::C(st.add));
    out.regs[r] = match st.neg {
        true => w.neg(&sum),
        false => sum,
    };
    out.pc = st.to;
    Some(vec![(Cond::K(true), Replaced::Run(out))])
}

/// Backward: the stretch `st` undone from its end `m`: its register
/// `(±x) - add` at its start (module doc). `None` where it does not run
/// as its lemma says ([`takes`]).
pub(crate) fn undone(w: &mut Words, m: &Mach, st: &Stretch) -> Option<Vec<(Cond, Replaced)>> {
    if !takes(m, st) {
        return None;
    }
    let r = st.reg as usize;
    let mut back = m.clone();
    let x = match st.neg {
        true => w.neg(&m.regs[r]),
        false => m.regs[r].clone(),
    };
    back.regs[r] = w.bin(Bin::Sub, &x, &Val::C(st.add));
    back.pc = st.from;
    Some(vec![(Cond::K(true), Replaced::Run(back))])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::smtlib::Script;

    /// A stretch on r31 adding 5, negated with `neg`.
    fn on_r31(neg: bool) -> Stretch {
        Stretch {
            from: 10,
            to: 12,
            reg: 31,
            add: 5,
            neg,
        }
    }

    /// The flag check has no reachable near miss (r30 and r31 are never
    /// a home, and no step parks them), so it is pinned here: a stretch
    /// is taken, forward and backward, only with BR 0 and its register's
    /// flag the live literal; a free flag on another register does not
    /// matter. Forward it gives `±(x + add)` at its end, and backward
    /// `(±x) - add` at its start.
    #[test]
    fn a_stretch_is_taken_only_from_its_live_register() {
        let mut s = Script::new();
        let mut w = Words::new(&mut s);
        for neg in [false, true] {
            let st = on_r31(neg);
            let mut m = Mach::new(10, vec![Val::C(0); 32]);
            m.regs[31] = Val::C(7);
            let fwd = ran(&mut w, &m, &st).expect("taken");
            let Replaced::Run(out) = &fwd[0].1 else {
                panic!("a run")
            };
            let want = if neg { 12u32.wrapping_neg() } else { 12 };
            assert_eq!((out.pc, &out.regs[31]), (12, &Val::C(want)));
            let back = undone(&mut w, out, &st).expect("undone");
            let Replaced::Run(b) = &back[0].1 else {
                panic!("a run")
            };
            assert_eq!((b.pc, &b.regs[31]), (10, &Val::C(7)));
            // a free flag on another register: still taken
            let mut other = m.clone();
            other.park[5] = "f5".to_string();
            assert!(ran(&mut w, &other, &st).is_some());
            // a free flag on r31, or BR not 0: not taken, either way
            let mut parked = m.clone();
            parked.park[31] = "f31".to_string();
            assert!(ran(&mut w, &parked, &st).is_none());
            assert!(undone(&mut w, &parked, &st).is_none());
            let mut flying = m.clone();
            flying.br = 3;
            assert!(ran(&mut w, &flying, &st).is_none());
            assert!(undone(&mut w, &flying, &st).is_none());
        }
    }
}
