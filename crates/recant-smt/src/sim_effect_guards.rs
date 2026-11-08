//! The guards of [`super::effect`] that no compiled program reaches with a
//! value they refuse (#183 review): a head's condition span needs the
//! condition's own term in the register, and an update that reads its own
//! home is not undone as its effect; and (#231) no span runs or is undone
//! from a machine that does not meet its start (backward, its end), which
//! the argument of [`crate::sim_back`] needs.

use super::{Place, effect};
use crate::backend_struct::{Effect, Span};
use crate::pisa::Mach;
use crate::pisa_hook::Replaced;
use crate::pisa_word::{Val, Words};
use crate::rmir_word::Known;
use crate::smtlib::Script;
use recant_backend::regs::Home;
use recant_emu::isa::Reg;
use recant_mir::ir::{Dir, Expr, UpdateOp, Value};

fn place(homes: &[Home]) -> Place<'_> {
    Place {
        homes,
        frame: 0,
        cond: 5,
        flags: false,
    }
}

/// The machine `effect` gives, if any.
fn run(m: &Mach, effect_: Effect, dir: Dir) -> Option<Mach> {
    let mut s = Script::new();
    let mut w = Words::new(&mut s);
    let sp = Span {
        end: 9,
        effect: effect_,
        stops: Default::default(),
    };
    let homes = [Home::Reg(Reg::from_bits(1))];
    match effect(
        &mut w,
        &mut Known::default(),
        place(&homes),
        m,
        (4, &sp),
        dir,
    ) {
        Some(outs) => match outs.into_iter().next() {
            Some((_, Replaced::Run(out))) => Some(out),
            _ => None,
        },
        None => None,
    }
}

fn machine(c: Val) -> Mach {
    let mut m = Mach::new(4, vec![Val::C(0); 32]);
    m.regs[1] = Val::T("a".to_string());
    m.regs[5] = c;
    m
}

#[test]
fn a_head_clears_only_the_condition_s_own_term() {
    let cond = Expr::Val(Value(0));
    let tail = run(
        &machine(Val::C(0)),
        Effect::Cond(cond.clone(), true),
        Dir::Forward,
    )
    .expect("a tail from 0 runs");
    assert_ne!(tail.regs[5], Val::C(0));
    let head = run(&tail, Effect::Cond(cond.clone(), false), Dir::Forward)
        .expect("a head with the condition's term runs");
    assert_eq!(head.regs[5], Val::C(0));
    let other = machine(Val::T("b".to_string()));
    assert!(run(&other, Effect::Cond(cond.clone(), false), Dir::Forward).is_none());
    // backward, a tail's span is undone only from the condition's term
    assert!(run(&other, Effect::Cond(cond, true), Dir::Backward).is_none());
}

#[test]
fn an_update_that_reads_its_own_home_is_not_undone() {
    let own = Effect::Update(UpdateOp::Add, 0, Expr::Val(Value(0)));
    assert!(run(&machine(Val::C(0)), own.clone(), Dir::Forward).is_some());
    assert!(run(&machine(Val::C(0)), own, Dir::Backward).is_none());
    let lit = Effect::Update(UpdateOp::Add, 0, Expr::Lit(3));
    assert!(run(&machine(Val::C(0)), lit, Dir::Backward).is_some());
}

#[test]
fn a_span_is_not_run_or_undone_from_a_machine_that_is_not_clean() {
    let lit = Effect::Update(UpdateOp::Add, 0, Expr::Lit(3));
    let swap = Effect::Swap(0, 0);
    for e in [lit, swap] {
        for dir in [Dir::Forward, Dir::Backward] {
            assert!(run(&machine(Val::C(0)), e.clone(), dir).is_some());
            // a register that is not a home, r30 or r31 holds a word
            let mut m = machine(Val::C(0));
            m.regs[7] = Val::T("t".to_string());
            assert!(run(&m, e.clone(), dir).is_none(), "{dir:?}: r7");
            // BR is not 0
            let mut m = machine(Val::C(0));
            m.br = 1;
            assert!(run(&m, e.clone(), dir).is_none(), "{dir:?}: BR");
        }
    }
}
