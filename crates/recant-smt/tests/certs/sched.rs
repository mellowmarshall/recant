//! Live Z3 `QF_BV` equivalence certificates (`recant_smt::rewrite_cert::rewrite`)
//! for Pass 3, slice 1 reversible R-MIR DAG scheduling (`recant_opt::sched`,
//! issues #879, #27, #36, #12).
//!
//! - Tier 1 builds and validates balanced `QF_BV` certificates for every Pass 3
//!   scheduled real program without invoking Z3.
//! - Tier 3 (`#[ignore = "needs Z3: scripts/smt/setup.sh"]`, automatically
//!   selected by `scripts/ship/tier3-solver.sh`) proves every changed block of
//!   every Pass 3 scheduled real program in live Z3 (`UNSAT`) and refutes real
//!   dependency-breaking schedule mutations (`SAT` + concrete counterexample
//!   confirmed by the R-MIR interpreter).

use crate::pebble::pebble_fixtures;
use crate::proofs::prove_all;
use crate::rewrite::{certs, changed_by};
use crate::support::opt_programs::Real;
use crate::support::z3;
use recant_lift_kernels::crc32::POLY;
use recant_mir::interp::run;
use recant_mir::ir::{Dir, Expr, Instr, Module, Value};
use recant_mir::wf;
use recant_opt::sched::schedule;
use recant_smt::cert::{self, Certificate, Claim, Outcome};
use recant_smt::model::Val;
use std::sync::Arc;

const CHACHA_QR: &str = include_str!("../../../../spec/lang/examples/chacha_quarter_round.rc");
const EXPRESSIONS: &str = include_str!("../../../../spec/lang/examples/expressions.rc");
const LINEAR_LAYER: &str = include_str!("../../../../spec/lang/examples/linear_layer.rc");

/// Two independent RFC 8439 ChaCha20 quarter rounds in one block (column ILP).
const DUAL_CHACHA_QR: &str = "\
a0 b0 c0 d0 a1 b1 c1 d1

procedure main
  a0 += b0; d0 ^= a0; d0 rotl= 16;
  c0 += d0; b0 ^= c0; b0 rotl= 12;
  a0 += b0; d0 ^= a0; d0 rotl= 8;
  c0 += d0; b0 ^= c0; b0 rotl= 7;
  a1 += b1; d1 ^= a1; d1 rotl= 16;
  c1 += d1; b1 ^= c1; b1 rotl= 12;
  a1 += b1; d1 ^= a1; d1 rotl= 8;
  c1 += d1; b1 ^= c1; b1 rotl= 7
";

fn lowered(src: &str) -> Module {
    let parsed = recant_syntax::parse(src).expect("parses");
    recant_mir::lower::lower(&parsed).expect("lowers")
}

/// Real CRC-32 bit-step kernel reused from single-source `pebble_fixtures::step`.
fn crc_step_module() -> Module {
    recant_mir::parse::parse(&pebble_fixtures::step(POLY)).expect("parses crc step")
}

