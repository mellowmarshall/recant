//! Production `recant_workloads::q16::div` (#1224) in the independent
//! checker. Tier 1: both readers lower it to one text
//! (`wide128_arith::lowered`) on the whole crate at `debuginfo=0` and on
//! `q16.rs` alone at `debuginfo=0` and `2`, and on every semantic IR
//! mutant; the checker keeps a group of each new kind (`sdiv`, `sub` from
//! a constant, `icmp slt`, `icmp sge`); both readers refuse every near
//! miss by name; `lift-struct`, `backend-sim` and `backend-back-sim` are
//! deterministic, with zero backend fallbacks.
//!
//! Tier 3, live Z3 5.3.3 (`Cache::standard()`): `lift-struct` (every rule
//! lemma and every `lift-wide128` lemma it rests on, the `sdiv` group's
//! with its plan: **first**, **stage**, **zero**, **unique** with **ring**
//! and **bound**, **compose**, the four word chains and **signs**) proves
//! on the whole crate and on `q16.rs` alone at `debuginfo=2`, and so do
//! `backend-sim` and `backend-back-sim`; the long-division reading's pin
//! against `bvsdiv` proves at 3 bits a word; each semantic mutant is
//! refused by `lift-struct` against the real lifted program; each new
//! group with a field changed is refuted (an `sdiv` group in the plan
//! lemma that reads the broken line).
//!
//! **Not decided, so not proved:** the whole-run `lift` (943 KB, 17
//! lemmas) is `unknown` at the attempt limit after about 150 s and at the
//! long limit (`LONG_RLIMIT`) after about 2,040 s; `lift-sim` (1.9 MB, 21
//! claims) leaves its claim 5 `unknown` at the attempt limit, whole
//! (about 150 s) and split one check per claim (`cert_split`, about
//! 210 s), and split at the long limit (about 2,970 s of solver time).
//! `lift-mem` has no memory to cover (a pure scalar function).

#[path = "../../../recant-lift/tests/support/q16_div_ir.rs"]
pub(crate) mod q16_div_ir;

use crate::key_gen_ir;
use crate::support::z3;
use recant_lift::Lifted;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::llvm_ir::{self, Func};
use recant_smt::llvm_wide128::{Group, Op};
use recant_smt::sim_backend::{self, Fallbacks};
use recant_smt::{lift_struct, lift_wide128, lift_wide128_div_plan, solver};

fn ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn alone(dbg: u8) -> &'static str {
    let (m, t) = (env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"));
    match dbg {
        0 => q16_div_ir::standalone_dbg0(m, t),
        _ => q16_div_ir::standalone_dbg2(m, t),
    }
}

fn both(ir: &str, sym: &str) -> (Func, Lifted) {
    let f = llvm_ir::read(ir, sym).unwrap_or_else(|e| panic!("checker ({sym}): {e}"));
    let l = recant_lift::lift(ir, sym).unwrap_or_else(|e| panic!("lifter ({sym}): {e}"));
    (f, l)
}

fn lowered(ir: &str, sym: &str) -> Vec<(usize, String)> {
    let a = recant_lift::wide128_arith::lowered(ir, sym)
        .unwrap_or_else(|(n, e)| panic!("lifter lowered ({sym}) line {n}: {e}"));
    let b = recant_smt::llvm_wide128_arith::lowered(ir, sym)
        .unwrap_or_else(|e| panic!("checker lowered ({sym}): {e}"));
    assert_eq!(a, b, "byte-for-byte wide128_arith::lowered parity ({sym})");
    a
}

fn same_cert(a: &Certificate, b: &Certificate) {
    assert_eq!(a.lemmas.len(), b.lemmas.len(), "{}", a.name);
    for (x, y) in std::iter::once((a, b)).chain(a.lemmas.iter().zip(&b.lemmas)) {
        assert_eq!((&x.name, &x.query), (&y.name, &y.query));
    }
}

