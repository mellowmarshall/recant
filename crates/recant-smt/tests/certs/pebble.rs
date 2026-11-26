//! QF_BV forward-equivalence certificates (`recant_smt::pebble::forward_equiv`)
//! for Pass 2 hybrid `recant`-vs-`burn` pebbling (issues #26, #1, #12).
//!
//! Tier 1 verifies pure `QF_BV` certificate generation and query structure
//! without Z3; Tier 3 (`#[ignore = "needs Z3: scripts/smt/setup.sh"]`) proves
//! equivalence (`UNSAT`) on pebbled CRC `STEP`, `TWO`, `dot_product.rc`, and
//! `nested_locals.rc`, and refutes (`SAT` + concrete counterexample verified by
//! the R-MIR interpreter) mutated and unsound pebblings.

use crate::support::z3;
use recant_mir::interp::run;
use recant_mir::ir::{Dir, Expr, Instr, Module};
use recant_mir::lower::lower;
use recant_mir::wf;
use recant_opt::pebble::{PebbleCost, pebble};
use recant_smt::cert::{self, Claim, Outcome};
use recant_smt::model::Val;
use recant_smt::pebble::forward_equiv;
use std::sync::Arc;

const DOT_PRODUCT: &str = include_str!("../../../../spec/lang/examples/dot_product.rc");
const NESTED_LOCALS: &str = include_str!("../../../../spec/lang/examples/scoped/nested_locals.rc");

/// Lifted CRC-32 bit step (`crates/recant-opt/tests/opt/contract.rs`).
const STEP: &str = "vars crc byte out t0 t1 t2 t3 t4 t5 t6
proc main
begin(%0, %1, %2, %3, %4, %5, %6, %7, %8, %9)
  %10 := %3 ^= (%1 & 1)
  %11 := %4 ^= (%0 >> 1)
  %12 := %5 ^= (%0 & 1)
  %13 := %6 ^= (%12 ^ %10)
  %14 := %7 ^= (%11 ^ 3988292384)
  %15 := %8 ^= (%11 ^ (%13 * (%14 ^ %11)))
  %16 := %9 ^= ((%1 ^ 128) < (0 ^ 128))
  %17 := %2 ^= (%15 ^ %16)
  %18 := %16 ^= ((%1 ^ 128) < (0 ^ 128))
  %19 := %15 ^= (%11 ^ (%13 * (%14 ^ %11)))
  %20 := %14 ^= (%11 ^ 3988292384)
  %21 := %13 ^= (%12 ^ %10)
  %22 := %12 ^= (%0 & 1)
  %23 := %11 ^= (%0 >> 1)
  %24 := %10 ^= (%1 & 1)
  end(%0, %1, %17, %24, %23, %22, %21, %20, %19, %18)
";

/// Two chained CRC-32 bit steps (`crates/recant-opt/tests/opt/serial.rs`).
const TWO: &str = "vars crc out t u a
proc main
begin(%0, %1, %2, %3, %4)
  %5 := %4 += 5
  %6 := %2 ^= (%0 & 1)
  %7 := %3 ^= ((%0 >> 1) ^ ((0 - %6) & 3988292384))
  %8 := %6 ^= (%0 & 1)
  %9 := %8 ^= (%7 & 1)
  %10 := %1 ^= ((%7 >> 1) ^ ((0 - %9) & 3988292384))
  %11 := %9 ^= (%7 & 1)
  %12 := %11 ^= (%0 & 1)
  %13 := %7 ^= ((%0 >> 1) ^ ((0 - %12) & 3988292384))
  %14 := %12 ^= (%0 & 1)
  %15 := %5 += 1
  %16 := %14 ^= (%0 & 1)
  %17 := %10 ^= ((%0 >> 1) ^ ((0 - %16) & 3988292384))
  %18 := %16 ^= (%0 & 1)
  end(%0, %17, %18, %13, %15)
";

fn step_contract() -> Vec<u32> {
    let mut z = vec![u32::MAX; 10];
    z[0] = 0;
    z[1] = !0xff;
    z
}

