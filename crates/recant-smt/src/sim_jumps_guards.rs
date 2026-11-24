//! The conditions the branch pairs' paths rest on (#231, #233, the module
//! doc of [`super`]): each path is taken with its own case, start and end
//! (a stop with its come-from's PC and BR), a start whose cases do not
//! cover every machine and an end whose cases overlap are left to run word
//! by word, a path is taken forward only from BR 0, and backward only from
//! the BR it ends with.

use super::{Jumps, Landings, grouped, jumped, jumps, landings, undone};
use crate::backend_flow::Placed;
use crate::backend_place::Reach;
use crate::pisa::{Mach, Why};
use crate::pisa_hook::Replaced;
use crate::pisa_word::{Cond, Val};
use recant_backend::rules::flows::{FlowInst, When};
use recant_emu::isa::Reg;
use std::collections::BTreeSet;

fn placed(flow: &'static str, c: Option<u32>, at: [u32; 2]) -> Placed {
    let regs = c.map(Reg::from_bits).into_iter().collect();
    let labels = vec!["s".to_string(), "t".to_string()];
    Placed {
        inst: FlowInst::of(flow, regs, labels, 0),
        at: at.to_vec(),
        outside: Vec::new(),
    }
}

fn set(ps: &[Placed]) -> BTreeSet<Placed> {
    ps.iter().cloned().collect()
}

fn back(ps: &[Placed]) -> Landings {
    landings(&set(ps))
}

fn fwd(ps: &[Placed]) -> Jumps {
    jumps(&set(ps))
}

const fn land(pc: u32) -> Reach {
    Reach {
        pc,
        br: 0,
        come: false,
    }
}

const fn stop(pc: u32, br: u32) -> Reach {
    Reach { pc, br, come: true }
}

fn r3() -> Option<Reg> {
    Some(Reg::from_bits(3))
}

#[test]
fn each_path_is_taken_forward_with_its_case_and_end() {
    // cond-jump: taken lands past t, the fall-through past s
    let j = fwd(&[placed("cond-jump", Some(3), [10, 20])]);
    let both = vec![(When::NonZero, land(21)), (When::Zero, land(11))];
    assert_eq!(j.get(&10), Some(&(r3(), both)));
    assert_eq!(j.len(), 1);
    // cond-entry: from its jump, the zero case stops at t's CBNZ with the
    // jump's offset in BR; from the fall-through into t, the other case
    // stops there with BR 0
    let e = fwd(&[placed("cond-entry", Some(3), [10, 20])]);
    let from_s = vec![(When::NonZero, land(21)), (When::Zero, stop(20, 10))];
    let from_t = vec![(When::Zero, land(21)), (When::NonZero, stop(20, 0))];
    assert_eq!(e.get(&10), Some(&(r3(), from_s)));
    assert_eq!(e.get(&20), Some(&(r3(), from_t)));
    assert_eq!(e.len(), 2);
    let u = fwd(&[placed("jump", None, [10, 20])]);
    assert_eq!(u.get(&10), Some(&(None, vec![(When::Any, land(21))])));
}

#[test]
fn a_start_whose_cases_do_not_cover_every_machine_runs_word_by_word() {
    // a jump's start and a cond-jump's piece 0 at one index: `Any` with
    // others (they overlap)
    let mixed = fwd(&[
        placed("jump", None, [10, 20]),
        placed("cond-jump", Some(3), [10, 30]),
    ]);
    assert!(!mixed.contains_key(&10));
    // the cases of one register, the other register's alone: neither
    // covers every machine
    let regs = fwd(&[
        placed("cond-entry", Some(3), [10, 20]),
        placed("cond-entry", Some(4), [30, 20]),
    ]);
    assert!(!regs.contains_key(&20));
    assert!(regs.contains_key(&10) && regs.contains_key(&30));
}

