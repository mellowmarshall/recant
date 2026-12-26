//! Structural rewrite checks before and after costed extraction.

use crate::pebble_fixtures::lowered;
use recant_mir::interp::{self, State, Stop};
use recant_mir::ir::{BinOp, Dir, Expr, Instr, Lane, Link, Module, Value, WideOp};
use recant_mir::{invert, park, wf};
use recant_opt::inline_opt::{MAX_INLINE_BODY_LEN, MAX_INLINE_EXPANSION_INSTRS, inline_leaves};
use recant_opt::swap_cancel::swap_cancel;
use recant_opt::target_opt::{
    TargetArch, TargetOptConfig, TargetOptError, optimize_for_target, optimize_for_target_extended,
};
use std::sync::Arc;

fn program(body: &str) -> Module {
    lowered(&format!("x y z t procedure main {body}"))
}

fn parity(a: &Module, b: &Module, words: &[u32], stop: Option<Stop>) {
    let a = wf::check(a).unwrap();
    let b = wf::check(b).unwrap();
    let start = State::flat(a.module().vars.len(), words).unwrap();
    let mut state = start.clone();
    for dir in [Dir::Forward, Dir::Backward] {
        let run = |c: &wf::Checked| interp::run_traced_bounded(c, dir, 10_000, state.clone(), 0);
        let (x, y) = (run(&a), run(&b));
        assert_eq!(x.result, y.result);
        assert_eq!(x.store_at_stop, y.store_at_stop);
        if let Some(reason) = stop {
            assert_eq!(x.result, Err(reason));
            assert!(x.store_at_stop.is_some());
        } else {
            state = x.result.unwrap();
        }
    }
    assert_eq!(state, start);
}

#[test]
fn commuting_pairs_cancel_across_disjoint_work() {
    for (a, b) in [
        ("x ^= (y + 7) * y", "x ^= (y + 7) * y"),
        ("x += y", "x -= y"),
        ("x -= y", "x += y"),
        ("x rotl= y", "x rotr= y"),
        ("x rotr= y", "x rotl= y"),
        ("x rotl= 31", "x rotl= 33"),
        ("x rotr= 47", "x rotr= 17"),
        ("x rotl= 1", "x rotr= 33"),
        ("x <=> y", "x <=> y"),
        ("x <=> y", "y <=> x"),
    ] {
        let m = program(&format!("{a}; z += t; {b}; t ^= x + y"));
        let (out, edits) = swap_cancel(&m);
        assert_eq!(edits, 1, "{a} and {b}");
        assert_eq!(out.main.blocks[0].body.len(), 2);
        parity(&m, &out, &[0x12345678, u32::MAX, 17, 8], None);
    }
}

#[test]
fn cancellation_restores_nested_histories_and_rewrites_fork_condition() {
    let m = program("x += y; y ^= x; y ^= x; x -= y; if x then t += y else t -= 7 fi x");
    let (out, edits) = swap_cancel(&m);
    assert_eq!(edits, 2);
    let b = &out.main.blocks[0];
    assert!(b.body.is_empty());
    let Link::Fork(f) = &b.tail else { panic!() };
    assert_eq!(f.cond, Expr::Val(b.head.values().at(0)));
    assert_eq!(&f.values, b.head.values());
    for x in [0, 1, u32::MAX] {
        parity(&m, &out, &[x, 3, 4, 5], None);
    }
}

#[test]
fn crossing_preserves_final_names_and_downstream_reads() {
    let m = program("x ^= y; z += t; y ^= x; t ^= z; x ^= y; z ^= x; t += y");
    let (out, edits) = swap_cancel(&m);
    let b = &out.main.blocks[0];
    assert_eq!(edits, 1);
    assert_eq!(b.body.len(), 5);
    assert!(matches!(
        b.body[2],
        Instr::Swap {
            src: (Value(0), Value(1)),
            ..
        }
    ));
    assert_eq!(&b.body[3..], &m.main.blocks[0].body[5..]);
    assert_eq!(b.tail, m.main.blocks[0].tail);
    parity(&m, &out, &[7, 22, u32::MAX, 64], None);
    let m = program("x <=> y; x ^= y; y ^= x; x ^= y");
    let (out, edits) = swap_cancel(&m);
    assert_eq!(edits, 2);
    assert!(out.main.blocks[0].body.is_empty());
    parity(&m, &out, &[3, 4, 1, 0], None);
}