fn two_contract() -> Vec<u32> {
    vec![0, u32::MAX, u32::MAX, u32::MAX, 0]
}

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
    let cases: Vec<(&str, Module, Vec<u32>, PebbleCost, usize)> = vec![
        (
            "crc-step",
            recant_mir::parse::parse(STEP).expect("STEP"),
            step_contract(),
            PebbleCost { op: 64, bit: 1 },
            7,
        ),
        (
            "two-crc",
            recant_mir::parse::parse(TWO).expect("TWO"),
            two_contract(),
            PebbleCost { op: 64, bit: 1 },
            4,
        ),
        (
            "dot-product",
            lowered(DOT_PRODUCT),
            vec![0, 0, 0, 0, 0, 0, u32::MAX, 0],
            PebbleCost::burn_ratio(2),
            1,
        ),
        (
            "nested-locals",
            lowered(NESTED_LOCALS),
            vec![0, 0, u32::MAX, 0, 0, 0],
            PebbleCost::burn_ratio(4),
            1,
        ),
    ];
    for (name, orig, zero, price, want_burns) in cases {
        let (peb, r) = pebble(&orig, &zero, &price);
        assert_eq!(r.burns, want_burns, "{name}: {r:?}");
        let (ca, cb) = (wf::check(&orig).expect("wf"), wf::check(&peb).expect("wf"));
        let cert = forward_equiv(&ca, &cb, &zero, name).expect("cert");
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
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn pebbled_crc_step_and_two_prove_forward_equiv_in_z3() {
    let solver = z3();
    for (name, src, zero, want_burns) in [
        ("crc-step", STEP, step_contract(), 7),
        ("two-crc", TWO, two_contract(), 4),
    ] {
        let orig = recant_mir::parse::parse(src).expect("parses");
        let (peb, r) = pebble(&orig, &zero, &PebbleCost { op: 64, bit: 1 });
        assert_eq!(r.burns, want_burns, "{name}: {r:?}");
        let (ca, cb) = (wf::check(&orig).expect("wf"), wf::check(&peb).expect("wf"));
        let cert = forward_equiv(&ca, &cb, &zero, name).expect("cert");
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
            vec![0, 0, 0, 0, 0, 0, u32::MAX, 0],
            PebbleCost::burn_ratio(2),
            1,
        ),
        (
            "nested-locals",
            NESTED_LOCALS,
            vec![0, 0, u32::MAX, 0, 0, 0],
            PebbleCost::burn_ratio(4),
            1,
        ),
    ] {
        let orig = lowered(src);
        let (peb, r) = pebble(&orig, &zero, &price);
        assert_eq!(r.burns, want_burns, "{name}: {r:?}");
        let (ca, cb) = (wf::check(&orig).expect("wf"), wf::check(&peb).expect("wf"));
        let cert = forward_equiv(&ca, &cb, &zero, name).expect("cert");
        let v = cert::prove(&solver, &cert).expect("decided");
        assert_eq!(v.outcome, Outcome::Proved, "{name}: {v:?}");
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn mutated_and_unsound_pebblings_are_refuted_by_z3_with_counterexamples() {
    let solver = z3();

    // 1. Flip 1 bit of the CRC polynomial literal in pebbled STEP -> SAT.
    let step_orig = recant_mir::parse::parse(STEP).expect("STEP");
    let step_zero = step_contract();
    let (step_peb, _) = pebble(&step_orig, &step_zero, &PebbleCost { op: 64, bit: 1 });
    let step_bad = flip_first_lit(&step_peb, 3_988_292_384);
    let (ca, cb) = (
        wf::check(&step_orig).unwrap(),
        wf::check(&step_bad).unwrap(),
    );
    let cert1 = forward_equiv(&ca, &cb, &step_zero, "step-bit-flip").expect("cert");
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
    let (dot_peb, r) = pebble(
        &dot_orig,
        &[0, 0, 0, 0, 0, 0, u32::MAX, 0],
        &PebbleCost::burn_ratio(2),
    );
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