#[test]
fn each_path_is_reversed_with_its_case_and_start() {
    // cond-jump: taken lands past t, the fall-through past s
    let j = back(&[placed("cond-jump", Some(3), [10, 20])]);
    assert_eq!(j.get(&(21, 0)), Some(&(r3(), vec![(When::NonZero, 10)])));
    assert_eq!(j.get(&(11, 0)), Some(&(r3(), vec![(When::Zero, 10)])));
    assert_eq!(j.len(), 2);
    // cond-entry: its landing from its jump (not 0) and from the
    // fall-through into t (0); its jump's stop at t with BR 10; the stop
    // of the fall-through is at its own start, so it is left out
    let e = back(&[placed("cond-entry", Some(3), [10, 20])]);
    assert_eq!(
        e.get(&(21, 0)),
        Some(&(r3(), vec![(When::NonZero, 10), (When::Zero, 20)]))
    );
    assert_eq!(e.get(&(20, 10)), Some(&(r3(), vec![(When::Zero, 10)])));
    assert_eq!(e.len(), 2);
    let u = back(&[placed("jump", None, [10, 20])]);
    assert_eq!(u.get(&(21, 0)), Some(&(None, vec![(When::Any, 10)])));
}

#[test]
fn an_end_whose_cases_overlap_runs_word_by_word() {
    // two jumps onto one landing: `Any` twice
    let two = back(&[
        placed("jump", None, [10, 20]),
        placed("jump", None, [30, 20]),
    ]);
    assert!(!two.contains_key(&(21, 0)));
    // a jump and a conditional entry onto one landing: `Any` with others
    let mixed = back(&[
        placed("jump", None, [10, 20]),
        placed("cond-entry", Some(3), [30, 20]),
    ]);
    assert!(!mixed.contains_key(&(21, 0)));
    // cases that do not overlap (one pair's taken path, another's
    // fall-through), on two condition registers
    let regs = back(&[
        placed("cond-jump", Some(3), [10, 20]),
        placed("cond-jump", Some(4), [20, 40]),
    ]);
    assert!(!regs.contains_key(&(21, 0)));
    let one = back(&[
        placed("cond-jump", Some(3), [10, 20]),
        placed("cond-jump", Some(3), [20, 40]),
    ]);
    assert_eq!(
        one.get(&(21, 0)),
        Some(&(r3(), vec![(When::NonZero, 10), (When::Zero, 20)]))
    );
    // the same, on one register: `NonZero` twice
    let same = back(&[
        placed("cond-jump", Some(3), [10, 20]),
        placed("cond-jump", Some(3), [30, 20]),
    ]);
    assert!(!same.contains_key(&(21, 0)));
    // the other ends of those pairs are still taken
    assert!(same.contains_key(&(11, 0)) && same.contains_key(&(31, 0)));
}

/// The guard term and the outcome's kind, PC and BR.
fn outcomes(out: &[(Cond, Replaced)]) -> Vec<(String, Option<Why>, u32, u32)> {
    out.iter()
        .map(|(c, r)| match (c, r) {
            (Cond::S(g), Replaced::Run(o)) => (g.clone(), None, o.pc, o.br),
            (Cond::S(g), Replaced::Stop(w, o)) => (g.clone(), Some(*w), o.pc, o.br),
            _ => panic!("a guarded run or stop"),
        })
        .collect()
}

#[test]
fn a_path_is_taken_forward_only_from_br_0_and_stops_as_stated() {
    let j = (
        r3(),
        vec![(When::NonZero, land(21)), (When::Zero, stop(20, 10))],
    );
    let mut m = Mach::new(10, vec![Val::C(0); 32]);
    m.regs[3] = Val::T("x".to_string());
    let out = outcomes(&jumped(&m, &j, None).expect("from BR 0"));
    assert_eq!(out.len(), 2);
    assert!(out[0].0.contains("not") && out[0].1.is_none());
    assert_eq!((out[0].2, out[0].3), (21, 0));
    assert!(!out[1].0.contains("not") && out[1].1 == Some(Why::TCome));
    assert_eq!((out[1].2, out[1].3), (20, 10));
    m.br = 1;
    assert!(jumped(&m, &j, None).is_none());
}

#[test]
fn a_path_is_undone_to_its_start_with_br_0() {
    let j = (r3(), vec![(When::NonZero, 10), (When::Zero, 20)]);
    let l: Landings = [((21, 7), j)].into_iter().collect();
    let mut m = Mach::new(14, vec![Val::C(0); 32]);
    m.regs[3] = Val::T("x".to_string());
    m.br = 7;
    let out = outcomes(&undone(&l, 21, &m, None).expect("an end at BR 7"));
    assert_eq!(out.len(), 2);
    assert!(out[0].0.contains("not") && out[0].1.is_none());
    assert_eq!((out[0].2, out[0].3), (10, 0));
    assert!(!out[1].0.contains("not") && out[1].1.is_none());
    assert_eq!((out[1].2, out[1].3), (20, 0));
    // the end is at its PC and BR: not at another BR
    m.br = 0;
    assert!(undone(&l, 21, &m, None).is_none());
}