#[test]
fn crossing_and_pairs_reject_intervening_access_and_barriers() {
    for body in [
        "x += y; z ^= x; x -= y",
        "x += y; z ^= y; x -= y",
        "x += y; y ^= 1; x -= y",
        "x <=> y; z ^= y; y <=> x",
        "x ^= y; z ^= y; y ^= x; x ^= y",
        "x ^= y; z ^= x; y ^= x; x ^= y",
        "x ^= y; y ^= x; z ^= y; x ^= y",
        "x ^= y; y ^= x; z ^= x; x ^= y",
        "x ^= y; y ^= z; x ^= y",
        "x ^= y; y ^= x; x ^= t",
        "x ^= y; y ^= x; x ^= y + 1",
        "x rotl= 8; x rotr= 7",
        "x rotr= 12; x rotr= 19",
    ] {
        let m = program(body);
        assert_eq!(swap_cancel(&m), (m, 0), "{body}");
    }
    for barrier in [
        "z <=> m[0]",
        "call p",
        "uncall p",
        "park z; wake z",
        "burn z",
        "z += 5 / t",
    ] {
        for body in [
            format!("x += y; {barrier}; x -= y"),
            format!("x ^= y; {barrier}; y ^= x; x ^= y"),
        ] {
            let m = lowered(&format!("x y z t procedure p t += 1 procedure main {body}"));
            assert_eq!(swap_cancel(&m), (m, 0), "{body}");
        }
    }
}

#[test]
fn parked_reads_writes_and_calls_retain_their_stop() {
    for body in [
        "x ^= 0; x ^= 0",
        "x += 9; x -= 9",
        "y ^= x; y ^= x",
        "y ^= x; x ^= y; y ^= x",
        "x <=> y; y <=> x",
        "call p; uncall p",
    ] {
        let m = lowered(&format!(
            "x y procedure p y += x procedure main park x; {body}; wake x"
        ));
        let (out, edits) = swap_cancel(&m);
        assert_eq!(edits, 0);
        assert_eq!(out, m);
        assert_eq!(inline_leaves(&m), (m.clone(), 0));
        parity(&m, &out, &[19, 45], Some(Stop::Parked));
        assert_eq!(
            optimize_for_target_extended(&m, TargetArch::OpticalMzi, &TargetOptConfig::default()),
            Err(TargetOptError::ParkConflict)
        );
    }
}

#[test]
fn partial_operands_retain_assertions_and_parked_state() {
    for op in [BinOp::Div, BinOp::Rem, BinOp::SDiv, BinOp::SRem] {
        let mut m = program("park t; x += y; x -= y; wake t");
        for i in &mut Arc::make_mut(&mut m.main.blocks[0]).body[1..3] {
            let Instr::Update { e, .. } = i else { panic!() };
            *e = Expr::Not(Box::new(Expr::Bin(
                op,
                Box::new(Expr::Lit(3)),
                Box::new(e.clone()),
            )));
        }
        let (out, edits) = swap_cancel(&m);
        assert_eq!(edits, 0);
        assert_eq!(out, m);
        parity(&m, &out, &[1, 0, 3, 4], Some(Stop::Assert));
        parity(&m, &out, &[1, 5, 3, 4], None);
    }
    let mut m = program("x ^= y; x ^= y");
    for i in &mut Arc::make_mut(&mut m.main.blocks[0]).body {
        let Instr::Update { e, .. } = i else { panic!() };
        *e = Expr::Wide(
            Lane {
                op: WideOp::Div,
                hi: false,
            },
            Box::new([Expr::Lit(2), Expr::Lit(0), e.clone(), Expr::Lit(0)]),
        );
    }
    assert_eq!(swap_cancel(&m), (m.clone(), 0));
    parity(&m, &swap_cancel(&m).0, &[7, 0, 0, 4], Some(Stop::Assert));
}

#[test]
fn forward_and_inverse_leaf_thread_the_whole_tuple() {
    for call in ["call", "uncall"] {
        let m = lowered(&format!(
            "x y z t procedure step x += y; x <=> z; y rotl= 3; z ^= y + t
             procedure main y += 3; {call} step; if x then t ^= y else z ^= y fi x"
        ));
        let (out, sites) = inline_leaves(&m);
        assert_eq!(sites, 1);
        assert!(
            out.main
                .blocks
                .iter()
                .flat_map(|b| &b.body)
                .all(|i| !matches!(i, Instr::Call { .. }))
        );
        parity(&m, &out, &[0x80000000, 12, 0, 5], None);
        parity(&m, &out, &[3, u32::MAX, 55, 0], None);
    }
}

#[test]
fn leaf_memory_flags_and_traps_stay_in_order() {
    let m = lowered(
        "x y z procedure leaf park z; x <=> m[0]; x += 1 / y; x <=> m[0]; wake z
        procedure main call leaf; uncall leaf",
    );
    let (out, sites) = inline_leaves(&m);
    assert_eq!(sites, 2);
    park::check(&wf::check(&out).unwrap()).unwrap();
    parity(&m, &out, &[3, 7, 9, 1], None);
    parity(&m, &out, &[3, 0, 9, 1], Some(Stop::Assert));
    parity(&m, &out, &[3, 7, 9], Some(Stop::Mem));
}

