//! QF_BV forward-equivalence certificates (`recant_smt::pebble::forward_equiv`)
//! for Pass 2 hybrid `recant`-vs-`burn` pebbling (issues #26, #1, #12).
//!
//! Tier 1 verifies pure `QF_BV` certificate generation and query structure
//! without Z3; Tier 3 (`#[ignore = "needs Z3: scripts/smt/setup.sh"]`) proves
//! equivalence (`UNSAT`) on pebbled CRC `step`, `two`, `dot_product.rc`, and
//! `nested_locals.rc`, and refutes (`SAT` + concrete counterexample verified by
//! the R-MIR interpreter) mutated and unsound pebblings.

#[path = "../../../recant-opt/tests/support/pebble_fixtures.rs"]
mod pebble_fixtures;

use crate::support::z3;
use pebble_fixtures::{
    DOT_PRODUCT, DOT_PRODUCT_ZERO, NESTED_LOCALS, NESTED_LOCALS_ZERO, STEP_ZERO, TWO_ZERO, step,
    two,
};
use recant_lift_kernels::crc32::POLY;
use recant_mir::interp::run;
use recant_mir::ir::{Dir, Expr, Instr, Module};
use recant_mir::lower::lower;
use recant_mir::wf;
use recant_opt::pebble::{PebbleCost, pebble};
use recant_smt::cert::{self, Claim, Outcome};
use recant_smt::model::Val;
use recant_smt::pebble::forward_equiv;
use recant_smt::rmir::EncodeError;
use std::sync::Arc;

fn lowered(src: &str) -> Module {
    lower(&recant_syntax::parse(src).expect("parses")).expect("lowers")
}

fn balanced_parens(s: &str) -> bool {
    let mut depth = 0i64;
    for line in s.lines() {
        if line.trim_start().starts_with(';') {
            continue;
        }
        for ch in line.chars() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth < 0 {
                        return false;
                    }
                }
                _ => {}
            }
        }
    }
    depth == 0
}

fn cex_words(cex: &[(String, Val)], n: usize) -> Vec<u32> {
    (0..n)
        .map(|i| {
            let key = format!("x{i}");
            let (_, val) = cex.iter().find(|(k, _)| k == &key).expect("x_i in cex");
            match val {
                Val::Bv(v) => *v as u32,
                other => panic!("expected Bv for {key}, got {other:?}"),
            }
        })
        .collect()
}

fn flip_first_lit(m: &Module, target: u32) -> Module {
    fn flip(e: &mut Expr, target: u32) -> bool {
        match e {
            Expr::Lit(k) if *k == target => {
                *k ^= 1;
                true
            }
            Expr::Bin(_, a, b) => flip(a, target) || flip(b, target),
            Expr::Not(a) | Expr::Shift(_, a, _) => flip(a, target),
            _ => false,
        }
    }
    let mut out = m.clone();
    for b in out.main.blocks.iter_mut().map(Arc::make_mut) {
        for i in &mut b.body {
            if let Instr::Update { e, .. } = i
                && flip(e, target)
            {
                return out;
            }
        }
    }
    panic!("literal {target} not found in main");
}

#[test]
fn pebble_certificates_generate_balanced_qf_bv_queries_for_all_four_kernels() {
    let step_src = step(POLY);
    let two_src = two(POLY, POLY);
    let cases: [(&str, Module, &[u32], PebbleCost, usize); 4] = [
        (
            "crc-step",
            recant_mir::parse::parse(&step_src).expect("step"),
            &STEP_ZERO,
            PebbleCost { op: 64, bit: 1 },
            7,
        ),
        (
            "two-crc",
            recant_mir::parse::parse(&two_src).expect("two"),
            &TWO_ZERO,
            PebbleCost { op: 64, bit: 1 },
            4,
        ),
        (
            "dot-product",
            lowered(DOT_PRODUCT),
            &DOT_PRODUCT_ZERO,
            PebbleCost::burn_ratio(2),
            1,
        ),
        (
            "nested-locals",
            lowered(NESTED_LOCALS),
            &NESTED_LOCALS_ZERO,
            PebbleCost::burn_ratio(4),
            1,
        ),
    ];
    for (name, orig, zero, price, want_burns) in cases {
        let (peb, r) = pebble(&orig, zero, &price);
        assert_eq!(r.burns, want_burns, "{name}: {r:?}");
        let (ca, cb) = (wf::check(&orig).expect("wf"), wf::check(&peb).expect("wf"));
        let cert = forward_equiv(&ca, &cb, zero, name).expect("cert");
        assert_eq!(cert.claim, Claim::Pebble, "{name}");
        assert!(cert.query.starts_with("(set-logic QF_BV)\n"), "{name}");
        assert!(!cert.query.contains("QF_ABV"), "{name}");
        assert_eq!(cert.query.matches("(check-sat)\n").count(), 2, "{name}");
        assert!(balanced_parens(&cert.query), "{name}: unbalanced parens");
        assert!(cert.query.contains(":named orig_can_end"), "{name}");
        assert!(cert.query.contains(":named pebble_differs"), "{name}");
    }
}