#[test]
fn a_far_entry_s_stops_are_undone_by_their_br() {
    // far-entry: s at 10; sk 20, t 21, n 22, sf 23, h 24
    let labels = ["s", "t", "n", "h", "sk", "sf"].map(String::from).to_vec();
    let pl = Placed {
        inst: FlowInst::of("far-entry", vec![Reg::from_bits(3)], labels, 0),
        at: vec![10, 20],
        outside: Vec::new(),
    };
    let l = back(&[pl]);
    // from its jump the zero case stops at h with BR h - n; from sk the
    // other case stops at h with BR 0
    assert_eq!(l.get(&(24, 2)), Some(&(r3(), vec![(When::Zero, 10)])));
    assert_eq!(l.get(&(24, 0)), Some(&(r3(), vec![(When::NonZero, 20)])));
    assert_eq!(
        l.get(&(25, 0)),
        Some(&(r3(), vec![(When::NonZero, 10), (When::Zero, 20)]))
    );
    assert_eq!(l.len(), 3);
}

#[test]
fn a_start_with_one_case_runs_word_by_word() {
    // one path from a start, `NonZero` alone: it does not cover a zero
    // register, so forward it is left out; backward an end may have one
    let one = || [(10u32, (r3(), When::NonZero, land(21)))].into_iter();
    assert!(grouped(one(), true).is_empty());
    assert_eq!(grouped(one(), false).len(), 1);
}

/// With park flags (#386): a path's lemma takes its condition register
/// live, so a path is taken, forward and backward, only where that flag
/// is the live literal; elsewhere its words run. A `jump` names no
/// register, so it is taken whatever the flags.
#[test]
fn a_path_is_taken_only_where_its_condition_register_is_live() {
    let j = (
        r3(),
        vec![(When::NonZero, land(21)), (When::Zero, stop(20, 10))],
    );
    let mut m = Mach::new(10, vec![Val::C(0); 32]);
    m.park[5] = "f5".to_string();
    assert!(jumped(&m, &j, None).is_some(), "another register's flag");
    m.park[3] = "f3".to_string();
    assert!(jumped(&m, &j, None).is_none(), "a free flag on c");
    let any = (None, vec![(When::Any, land(21))]);
    assert!(jumped(&m, &any, None).is_some(), "a jump names no register");
    // backward: the cond-jump's taken path ends at 21 with BR 0
    let ls = back(&[placed("cond-jump", Some(3), [10, 20])]);
    let mut e = Mach::new(21, vec![Val::C(0); 32]);
    assert!(undone(&ls, 21, &e, None).is_some(), "every flag live");
    e.park[3] = "f3".to_string();
    assert!(undone(&ls, 21, &e, None).is_none(), "a free flag on c");
}