/// Every real program (from `opt_programs::real_programs()` plus the dual-lane
/// ChaCha20 quarter round and CRC-32 step) changed by `recant_opt::sched::schedule`.
fn scheduled_changed() -> Vec<(String, Module, Module)> {
    let mut out: Vec<(String, Module, Module)> = changed_by(&|m| schedule(m).0)
        .into_iter()
        .map(|(p, o): (Real, Module)| (p.name, p.module, o))
        .collect();
    for (name, orig) in [
        ("dual_chacha_qr".to_string(), lowered(DUAL_CHACHA_QR)),
        ("crc_step".to_string(), crc_step_module()),
    ] {
        let (sched_mod, rep) = schedule(&orig);
        assert!(rep.blocks_changed > 0, "{name} must be scheduled");
        out.push((name, orig, sched_mod));
    }
    out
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

fn rewrite_val(e: &mut Expr, from: Value, to: Value) {
    match e {
        Expr::Lit(_) => {}
        Expr::Val(v) => {
            if *v == from {
                *v = to;
            }
        }
        Expr::Bin(_, a, b) => {
            rewrite_val(a, from, to);
            rewrite_val(b, from, to);
        }
        Expr::Not(a) | Expr::Shift(_, a, _) => rewrite_val(a, from, to),
    }
}

/// Real dependency-breaking mutation: swap two adjacent `Instr::Update`s
/// (`idx` writes `dst0` from `src0`; `idx + 1` reads `dst0` in its operand `e`
/// — a RAW hazard) while rewiring `idx + 1`'s read from `dst0` to `src0` so
/// the mutated block stays well formed (`wf::check` passes) while violating
/// the true RAW dependence.
fn break_raw_dependence(orig: &Module, proc_idx: Option<usize>, idx: usize) -> Module {
    let mut bad = orig.clone();
    let proc = match proc_idx {
        Some(i) => &mut bad.procs[i],
        None => &mut bad.main,
    };
    let blk = Arc::make_mut(&mut proc.blocks[0]);
    let (src0, dst0) = match &blk.body[idx] {
        Instr::Update { src, dst, .. } => (*src, *dst),
        other => panic!("expected Update at {idx}, got {other:?}"),
    };
    if let Instr::Update { e, .. } = &mut blk.body[idx + 1] {
        assert!(
            e.reads(dst0),
            "expected RAW read of {dst0:?} at {}",
            idx + 1
        );
        rewrite_val(e, dst0, src0);
    } else {
        panic!("expected Update at {}", idx + 1);
    }
    blk.body.swap(idx, idx + 1);
    bad
}

fn cex_head_words(cex: &[(String, Val)], n: usize) -> Vec<u32> {
    (0..n)
        .map(|i| {
            let key = format!("h{i}");
            let (_, val) = cex.iter().find(|(k, _)| k == &key).expect("h_i in cex");
            match val {
                Val::Bv(v) => *v as u32,
                other => panic!("expected Bv for {key}, got {other:?}"),
            }
        })
        .collect()
}

fn assert_valid_rewrite_certs(cs: &[Certificate]) {
    for c in cs {
        assert_eq!(c.claim, Claim::Rewrite, "{}", c.name);
        assert!(c.query.starts_with("(set-logic QF_BV)\n"), "{}", c.name);
        assert_eq!(c.query.matches("(check-sat)\n").count(), 2, "{}", c.name);
        assert!(balanced_parens(&c.query), "{}: unbalanced parens", c.name);
    }
}

/// Tier 1 (no Z3): representative real Pass 3 scheduled programs generate
/// well-formed, balanced `QF_BV` `Claim::Rewrite` certificates without
/// invoking Z3 or re-lifting the full `real_programs()` corpus in Tier 1.
#[test]
fn pass3_scheduled_real_programs_generate_valid_qf_bv_rewrite_certificates() {
    let mut total_certs = 0usize;
    for (name, orig) in [
        ("dual_chacha_qr", lowered(DUAL_CHACHA_QR)),
        ("crc_step", crc_step_module()),
        ("expressions", lowered(EXPRESSIONS)),
    ] {
        let (sched_mod, rep) = schedule(&orig);
        assert!(rep.blocks_changed > 0, "{name} must be scheduled");
        let cs = certs(&orig, &sched_mod, &format!("{name} pass3"));
        assert!(!cs.is_empty(), "{name}: expected >=1 changed-block cert");
        assert_valid_rewrite_certs(&cs);
        total_certs += cs.len();
    }
    assert!(total_certs >= 3);
}

/// Tier 3 (live Z3): every changed block of every Pass 3 scheduled real
/// program proves exact `QF_BV` equivalence (`UNSAT`) against its original.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_pass3_scheduled_real_program_proves_equiv_in_z3() {
    let changed = scheduled_changed();
    assert!(
        changed.len() >= 3,
        "expected >=3 real programs changed by Pass 3, got {}",
        changed.len()
    );
    let all: Vec<Certificate> = recant_smt::cert_par::each(&changed, |(name, orig, sched_mod)| {
        certs(orig, sched_mod, &format!("{name} pass3"))
    })
    .into_iter()
    .flatten()
    .collect();
    assert_valid_rewrite_certs(&all);
    let proved = prove_all("pass3-sched", &all, &|_, _| String::new());
    assert_eq!(proved, all.len());
    println!(
        "pass3-sched Z3 PROVED: {} real programs, {} changed blocks",
        changed.len(),
        proved
    );
}

/// Tier 3 (live Z3): real dependency-breaking schedule mutations on
/// `chacha_quarter_round.rc` (`d ^= a` moved before `a += b`) and
/// `linear_layer.rc` (`x1 ^= x0 ^ x2` moved before `x2 rotl= 3`) are refuted
/// by Z3 with concrete counterexamples confirmed by the R-MIR interpreter.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn dependency_breaking_schedule_mutations_are_refuted_by_z3() {
    let solver = z3();

    // 1. ChaCha20 quarter round: break RAW on `a` between instr 0 (`a += b`) and 1 (`d ^= a`).
    let chacha_orig = lowered(CHACHA_QR);
    let chacha_bad = break_raw_dependence(&chacha_orig, None, 0);
    let cs1 = certs(&chacha_orig, &chacha_bad, "chacha-raw-break");
    assert_eq!(cs1.len(), 1);
    let v1 = cert::prove(&solver, &cs1[0]).expect("decided");
    let Outcome::Refuted(cex1) = v1.outcome else {
        panic!(
            "expected Refuted for ChaCha RAW break, got {:?}",
            v1.outcome
        );
    };
    let st1 = cex_head_words(&cex1, chacha_orig.vars.len());
    let (ca1, cb1) = (
        wf::check(&chacha_orig).expect("wf"),
        wf::check(&chacha_bad).expect("wf"),
    );
    assert_ne!(
        run(&ca1, Dir::Forward, 4, 0, &st1),
        run(&cb1, Dir::Forward, 4, 0, &st1),
        "interpreter confirms ChaCha RAW counterexample {st1:x?}"
    );

    // 2. Serpent linear layer (`lt`, proc 0): break RAW on `x2` between instr 1 (`x2 rotl= 3`)
    // and instr 2 (`x1 ^= x0 ^ x2`).
    let lin_orig = lowered(LINEAR_LAYER);
    let lin_bad = break_raw_dependence(&lin_orig, Some(0), 1);
    let cs2 = certs(&lin_orig, &lin_bad, "linear-layer-raw-break");
    assert_eq!(cs2.len(), 1);
    let v2 = cert::prove(&solver, &cs2[0]).expect("decided");
    let Outcome::Refuted(cex2) = v2.outcome else {
        panic!(
            "expected Refuted for linear_layer RAW break, got {:?}",
            v2.outcome
        );
    };
    let st2 = cex_head_words(&cex2, lin_orig.vars.len());
    let (ca2, cb2) = (
        wf::check(&lin_orig).expect("wf"),
        wf::check(&lin_bad).expect("wf"),
    );
    assert_ne!(
        run(&ca2, Dir::Forward, 4, 0, &st2),
        run(&cb2, Dir::Forward, 4, 0, &st2),
        "interpreter confirms linear_layer RAW counterexample {st2:x?}"
    );

    println!("pass3-sched Z3 REFUTED: chacha RAW cex={st1:x?}, linear_layer RAW cex={st2:x?}");
}