#[test]
fn pebble_certificate_refuses_recursive_callees_cleanly() {
    // 1. Direct recursion (`spec/lang/examples/fibonacci.rc`).
    const FIBONACCI: &str = include_str!("../../../../spec/lang/examples/fibonacci.rc");
    let fib_mod = lowered(FIBONACCI);
    let fib = wf::check(&fib_mod).expect("wf");
    let err = forward_equiv(&fib, &fib, &[u32::MAX, u32::MAX, 0], "fib-recursive")
        .expect_err("direct recursion must be refused");
    assert!(
        matches!(err, EncodeError::Recursion { ref proc } if proc == "fib"),
        "expected Recursion(fib), got {err:?}"
    );

    // 2. Mutual recursion (`a` -> `b` -> `a`) reached from `main`.
    let mutual = lowered(
        "n acc out
         procedure a
           if n == 0 then
             acc += 1
           else
             n -= 1;
             call b;
             n += 1
           fi n == 0
         procedure b
           call a
         procedure main
           call a;
           out ^= acc;
           uncall a",
    );
    let cm = wf::check(&mutual).expect("wf");
    let err = forward_equiv(&cm, &cm, &[0, u32::MAX, 0], "mutual-recursive")
        .expect_err("mutual recursion must be refused");
    assert!(
        matches!(err, EncodeError::Recursion { ref proc } if proc == "a"),
        "expected Recursion(a), got {err:?}"
    );

    // 3. Recursion present only on the `pebbled` side.
    let straight_mod = lowered(
        "n acc out
         procedure main
           out ^= n",
    );
    let straight = wf::check(&straight_mod).expect("wf");
    let err = forward_equiv(&straight, &cm, &[0, u32::MAX, 0], "pebbled-recursive")
        .expect_err("recursion in pebbled module must be refused");
    assert!(
        matches!(err, EncodeError::Recursion { ref proc } if proc == "a"),
        "expected Recursion(a), got {err:?}"
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn pebbled_crc_step_and_two_prove_forward_equiv_in_z3() {
    let solver = z3();
    let step_src = step(POLY);
    let two_src = two(POLY, POLY);
    for (name, src, zero, want_burns) in [
        ("crc-step", step_src.as_str(), &STEP_ZERO[..], 7),
        ("two-crc", two_src.as_str(), &TWO_ZERO[..], 4),
    ] {
        let orig = recant_mir::parse::parse(src).expect("parses");
        let (peb, r) = pebble(&orig, zero, &PebbleCost { op: 64, bit: 1 });
        assert_eq!(r.burns, want_burns, "{name}: {r:?}");
        let (ca, cb) = (wf::check(&orig).expect("wf"), wf::check(&peb).expect("wf"));
        let cert = forward_equiv(&ca, &cb, zero, name).expect("cert");
        let v = cert::prove(&solver, &cert).expect("decided");
        assert_eq!(v.outcome, Outcome::Proved, "{name}: {v:?}");
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn pebbled_dot_product_and_nested_locals_prove_forward_equiv_in_z3() {
    let solver = z3();
    for (name, src, zero, price, want_burns) in [
        (
            "dot-product",
            DOT_PRODUCT,
            &DOT_PRODUCT_ZERO[..],
            PebbleCost::burn_ratio(2),
            1,
        ),
        (
            "nested-locals",
            NESTED_LOCALS,
            &NESTED_LOCALS_ZERO[..],
            PebbleCost::burn_ratio(4),
            1,
        ),
    ] {
        let orig = lowered(src);
        let (peb, r) = pebble(&orig, zero, &price);
        assert_eq!(r.burns, want_burns, "{name}: {r:?}");
        let (ca, cb) = (wf::check(&orig).expect("wf"), wf::check(&peb).expect("wf"));
        let cert = forward_equiv(&ca, &cb, zero, name).expect("cert");
        let v = cert::prove(&solver, &cert).expect("decided");
        assert_eq!(v.outcome, Outcome::Proved, "{name}: {v:?}");
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn mutated_and_unsound_pebblings_are_refuted_by_z3_with_counterexamples() {
    let solver = z3();

    // 1. Flip 1 bit of the CRC polynomial literal in pebbled `step` -> SAT.
    let step_orig = recant_mir::parse::parse(&step(POLY)).expect("step");
    let (step_peb, _) = pebble(&step_orig, &STEP_ZERO, &PebbleCost { op: 64, bit: 1 });
    let step_bad = flip_first_lit(&step_peb, POLY);
    let (ca, cb) = (
        wf::check(&step_orig).unwrap(),
        wf::check(&step_bad).unwrap(),
    );
    let cert1 = forward_equiv(&ca, &cb, &STEP_ZERO, "step-bit-flip").expect("cert");
    let v1 = cert::prove(&solver, &cert1).expect("decided");
    let Outcome::Refuted(cex1) = v1.outcome else {
        panic!("expected Refuted for 1-bit flip, got {:?}", v1.outcome);
    };
    let st1 = cex_words(&cex1, step_orig.vars.len());
    assert_ne!(
        run(&ca, Dir::Forward, 4, 4, &st1),
        run(&cb, Dir::Forward, 4, 4, &st1),
        "interpreter confirms 1-bit flip counterexample {st1:?}"
    );

    // 2. Unsoundly replace `uncall dirty` (mutates live `x` + clean `acc`)
    // with `burn acc` alone -> SAT (`x` remains mutated).
    let dirty_orig = lowered(
        "x acc z
         procedure dirty
           x += 1;
           acc += x
         procedure main
           call dirty;
           z ^= acc;
           uncall dirty",
    );
    let dirty_bad = lowered(
        "x acc z
         procedure dirty
           x += 1;
           acc += x
         procedure main
           call dirty;
           z ^= acc;
           burn acc",
    );
    let dirty_zero = [0, u32::MAX, 0];
    let (da, db) = (
        wf::check(&dirty_orig).unwrap(),
        wf::check(&dirty_bad).unwrap(),
    );
    let cert2 = forward_equiv(&da, &db, &dirty_zero, "dirty-drop-restore").expect("cert");
    let v2 = cert::prove(&solver, &cert2).expect("decided");
    let Outcome::Refuted(cex2) = v2.outcome else {
        panic!(
            "expected Refuted for dropped restoration, got {:?}",
            v2.outcome
        );
    };
    let st2 = cex_words(&cex2, dirty_orig.vars.len());
    assert_ne!(
        run(&da, Dir::Forward, 4, 4, &st2),
        run(&db, Dir::Forward, 4, 4, &st2),
        "interpreter confirms dropped-restoration counterexample {st2:?}"
    );

    // 3. Pebbled dot_product checked WITHOUT x6 == 0 in contract -> SAT.
    let dot_orig = lowered(DOT_PRODUCT);
    let (dot_peb, r) = pebble(&dot_orig, &DOT_PRODUCT_ZERO, &PebbleCost::burn_ratio(2));
    assert_eq!(r.burns, 1);
    let (oa, ob) = (wf::check(&dot_orig).unwrap(), wf::check(&dot_peb).unwrap());
    let cert3 = forward_equiv(&oa, &ob, &[], "dot-missing-contract").expect("cert");
    let v3 = cert::prove(&solver, &cert3).expect("decided");
    let Outcome::Refuted(cex3) = v3.outcome else {
        panic!("expected Refuted without contract, got {:?}", v3.outcome);
    };
    let st3 = cex_words(&cex3, dot_orig.vars.len());
    assert_ne!(st3[6], 0, "counterexample must have non-zero x6: {st3:?}");
    assert_ne!(
        run(&oa, Dir::Forward, 4, 4, &st3),
        run(&ob, Dir::Forward, 4, 4, &st3),
        "interpreter confirms missing-contract counterexample {st3:?}"
    );
}