/// `lift-struct`, `backend-sim` and `backend-back-sim` of `q16::div`,
/// each built twice to the same text, with zero backend fallbacks.
fn certificates(f: &Func, l: &Lifted) -> Vec<(&'static str, Certificate)> {
    let checked = l.checked().expect("checked R-MIR");
    let pisa = recant_backend::compile(&checked).expect("compiles to PISA-T");
    for back in [false, true] {
        assert_eq!(
            sim_backend::fallbacks(&checked, &pisa, back).expect("fallbacks"),
            Fallbacks::default(),
            "zero backend fallbacks (backward: {back})"
        );
    }
    let build = |k: &str| match k {
        "lift-struct" => lift_struct::certificate(f, l, "q16::div").expect(k),
        "backend-sim" => sim_backend::backend(&checked, &pisa, "q16::div").expect(k),
        _ => sim_backend::backend_back(&checked, &pisa, "q16::div").expect(k),
    };
    ["lift-struct", "backend-sim", "backend-back-sim"]
        .into_iter()
        .map(|k| {
            let c = build(k);
            same_cert(&c, &build(k));
            (k, c)
        })
        .collect()
}

#[test]
fn q16_div_readers_agree_refuse_near_misses_and_build_certificates() {
    let ir = ir();
    let sym = q16_div_ir::div(ir);
    let low = lowered(ir, &sym);
    assert!(
        !low.iter().any(|(_, l)| l.contains("i128")),
        "no i128 line left"
    );
    // the same instructions; `debuginfo=2` adds its debug records
    let code = |ls: &[(usize, String)]| {
        ls.iter()
            .filter(|(_, l)| !l.trim_start().starts_with("#dbg_"))
            .count()
    };
    for dbg in [0, 2] {
        let other = alone(dbg);
        let osym = q16_div_ir::div(other);
        assert_eq!(
            code(&lowered(other, &osym)),
            code(&low),
            "alone, debuginfo={dbg}"
        );
    }
    let (f, l) = both(ir, &sym);
    assert_eq!(f.rets, [8, 8, 32], "Result<i32, Q16Error> layout");
    let ops: Vec<&Op> = f.wide.iter().map(|g| &g.op).collect();
    for (kind, has) in [
        ("sdiv", ops.iter().any(|o| matches!(o, Op::Sdiv(_)))),
        ("sub_from", ops.iter().any(|o| matches!(o, Op::SubFrom(0)))),
        (
            "icmp slt",
            ops.iter()
                .any(|o| matches!(o, Op::Icmp(p, _) if p == "slt")),
        ),
        (
            "icmp sge",
            ops.iter()
                .any(|o| matches!(o, Op::Icmp(p, _) if p == "sge")),
        ),
        ("ashr 127", ops.iter().any(|o| matches!(o, Op::Ashr(127)))),
        ("mul_gen", ops.iter().any(|o| matches!(o, Op::MulGen(_)))),
    ] {
        assert!(has, "a {kind} group");
    }
    let c = lift_struct::certificate(&f, &l, "q16::div").expect("lift-struct");
    same_cert(
        &c,
        &lift_struct::certificate(&f, &l, "q16::div").expect("again"),
    );
    assert!(
        c.lemmas
            .iter()
            .any(|m| m.name == "lift-wide128 sdiv" && m.lemmas.len() == 10),
        "the sdiv lemma and its plan"
    );
    for m in q16_div_ir::mutants(ir) {
        let _ = lowered(&m.ir, &m.sym);
    }
    for m in q16_div_ir::near_misses(ir) {
        let (lifter, checker) = match m.lowered {
            false => (
                recant_lift::lift(&m.ir, &m.read)
                    .expect_err(m.what)
                    .to_string(),
                llvm_ir::read(&m.ir, &m.read).expect_err(m.what),
            ),
            true => (
                recant_lift::wide128_arith::lowered(&m.ir, &m.read)
                    .expect_err(m.what)
                    .1,
                recant_smt::llvm_wide128_arith::lowered(&m.ir, &m.read).expect_err(m.what),
            ),
        };
        assert!(lifter.contains(&m.names), "lifter, {}: {lifter}", m.what);
        assert!(checker.contains(&m.names), "checker, {}: {checker}", m.what);
        assert!(
            llvm_ir::read(&m.ir, &m.read).is_err(),
            "checker reads {}",
            m.what
        );
    }
}

