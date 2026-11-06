//! The conditions the backward branch pairs rest on (#231, the module doc
//! of [`super`]): each landing path is reversed with its own case and
//! start, an end whose cases overlap is left to run word by word, and a
//! path is taken only from BR 0.

use super::landings;
use crate::backend_flow::Placed;
use crate::pisa::Mach;
use crate::pisa_hook::Replaced;
use crate::pisa_word::{Cond, Val};
use crate::sim_call::jumped;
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

fn of(ps: &[Placed]) -> super::Jumps {
    landings(&ps.iter().cloned().collect::<BTreeSet<_>>())
}

#[test]
fn each_landing_path_is_reversed_with_its_case_and_start() {
    let r3 = Some(Reg::from_bits(3));
    // cond-jump: taken lands past t, the fall-through past s
    let j = of(&[placed("cond-jump", Some(3), [10, 20])]);
    assert_eq!(j.get(&21), Some(&(r3, vec![(When::NonZero, 10)])));
    assert_eq!(j.get(&11), Some(&(r3, vec![(When::Zero, 10)])));
    assert_eq!(j.len(), 2);
    // cond-entry: from its jump (not 0) and from the fall-through into t (0)
    let e = of(&[placed("cond-entry", Some(3), [10, 20])]);
    assert_eq!(
        e.get(&21),
        Some(&(r3, vec![(When::NonZero, 10), (When::Zero, 20)]))
    );
    assert_eq!(e.len(), 1);
    let u = of(&[placed("jump", None, [10, 20])]);
    assert_eq!(u.get(&21), Some(&(None, vec![(When::Any, 10)])));
}

#[test]
fn an_end_whose_cases_overlap_runs_word_by_word() {
    // two jumps onto one landing: `Any` twice
    let two = of(&[
        placed("jump", None, [10, 20]),
        placed("jump", None, [30, 20]),
    ]);
    assert!(two.get(&21).is_none());
    // a jump and a conditional entry onto one landing: `Any` with others
    let mixed = of(&[
        placed("jump", None, [10, 20]),
        placed("cond-entry", Some(3), [30, 20]),
    ]);
    assert!(mixed.get(&21).is_none());
    // cases that do not overlap (one pair's taken path, another's
    // fall-through), on two condition registers
    let regs = of(&[
        placed("cond-jump", Some(3), [10, 20]),
        placed("cond-jump", Some(4), [20, 40]),
    ]);
    assert!(regs.get(&21).is_none());
    let one = of(&[
        placed("cond-jump", Some(3), [10, 20]),
        placed("cond-jump", Some(3), [20, 40]),
    ]);
    assert_eq!(
        one.get(&21),
        Some(&(
            Some(Reg::from_bits(3)),
            vec![(When::NonZero, 10), (When::Zero, 20)]
        ))
    );
    // the same, on one register: `NonZero` twice
    let same = of(&[
        placed("cond-jump", Some(3), [10, 20]),
        placed("cond-jump", Some(3), [30, 20]),
    ]);
    assert!(same.get(&21).is_none());
    // the other ends of those pairs are still taken
    assert!(same.get(&11).is_some() && same.get(&31).is_some());
}

#[test]
fn a_landing_path_is_taken_only_from_br_0() {
    let j = (
        Some(Reg::from_bits(3)),
        vec![(When::NonZero, 10), (When::Zero, 20)],
    );
    let mut m = Mach::new(21, vec![Val::C(0); 32]);
    m.regs[3] = Val::T("x".to_string());
    let out = jumped(&m, &j).expect("from BR 0");
    let ends: Vec<(String, u32)> = out
        .iter()
        .map(|(c, r)| match (c, r) {
            (Cond::S(g), Replaced::Run(o)) => (g.clone(), o.pc),
            _ => panic!("a guarded run"),
        })
        .collect();
    assert_eq!(ends.len(), 2);
    assert!(ends[0].0.contains("not") && ends[0].1 == 10);
    assert!(!ends[1].0.contains("not") && ends[1].1 == 20);
    m.br = 1;
    assert!(jumped(&m, &j).is_none());
}
