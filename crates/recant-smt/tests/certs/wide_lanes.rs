#![doc = "The 64-bit lanes of R-MIR in QF_BV (#2087): the inverse of `wide_div_mul.rc` proves; an inverse with a wrong lane, a rewrite that drops a division's stop (a module that parks, whose rewrite query compares stops) and a rewrite that swaps quotient and remainder are refuted; the high product's commuted operands prove."]

use crate::support::{prove, z3};
use recant_mir::ir::{Expr, Instr, Lane, WideOp};
use recant_mir::{invert, lower, parse, wf};
use recant_smt::cert::{Certificate, Outcome, invert as invert_cert};
use recant_smt::rewrite_cert::rewrite;
use recant_smt::rmir::Target;
use recant_smt::sim_invert::{self, Mirror};
use std::path::Path;

fn example() -> recant_mir::ir::Module {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/ed2027/wide_div_mul.rc");
    let src = std::fs::read_to_string(&path).expect("read the example");
    let prog = recant_syntax::parse_file_checked(&path, &src).expect("the example reads");
    lower::lower(&prog).expect("the example lowers")
}

fn decide(c: &Certificate) -> Outcome {
    prove(&z3(), c)
        .unwrap_or_else(|e| panic!("{}: {e}", c.name))
        .outcome
}

fn rewritten(before: &str, after: &str, name: &str) -> Vec<Outcome> {
    let (a, b) = (
        parse::parse(before).expect("before reads"),
        parse::parse(after).expect("after reads"),
    );
    let a = wf::check(&a).expect("before checks");
    let b = wf::check(&b).expect("after checks");
    let certs = rewrite(&a, &b, name).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert!(!certs.is_empty(), "{name}: no certificate");
    certs.iter().map(decide).collect()
}

const VARS: &str = "vars a0 a1 b0 b1 x\n\nproc main\nbegin(%0, %1, %2, %3, %4)\n";

fn module(update: &str) -> String {
    format!("{VARS}  %5 := %4 ^= {update}\n  end(%0, %1, %2, %3, %5)\n")
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_inverse_of_the_lane_example_proves() {
    let m = example();
    let c = wf::check(&m).expect("checked");
    let cert = invert_cert(&c, Target::Main, "wide_div_mul.rc main").expect("encoded");
    assert!(cert.query.contains("bvudiv") && cert.query.contains("bvsrem"));
    assert!(cert.query.contains("(_ extract 127 64)"));
    assert_eq!(decide(&cert), Outcome::Proved);
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_inverse_with_the_other_lane_is_refuted() {
    let m = example();
    let p = &m.main;
    let mut q = invert::proc(p);
    let block = std::sync::Arc::make_mut(&mut q.blocks[0]);
    let Some(Instr::Update {
        e: Expr::Wide(lane, _),
        ..
    }) = block.body.last_mut()
    else {
        panic!("the inverse ends with a lane update");
    };
    *lane = Lane {
        op: WideOp::Div,
        hi: !lane.hi,
    };
    let labels = p
        .blocks
        .iter()
        .flat_map(|b| b.head.labels())
        .map(|l| (*l, *l))
        .collect();
    let mirror = Mirror {
        forward: p,
        inverse: &q,
        labels,
        machine: false,
    };
    let c = sim_invert::mirror(&mirror, "near: wide_div_mul, other lane").expect("built");
    assert!(matches!(decide(&c), Outcome::Refuted(_)));
}

fn parked(update: &str) -> String {
    let head = "vars a0 a1 b0 b1 x p\n\nproc main\nbegin(%0, %1, %2, %3, %4, %5)\n";
    let flags = "  %7 := park %5\n  %8 := wake %7\n";
    format!("{head}  %6 := %4 ^= {update}\n{flags}  end(%0, %1, %2, %3, %6, %8)\n")
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_rewrite_that_drops_a_zero_divisor_stop_is_refuted() {
    let before = parked("(udiv64.lo(%0, %1, %2, %3) & 0)");
    let after = parked("0");
    let outcomes = rewritten(&before, &after, "near: dropped stop");
    assert!(
        outcomes.iter().any(|o| matches!(o, Outcome::Refuted(_))),
        "{outcomes:?}"
    );
    let kept = parked("(sdiv64.lo(%0, %1, %2, %3) & 0)");
    let same = parked("(srem64.hi(%0, %1, %2, %3) & 0)");
    let outcomes = rewritten(&kept, &same, "same stop, other lane");
    assert!(
        outcomes.iter().all(|o| *o == Outcome::Proved),
        "{outcomes:?}"
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn quotient_for_remainder_is_refuted_and_the_high_product_commutes() {
    let quotient = module("udiv64.lo(%0, %1, %2, %3)");
    let remainder = module("urem64.lo(%0, %1, %2, %3)");
    let outcomes = rewritten(&quotient, &remainder, "near: remainder for quotient");
    assert!(
        outcomes.iter().any(|o| matches!(o, Outcome::Refuted(_))),
        "{outcomes:?}"
    );
    for op in ["umulhi64", "smulhi64"] {
        for half in ["lo", "hi"] {
            let ab = module(&format!("{op}.{half}(%0, %1, %2, %3)"));
            let ba = module(&format!("{op}.{half}(%2, %3, %0, %1)"));
            let outcomes = rewritten(&ab, &ba, &format!("{op}.{half} commutes"));
            assert!(
                outcomes.iter().all(|o| *o == Outcome::Proved),
                "{op}.{half}: {outcomes:?}"
            );
        }
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_rewrite_that_drops_a_division_stop_is_refuted_without_a_park() {
    for lane in ["udiv64.lo", "sdiv64.hi"] {
        let before = module(&format!("({lane}(%0, %1, %2, %3) & 0)"));
        let outcomes = rewritten(&before, &module("0"), &format!("near: {lane} stop dropped"));
        assert!(
            outcomes.iter().any(|o| matches!(o, Outcome::Refuted(_))),
            "{lane}: {outcomes:?}"
        );
    }
    let kept = module("(udiv64.lo(%0, %1, %2, %3) & 0)");
    let same = module("(urem64.hi(%0, %1, %2, %3) & 0)");
    let outcomes = rewritten(&kept, &same, "same stop, no park");
    assert!(
        outcomes.iter().all(|o| *o == Outcome::Proved),
        "{outcomes:?}"
    );
}
