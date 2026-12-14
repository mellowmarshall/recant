//! QF_BV forward-equivalence certificates (`recant_smt::pebble::forward_equiv`)
//! for Pass 2 hybrid `recant`-vs-`burn` pebbling (issues #26, #1, #12).
//!
//! Tier 1 verifies pure `QF_BV` certificate generation and query structure
//! without Z3; Tier 3 (`#[ignore = "needs Z3: scripts/smt/setup.sh"]`) proves
//! equivalence (`UNSAT`) on pebbled CRC `step`, `two`, `dot_product.rc`, and
//! `nested_locals.rc`, and refutes (`SAT` + concrete counterexample verified by
//! the R-MIR interpreter) mutated and unsound pebblings.

#[path = "../../../recant-opt/tests/support/pebble_fixtures.rs"]
pub(crate) mod pebble_fixtures;

use crate::support::z3;
use pebble_fixtures::{
    ARX_HASH, DOT_PRODUCT, DOT_PRODUCT_ZERO, MULTI_CALL_PARK, MULTI_CALL_PARK_ZERO, NESTED_LOCALS,
    NESTED_LOCALS_ZERO, STEP_ZERO, TWO_ZERO, lowered, step, two,
};
use recant_lift_kernels::crc32::POLY;
use recant_mir::interp::{State, Stop, run, run_state};
use recant_mir::ir::{Dir, Expr, Instr, Module};
use recant_mir::{park, wf};
use recant_opt::park_opt::ParkPrice;
use recant_opt::pebble::{PebbleCost, PebblePark, pebble, pebble_with_park};
use recant_smt::cert::{self, Certificate, Claim, Outcome};
use recant_smt::model::Val;
use recant_smt::pebble::forward_equiv;
use recant_smt::rmir::EncodeError;
use std::sync::Arc;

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
            PebbleCost {
                op: 64,
                bit: 1,
                ..PebbleCost::default()
            },
            7,
        ),
        (
            "two-crc",
            recant_mir::parse::parse(&two_src).expect("two"),
            &TWO_ZERO,
            PebbleCost {
                op: 64,
                bit: 1,
                ..PebbleCost::default()
            },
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
        let (peb, r) = pebble(
            &orig,
            zero,
            &PebbleCost {
                op: 64,
                bit: 1,
                ..PebbleCost::default()
            },
        );
        assert_eq!(r.burns, want_burns, "{name}: {r:?}");
        let (ca, cb) = (wf::check(&orig).expect("wf"), wf::check(&peb).expect("wf"));
        let cert = forward_equiv(&ca, &cb, zero, name).expect("cert");
        let v = cert::prove(&solver, &cert).expect("decided");
        assert_eq!(v.outcome, Outcome::Proved, "{name}: {v:?}");
    }
}

const MEMORY_SWAP: &str = "x0 x1 x2 h out
     array a[4]
     procedure p
       h += x0 * x1;
       h += x1 * x2;
       h += x2 * x0
     procedure main
       x2 <=> a[1];
       call p;
       out ^= h;
       uncall p;
       x2 <=> a[1]";