#[test]
fn boundary_pairs_disappear_only_after_expansion() {
    let m = lowered(
        "x y z t procedure step x += y; y ^= x; x <=> y
        procedure main park t; call step; z += 7; uncall step; wake t",
    );
    assert_eq!(swap_cancel(&m), (m.clone(), 0));
    let (expanded, sites) = inline_leaves(&m);
    let (collapsed, edits) = swap_cancel(&expanded);
    assert_eq!((sites, edits), (2, 3));
    for target in TargetArch::ALL {
        let cfg = TargetOptConfig::default();
        let (out, metrics) = optimize_for_target_extended(&m, target, &cfg).unwrap();
        assert_eq!(out.main.blocks[0].body.len(), 3);
        let (expected, extra) = optimize_for_target(&collapsed, target, &cfg).unwrap();
        assert_eq!(out, expected);
        assert_eq!(
            metrics.rewrites_applied,
            sites + edits + extra.rewrites_applied
        );
        assert!(metrics.optimized_cost < metrics.baseline_cost);
        assert_eq!(
            metrics.baseline_cost,
            optimize_for_target(&m, target, &cfg)
                .unwrap()
                .1
                .baseline_cost
        );
        parity(&m, &out, &[72, 84, 34, 71], None);
    }
}

#[test]
fn expansion_budget_and_body_length_are_hard_limits() {
    let repeated = |n, s| vec![s; n].join("; ");
    let leaf = repeated(MAX_INLINE_BODY_LEN, "x += y");
    let copies = MAX_INLINE_EXPANSION_INSTRS / MAX_INLINE_BODY_LEN;
    let sites = repeated(copies + 3, "call f");
    let m = lowered(&format!("x y procedure f {leaf} procedure main {sites}"));
    let (out, count) = inline_leaves(&m);
    assert_eq!(count, copies);
    assert_eq!(
        out.main.blocks[0].body.len(),
        MAX_INLINE_EXPANSION_INSTRS + 3
    );
    assert_eq!(inline_leaves(&m).0, out);
    parity(&m, &out, &[u32::MAX, 83], None);
    let too_big = lowered(&format!(
        "x y procedure f {leaf}; y += x procedure main call f"
    ));
    assert_eq!(inline_leaves(&too_big), (too_big, 0));
}

#[test]
fn recursion_horizons_and_branches_are_ineligible() {
    for definitions in [
        "procedure f call f",
        "procedure f call g procedure g call f",
        "procedure f if y then x += 1 else x += 2 fi y",
        "procedure f burn y",
        "procedure f out_commit x",
    ] {
        let m = lowered(&format!("x y {definitions} procedure main call f"));
        wf::check(&m).unwrap();
        assert_eq!(inline_leaves(&m), (m.clone(), 0));
        let mut inverse = m.clone();
        inverse.procs[0] = invert::proc(&m.procs[0]);
        assert_eq!(inline_leaves(&inverse), (inverse, 0));
    }
}

#[test]
fn checked_fresh_names_cannot_wrap() {
    let m = recant_mir::parse::parse(
        "vars x y\nproc step\nbegin(%0, %1)\n %2 := %0 += %1\n end(%2, %1)\n
         proc main\nbegin(%0, %1)\n (%4294967295, %3) := call step(%0, %1)\n end(%4294967295, %3)\n",
    ).unwrap();
    wf::check(&m).unwrap();
    assert_eq!(inline_leaves(&m), (m, 0));
}

#[test]
fn noncanonical_tuples_and_invalid_input_are_left_alone() {
    let mut m = lowered("x y procedure f x += y procedure main call f; uncall f");
    let b = Arc::make_mut(&mut m.main.blocks[0]);
    let Instr::Call { args, .. } = &mut b.body[0] else {
        panic!()
    };
    args.edit(|v| v.reverse());
    wf::check(&m).unwrap();
    assert_eq!(inline_leaves(&m), (m.clone(), 0));
    m.vars.pop();
    assert!(wf::check(&m).is_err());
    assert_eq!(inline_leaves(&m), (m.clone(), 0));
    assert_eq!(swap_cancel(&m), (m.clone(), 0));
    assert_eq!(
        optimize_for_target_extended(&m, TargetArch::PisaT, &TargetOptConfig::default()),
        Err(TargetOptError::InvalidInput)
    );
}

#[test]
fn expansion_is_single_pass_and_unprofitable_copies_are_rejected() {
    let m = lowered(
        "x y procedure leaf x += y; y ^= x; x += y
        procedure wrapper call leaf procedure main call wrapper",
    );
    let (out, sites) = inline_leaves(&m);
    assert_eq!(sites, 1);
    assert_eq!(out.main, m.main);
    parity(&m, &out, &[7, 8], None);
    let target = TargetArch::OpticalMzi;
    let cfg = TargetOptConfig::default();
    assert_eq!(
        optimize_for_target_extended(&m, target, &cfg),
        optimize_for_target(&m, target, &cfg)
    );
}

#[test]
fn table_summaries_cannot_silently_lose_live_requirements() {
    let m = lowered("x y z procedure step x += y; x -= y procedure main park z; call step; wake z");
    assert_eq!(swap_cancel(&m), (m.clone(), 0));
    let (expanded, sites) = inline_leaves(&m);
    assert_eq!(sites, 1);
    assert_eq!(
        park::summaries(&wf::check(&m).unwrap()),
        park::summaries(&wf::check(&expanded).unwrap())
    );
    parity(&m, &expanded, &[14, 3, 99], None);
}
