//! The guards of [`super::effect`] that no compiled program reaches with a
//! value they refuse (#183 review): a head's condition span needs the
//! condition's own term in the register, and an update that reads its own
//! home is not undone as its effect; and (#231) no span runs from a
//! machine that does not meet its start, which the argument of
//! [`crate::sim_back`] needs. Backward (#375), a span is undone from a
//! machine whose terms do not show that it meets the span's end (a merged
//! path's term in the condition register or a temporary) only under the
//! `Bool` that it does, and the path is `NOWHERE` (no backward claim
//! allows it) where it does not. No compiled program reaches that
//! `NOWHERE` (a backward path retraces a forward run, which met the span's
//! end, by R-STEP), so these tests pin it.

use super::{NOWHERE, Place, effect};
use crate::backend_struct::{Effect, Span};
use crate::pisa::Mach;
use crate::pisa_hook::Replaced;
use crate::pisa_word::{Cond, Val, Words};
use crate::rmir_word::Known;
use crate::smtlib::{Script, eq, lit, not};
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
    match outcomes(m, effect_, dir)?.into_iter().next() {
        Some((_, Replaced::Run(out))) => Some(out),
        _ => None,
    }
}

/// The outcomes `effect` gives, if any.
fn outcomes(m: &Mach, effect_: Effect, dir: Dir) -> Option<Vec<(Cond, Replaced)>> {
    let mut s = Script::new();
    let mut w = Words::new(&mut s);
    let sp = Span {
        end: 9,
        effect: effect_,
        stops: Default::default(),
    };
    let homes = [Home::Reg(Reg::from_bits(1))];
    effect(
        &mut w,
        &mut Known::default(),
        place(&homes),
        m,
        (4, &sp),
        dir,
    )
}

/// Backward, `m`'s span is undone only under `ok`, to a machine whose
/// register `r` is `want`; else the path arrives nowhere.
fn undone_only_if(m: &Mach, e: Effect, ok: &str, (r, want): (usize, Val)) {
    let outs = outcomes(m, e, Dir::Backward).expect("undone under a guard");
    match &outs[..] {
        [
            (Cond::S(g), Replaced::Run(out)),
            (Cond::S(h), Replaced::Note(n)),
        ] => {
            assert_eq!((g.as_str(), h.clone(), *n), (ok, not(ok), NOWHERE));
            assert_eq!(out.regs[r], want);
        }
        _ => panic!("not guarded: {} outcomes", outs.len()),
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
    // backward, a tail's span is undone from another term only where it
    // is the condition's word
    let ok = eq("b", "a");
    undone_only_if(
        &other,
        Effect::Cond(cond.clone(), true),
        &ok,
        (5, Val::C(0)),
    );
    // and a head's (back to the word) only where the register is 0
    let ok = eq("b", &lit(32, 0));
    let head = (5, Val::T("a".to_string()));
    undone_only_if(&other, Effect::Cond(cond, false), &ok, head);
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
    let three = Effect::Update(UpdateOp::Add, 0, Expr::Lit(3));
    let swap = Effect::Swap(0, 0);
    for e in [three, swap] {
        for dir in [Dir::Forward, Dir::Backward] {
            assert!(run(&machine(Val::C(0)), e.clone(), dir).is_some());
            // BR is not 0
            let mut m = machine(Val::C(0));
            m.br = 1;
            assert!(run(&m, e.clone(), dir).is_none(), "{dir:?}: BR");
        }
        // a register that is not a home, r30 or r31 holds a word: not run
        // forward; undone only where it is 0, and then to 0
        let mut m = machine(Val::C(0));
        m.regs[7] = Val::T("t".to_string());
        assert!(run(&m, e.clone(), Dir::Forward).is_none(), "r7");
        undone_only_if(&m, e, &eq("t", &lit(32, 0)), (7, Val::C(0)));
    }
}