const MEMORY_SWAP_ZERO: [u32; 5] = [0, 0, 0, u32::MAX, 0];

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
        (
            "memory-swap-before-the-pair",
            MEMORY_SWAP,
            &MEMORY_SWAP_ZERO[..],
            PebbleCost {
                op: 64,
                bit: 1,
                ..PebbleCost::default()
            },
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
    let (step_peb, _) = pebble(
        &step_orig,
        &STEP_ZERO,
        &PebbleCost {
            op: 64,
            bit: 1,
            ..PebbleCost::default()
        },
    );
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

type ParkedCase = (
    &'static str,
    Module,
    &'static [u32],
    PebbleCost,
    ParkPrice,
    bool,
    bool,
);

fn parked_cases() -> [ParkedCase; 5] {
    let step_src = step(POLY);
    let two_src = two(POLY, POLY);
    [
        (
            "crc-step-park",
            recant_mir::parse::parse(&step_src).expect("step"),
            &STEP_ZERO,
            PebbleCost {
                op: 64,
                bit: 1,
                ..PebbleCost::default()
            },
            ParkPrice::default(),
            true,
            true,
        ),
        (
            "two-crc-park",
            recant_mir::parse::parse(&two_src).expect("two"),
            &TWO_ZERO,
            PebbleCost {
                op: 64,
                bit: 1,
                ..PebbleCost::default()
            },
            ParkPrice::uniform(1, 2),
            true,
            true,
        ),
        (
            "dot-product-park",
            lowered(DOT_PRODUCT),
            &DOT_PRODUCT_ZERO,
            PebbleCost::burn_ratio(2),
            ParkPrice::uniform(1, 2),
            true,
            false,
        ),
        (
            "nested-locals-park",
            lowered(NESTED_LOCALS),
            &NESTED_LOCALS_ZERO,
            PebbleCost::burn_ratio(4),
            ParkPrice::default(),
            true,
            false,
        ),
        (
            "multi-call-park",
            lowered(MULTI_CALL_PARK),
            &MULTI_CALL_PARK_ZERO,
            PebbleCost::burn_ratio(4),
            ParkPrice::default(),
            true,
            true,
        ),
    ]
}

fn with_main(src: &str, main_body: &str) -> Module {
    let prefix = src.split("procedure main").next().expect("procedure main");
    lowered(&format!("{prefix}procedure main\n{main_body}"))
}

fn checked_parked_cert(case: ParkedCase) -> (&'static str, PebblePark, Certificate) {
    let (name, orig, zero, price, park_price, want_peak, want_zero) = case;
    let (peb, r) = pebble_with_park(&orig, zero, &price, &park_price);
    assert!(r.burns > 0, "{name}: {r:?}");
    assert_eq!(r.peak_parks > 0, want_peak, "{name}: {r:?}");
    assert_eq!(r.zero_parks > 0, want_zero, "{name}: {r:?}");
    assert!(
        r.cost < r.cost_without_park && r.cost <= r.all_recant.min(r.all_burn),
        "{name}: {r:?}"
    );
    let (ca, cb) = (wf::check(&orig).expect("wf"), wf::check(&peb).expect("wf"));
    park::check(&cb).expect("park::check");
    let cert = forward_equiv(&ca, &cb, zero, name).expect("cert");
    (name, r, cert)
}

#[test]
fn pebble_with_park_certificates_generate_balanced_qf_bv_queries() {
    for case in parked_cases() {
        let (name, _, cert) = checked_parked_cert(case);
        assert_eq!(cert.claim, Claim::Pebble, "{name}");
        assert!(cert.query.starts_with("(set-logic QF_BV)\n"), "{name}");
        assert!(!cert.query.contains("QF_ABV"), "{name}");
        assert_eq!(cert.query.matches("(check-sat)\n").count(), 2, "{name}");
        assert!(balanced_parens(&cert.query), "{name}: unbalanced parens");
    }
    // `arx_hash.rc` parks `out` across `call mix` and burns `uncall mix`, and
    // `forward_equiv` cleanly refuses its `for` loop inside `mix`.
    let arx_orig = lowered(ARX_HASH);
    let (arx_peb, ar) = pebble_with_park(
        &arx_orig,
        &[u32::MAX; 4],
        &PebbleCost::burn_ratio(10),
        &ParkPrice::default(),
    );
    assert_eq!((ar.burns, ar.zero_parks), (2, 1), "{ar:?}");
    let (aa, ab) = (wf::check(&arx_orig).unwrap(), wf::check(&arx_peb).unwrap());
    park::check(&ab).expect("park::check");
    assert!(matches!(
        forward_equiv(&aa, &ab, &[u32::MAX; 4], "arx-hash-park"),
        Err(EncodeError::Loop { ref proc }) if proc == "mix"
    ));
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn pebbled_and_parked_kernels_prove_forward_equiv_in_z3() {
    let solver = z3();
    for case in parked_cases() {
        let (name, r, cert) = checked_parked_cert(case);
        let v = cert::prove(&solver, &cert).expect("decided");
        assert_eq!(v.outcome, Outcome::Proved, "{name}: {v:?}");
        println!(
            "pebble+park Z3 PROVED {name}: burns={} peak={} parkz={} cost={} (no_park={}, all_recant={}, all_burn={})",
            r.burns,
            r.peak_parks,
            r.zero_parks,
            r.cost,
            r.cost_without_park,
            r.all_recant,
            r.all_burn
        );
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn unsound_park_emissions_are_refuted_by_z3_with_counterexamples() {
    let solver = z3();

    // 1. Unsound `parkz z` on live unconstrained `z` in `nested_locals` -> SNull divergence.
    let nested_orig = lowered(NESTED_LOCALS);
    let nested_bad_parkz = with_main(
        NESTED_LOCALS,
        "  parkz z; call sq; wakez z; z ^= acc; burn acc",
    );
    let (na, nb) = (
        wf::check(&nested_orig).unwrap(),
        wf::check(&nested_bad_parkz).unwrap(),
    );
    let cert1 = forward_equiv(&na, &nb, &NESTED_LOCALS_ZERO, "unsound-parkz-snull").expect("cert");
    let v1 = cert::prove(&solver, &cert1).expect("decided");
    let Outcome::Refuted(cex1) = v1.outcome else {
        panic!("expected Refuted for unsound parkz, got {:?}", v1.outcome);
    };
    let st1 = cex_words(&cex1, nested_orig.vars.len());
    assert_ne!(st1[3], 0, "counterexample must have non-zero z: {st1:?}");
    assert_eq!(run(&nb, Dir::Forward, 4, 4, &st1), Err(Stop::Null));
    assert_ne!(run(&na, Dir::Forward, 4, 4, &st1), Err(Stop::Null));

    // 2. Unsound `park x0` across `call dot` (which reads `x0`) -> SParked divergence.
    let dot_orig = lowered(DOT_PRODUCT);
    let dot_bad_park = with_main(
        DOT_PRODUCT,
        "  park x0; call dot; wake x0; x7 ^= x6; burn x6",
    );
    let (da, db) = (
        wf::check(&dot_orig).unwrap(),
        wf::check(&dot_bad_park).unwrap(),
    );
    let cert2 =
        forward_equiv(&da, &db, &DOT_PRODUCT_ZERO, "unsound-park-callee-read").expect("cert");
    let v2 = cert::prove(&solver, &cert2).expect("decided");
    let Outcome::Refuted(cex2) = v2.outcome else {
        panic!(
            "expected Refuted for parked callee read, got {:?}",
            v2.outcome
        );
    };
    let st2 = cex_words(&cex2, dot_orig.vars.len());
    assert!(run(&da, Dir::Forward, 4, 4, &st2).is_ok());
    assert_eq!(run(&db, Dir::Forward, 4, 4, &st2), Err(Stop::Parked));

    // 3. Missing `wake x7` before `end`: words match, final 2-bit park flag diverges.
    let dot_unwoken = with_main(
        DOT_PRODUCT,
        "  park x7; call dot; wake x7; x7 ^= x6; burn x6; park x7",
    );
    let dc = wf::check(&dot_unwoken).unwrap();
    let cert3 = forward_equiv(&da, &dc, &DOT_PRODUCT_ZERO, "missing-wake-end").expect("cert");
    let v3 = cert::prove(&solver, &cert3).expect("decided");
    let Outcome::Refuted(cex3) = v3.outcome else {
        panic!("expected Refuted for missing wake, got {:?}", v3.outcome);
    };
    let st3 = cex_words(&cex3, dot_orig.vars.len());
    let s0 = State::flat(dot_orig.vars.len(), &st3).expect("state");
    let end_a = run_state(&da, Dir::Forward, 4, 4, s0.clone()).expect("orig ok");
    let end_c = run_state(&dc, Dir::Forward, 4, 4, s0).expect("unwoken ok");
    assert_eq!(
        end_a.words(),
        end_c.words(),
        "words match while flags differ"
    );
    assert_ne!(end_a.parks(), end_c.parks(), "park flags must diverge");
}