fn prove(c: &Certificate) -> cert::Verdict {
    cert::prove_in(&z3(), &Cache::standard(), c, solver::ATTEMPT_RLIMIT).expect("solver runs")
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): q16::div certificates and the reading's pin"]
fn q16_div_certificates_prove_with_z3() {
    let start = std::time::Instant::now();
    for (label, ir) in [
        ("whole crate, debuginfo=0", ir()),
        ("q16.rs, debuginfo=2", alone(2)),
    ] {
        let (f, l) = both(ir, &q16_div_ir::div(ir));
        for (kind, c) in certificates(&f, &l) {
            let v = prove(&c);
            println!(
                "q16::div ({label}) {kind} ({} bytes, {} lemmas): {:?} in {:.3} s, rlimit {}",
                c.query.len(),
                c.lemmas.len(),
                v.outcome,
                v.secs,
                v.rlimit
            );
            assert_eq!(v.outcome, Outcome::Proved, "q16::div ({label}) {kind}");
        }
    }
    let v = prove(&lift_wide128_div_plan::pin(3));
    println!(
        "the reading's pin at 3 bits a word: {:?} in {:.3} s",
        v.outcome, v.secs
    );
    assert_eq!(v.outcome, Outcome::Proved, "pin");
    println!(
        "q16::div: 6 certificates and the pin proved in {:.2} s",
        start.elapsed().as_secs_f64()
    );
}

/// `f`'s first group that `pick` takes, with `change` made to it.
fn bad(
    f: &Func,
    what: &str,
    pick: impl Fn(&Group) -> bool,
    change: impl Fn(&mut Group),
) -> (String, Group) {
    let mut g = f
        .wide
        .iter()
        .find(|g| pick(g))
        .unwrap_or_else(|| panic!("{what}"))
        .clone();
    change(&mut g);
    (what.to_string(), g)
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): q16::div mutants and group refutations"]
fn q16_div_mutants_and_bad_groups_refute_with_z3() {
    let ir = ir();
    let (f, l) = both(ir, &q16_div_ir::div(ir));
    for m in q16_div_ir::mutants(ir) {
        let f_bad = llvm_ir::read(&m.ir, &m.sym).unwrap_or_else(|e| panic!("{}: {e}", m.what));
        let e = lift_struct::certificate(&f_bad, &l, m.what).expect_err(m.what);
        println!("semantic mutant `{}`: lift-struct refused ({e})", m.what);
    }
    let sdiv = |g: &Group| matches!(g.op, Op::Sdiv(_));
    let groups = [
        bad(&f, "sdiv: word 1 of |n| from word 2", sdiv, |g| {
            g.words[1].from = format!("{}.w2", g.operand)
        }),
        bad(
            &f,
            "sdiv: result word 0 negates quotient word 1",
            sdiv,
            |g| g.words[0].off = 1,
        ),
        bad(
            &f,
            "sub_from: word 1 drops its borrow",
            |g| matches!(g.op, Op::SubFrom(_)),
            |g| g.words[1].off = 0,
        ),
        bad(
            &f,
            "icmp slt: word 3 of the wrong first word",
            |g| matches!(&g.op, Op::Icmp(p, _) if p == "slt"),
            |g| g.words[3].from = format!("{}.w2", g.operand),
        ),
        bad(
            &f,
            "icmp sge: word 0 of the wrong first word",
            |g| matches!(&g.op, Op::Icmp(p, _) if p == "sge"),
            |g| g.words[0].from = format!("{}.w1", g.operand),
        ),
    ];
    for (what, g) in groups {
        let c = lift_wide128::lemma(&g).unwrap_or_else(|e| panic!("{what}: {e}"));
        let v = prove(&c);
        println!(
            "bad group `{what}`: {:?} in {:.3} s, rlimit {}",
            v.outcome, v.secs, v.rlimit
        );
        // the `sdiv` group's lemma rests on its plan: a broken group is
        // refuted in the plan lemma that reads the broken line
        let refuted = match &v.outcome {
            Outcome::Refuted(_) => true,
            Outcome::Unknown(m) => {
                m.starts_with("lemma lift-wide128 sdiv plan ") && m.contains(": Refuted(")
            }
            _ => false,
        };
        assert!(refuted, "{what}: {:?}", v.outcome);
    }
}