/// The backward stop of a path end whose cases do not cover every
/// machine (#444): the end's one path, its `BNZ` and its case match the
/// lemma's stop; the stop is in the other case, `TCome` at the `BNZ` with
/// the lemma's BR (the PC past the `BNZ` by it). Elsewhere (another path
/// at the end, another start, a free flag on `c`, BR not 0) the words
/// run. Light: no solver.
#[test]
fn a_path_end_stops_in_the_other_case() {
    use crate::backend_flow_back::BackStop;
    use crate::smtlib::eq;
    let c = Reg::from_bits(3);
    let ls = back(&[placed("cond-jump", Some(3), [10, 20])]);
    let stop = |when, end, br| BackStop {
        c,
        when,
        start: 10,
        end,
        br,
    };
    let stops: crate::sim_backend::BackStops = [
        (11, vec![stop(When::Zero, 11, 0)]),
        (21, vec![stop(When::NonZero, 21, 10)]),
    ]
    .into_iter()
    .collect();
    let mut m = Mach::new(10, vec![Val::C(0); 32]);
    m.regs[3] = Val::T("x".to_string());
    let zero = eq("x", &Val::C(0).term());
    // the fall-through's end: the stop where c is not 0, BR 0
    let (g, s) = super::stopped(&stops, &ls, (11, false), &m).expect("a stop");
    assert_eq!(g, Cond::S(crate::smtlib::not(&zero)));
    let Replaced::Stop(Why::TCome, here) = s else {
        panic!("a TCome stop")
    };
    assert_eq!(
        (here.pc, here.br, here.next(recant_mir::ir::Dir::Backward)),
        (11, 0, 10)
    );
    // the taken path's end: the stop where c is 0, BR the BNZ's offset
    let (g, s) = super::stopped(&stops, &ls, (21, false), &m).expect("a stop");
    let nonzero = crate::smtlib::not(&zero);
    assert_eq!(g, Cond::S(crate::smtlib::not(&nonzero)));
    let Replaced::Stop(Why::TCome, here) = s else {
        panic!("a TCome stop")
    };
    assert_eq!(
        (here.pc, here.br, here.next(recant_mir::ir::Dir::Backward)),
        (20, 10, 10)
    );
    // no lemma's stop for another start, a covered end, c's flag free, BR
    let moved: crate::sim_backend::BackStops = [(
        11,
        vec![BackStop {
            start: 9,
            ..stop(When::Zero, 11, 0)
        }],
    )]
    .into_iter()
    .collect();
    assert!(super::stopped(&moved, &ls, (11, false), &m).is_none());
    let both = back(&[
        placed("cond-jump", Some(3), [10, 20]),
        placed("cond-jump", Some(3), [20, 40]),
    ]);
    let at21: crate::sim_backend::BackStops = [(21, vec![stop(When::NonZero, 21, 10)])]
        .into_iter()
        .collect();
    assert!(super::stopped(&at21, &both, (21, false), &m).is_none());
    let mut parked = m.clone();
    parked.park[3] = "f3".to_string();
    assert!(super::stopped(&stops, &ls, (11, false), &parked).is_none());
    let mut flying = m.clone();
    flying.br = 2;
    assert!(super::stopped(&stops, &ls, (11, false), &flying).is_none());
}

/// A pair on a home register (#784, [`crate::backend_flow_park`]): where
/// its flag is free and a parked stop on that register is stated, the
/// start splits three ways: each case under the flag live, and `TPark`
/// at the stop's machine where it is not; a stop on another register is
/// no stop (its words run); a literally parked flag takes the stop
/// (forward) or the undone start (an undone end, backward) under `true`.
#[test]
fn a_parked_home_register_splits_three_ways() {
    use crate::backend_flow_park::ParkStop;
    use recant_mir::ir::Dir;
    let j = (
        r3(),
        vec![(When::NonZero, land(21)), (When::Zero, land(11))],
    );
    let park = |c: u32, dir, from, at, undo| ParkStop {
        c: Reg::from_bits(c),
        dir,
        from,
        at,
        undo,
    };
    let mut m = Mach::new(10, vec![Val::C(0); 32]);
    m.regs[3] = Val::T("x".to_string());
    m.park[3] = "f3".to_string();
    let p = park(3, Dir::Forward, (10, 0), (10, 0), false);
    let out = outcomes(&jumped(&m, &j, Some(&p)).expect("split"));
    assert_eq!(out.len(), 3);
    assert!(out[..2].iter().all(|o| o.0.contains("f3") && o.1.is_none()));
    assert_eq!((out[0].2, out[1].2), (21, 11));
    assert!(out[2].0.contains("f3") && out[2].1 == Some(Why::TPark));
    assert_eq!((out[2].2, out[2].3), (10, 0));
    let other = park(4, Dir::Forward, (10, 0), (10, 0), false);
    assert!(jumped(&m, &j, Some(&other)).is_none(), "another register");
    // a literally parked flag: the stop under a true guard
    m.park[3] = crate::machine::flag(Some(false));
    let all = jumped(&m, &j, Some(&p)).expect("split");
    assert!(matches!(
        all.last(),
        Some((Cond::S(t), Replaced::Stop(Why::TPark, s))) if t == "true" && (s.pc, s.br) == (10, 0)
    ));
    // backward: an undone end goes to the path's start, BR 0
    let ls = back(&[placed("cond-entry", Some(3), [10, 20])]);
    let (key, _) = ls.iter().find(|(k, _)| k.1 != 0).expect("a stop end");
    let u = park(3, Dir::Backward, *key, (10, 0), true);
    let mut e = Mach::new(key.0, vec![Val::C(0); 32]);
    e.br = key.1;
    e.park[3] = crate::machine::flag(Some(true));
    let back = undone(&ls, key.0, &e, Some(&u)).expect("split");
    assert!(matches!(
        back.last(),
        Some((Cond::S(t), Replaced::Run(s))) if t == "true" && (s.pc, s.br) == (10, 0)
    ));
}
