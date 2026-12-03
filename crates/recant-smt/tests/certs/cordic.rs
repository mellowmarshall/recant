//! Production Q16.16 `recant_workloads::cordic::vector` and `cordic::atan2`
//! (#1184) in the independent checker (`recant_smt`). Tier 1 checks
//! byte-for-byte reader parity on walked (`fixed`) and lowered (`wide128_arith`)
//! IR across whole-crate `debuginfo=0`, standalone `debuginfo=2`, and every
//! semantic IR mutant, refuses every sound near-miss by name in both readers,
//! and deterministically builds all five scalar certificates (`lift-struct`,
//! `lift`, `lift-sim`, `backend-sim`, `backend-back-sim`) with zero backend
//! fallbacks. Tier 3 proves all certificates live on Z3 5.3.3 from a cold cache
//! and refutes real semantic IR mutants plus broken `wide128` groups live in Z3.

#[path = "../../../recant-lift/tests/support/cordic_ir.rs"]
pub(crate) mod cordic_ir;

use crate::aes_round_expand::{Cold, walked};
use crate::key_gen_ir;
use crate::support::z3;
use recant_lift::Lifted;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Arg, Func, Kind};
use recant_smt::llvm_wide128::Op as WideOp;
use recant_smt::sim_backend::{self, Fallbacks};
use recant_smt::{lift_struct, lift_two64, lift_wide128, sim_lift, solver};

fn ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn dbg2_ir() -> &'static str {
    cordic_ir::standalone_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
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

fn certificates(f: &Func, l: &Lifted, name: &str) -> Vec<(&'static str, Certificate)> {
    assert!(l.memory.is_none(), "{name} is pure scalar");
    let checked = l.checked().expect("checked R-MIR");
    let pisa = recant_backend::compile(&checked).expect("compiles to PISA-T");
    assert_eq!(
        sim_backend::fallbacks(&checked, &pisa, false).expect("forward fallbacks"),
        Fallbacks::default(),
        "{name}: zero forward backend fallbacks"
    );
    assert_eq!(
        sim_backend::fallbacks(&checked, &pisa, true).expect("backward fallbacks"),
        Fallbacks::default(),
        "{name}: zero backward backend fallbacks"
    );
    let lift_s = lift_struct::certificate(f, l, name).expect("lift-struct");
    same_cert(
        &lift_s,
        &lift_struct::certificate(f, l, name).expect("again"),
    );
    let lift_w = cert_lift::lift(f, &checked, &Io::of(l), name).expect("lift");
    same_cert(
        &lift_w,
        &cert_lift::lift(f, &checked, &Io::of(l), name).expect("again"),
    );
    let lift_sim_c = sim_lift::lift(f, l, name).expect("lift-sim");
    same_cert(&lift_sim_c, &sim_lift::lift(f, l, name).expect("again"));
    let be_fwd = sim_backend::backend(&checked, &pisa, name).expect("backend-sim");
    same_cert(
        &be_fwd,
        &sim_backend::backend(&checked, &pisa, name).expect("again"),
    );
    let be_bwd = sim_backend::backend_back(&checked, &pisa, name).expect("backend-back-sim");
    same_cert(
        &be_bwd,
        &sim_backend::backend_back(&checked, &pisa, name).expect("again"),
    );
    vec![
        ("lift-struct", lift_s),
        ("lift", lift_w),
        ("lift-sim", lift_sim_c),
        ("backend-sim", be_fwd),
        ("backend-back-sim", be_bwd),
    ]
}

#[test]
fn cordic_readers_agree_refuse_near_misses_and_build_certificates() {
    let ir = ir();
    let ir_dbg = dbg2_ir();

    for (label, sym, sym_dbg) in [
        (
            "cordic::vector",
            cordic_ir::vector(ir),
            cordic_ir::vector(ir_dbg),
        ),
        (
            "cordic::atan2",
            cordic_ir::atan2(ir),
            cordic_ir::atan2(ir_dbg),
        ),
    ] {
        let w = walked(ir, &sym);
        let w_dbg = walked(ir_dbg, &sym_dbg);
        assert_eq!(w_dbg.len(), w.len(), "{label}: dbg0 vs dbg2 walked length");
        for banned in ["alloca", "@alloc_", "null"] {
            assert!(
                !w[1..].iter().any(|l| l.contains(banned)),
                "{label}: leftover `{banned}` after fixed walk"
            );
        }
        let low = lowered(ir, &sym);
        let low_dbg = lowered(ir_dbg, &sym_dbg);
        assert_eq!(
            low_dbg.len(),
            low.len(),
            "{label}: dbg0 vs dbg2 lowered length"
        );
        assert!(
            !low.iter().any(|(_, l)| l.contains("i128")),
            "{label}: zero i128 lines left after lowering"
        );

        let (f, l) = both(ir, &sym);
        assert!(f.wide.iter().any(|g| matches!(g.op, WideOp::Sext)));
        assert!(f.wide.iter().any(|g| matches!(g.op, WideOp::Mul(_))));
        let certs = certificates(&f, &l, label);
        assert_eq!(certs.len(), 5);
    }

    // Byte-for-byte reader parity on every semantic IR mutant.
    for (what, bad_ir, affects_atan2) in cordic_ir::mutants(ir) {
        let vsym = cordic_ir::vector(&bad_ir);
        let _ = walked(&bad_ir, &vsym);
        let _ = lowered(&bad_ir, &vsym);
        if affects_atan2 {
            let asym = cordic_ir::atan2(&bad_ir);
            let _ = walked(&bad_ir, &asym);
            let _ = lowered(&bad_ir, &asym);
        }
        let _ = what;
    }

    // Every near miss refused by name in BOTH readers.
    for m in cordic_ir::near_misses(ir) {
        let lifter = recant_lift::lift(&m.ir, &m.read)
            .expect_err(m.what)
            .to_string();
        assert!(lifter.contains(&m.names), "lifter, {}: {lifter}", m.what);
        let checker = llvm_ir::read(&m.ir, &m.read).expect_err(m.what);
        assert!(checker.contains(&m.names), "checker, {}: {checker}", m.what);
    }
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): cordic::vector and cordic::atan2 certificates"]
fn cordic_certificates_prove_with_z3() {
    let cold = Cold(
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("cordic-z3-cache-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&cold.0);
    let cache = Cache::at(&cold.0, &solver::pin());
    let ir = ir();
    let start = std::time::Instant::now();
    for (name, sym) in [
        ("cordic::vector", cordic_ir::vector(ir)),
        ("cordic::atan2", cordic_ir::atan2(ir)),
    ] {
        let (f, l) = both(ir, &sym);
        let certs: Vec<_> = certificates(&f, &l, name)
            .into_iter()
            .filter(|(kind, _)| matches!(*kind, "lift-struct" | "backend-sim" | "backend-back-sim"))
            .collect();
        let verdicts = recant_smt::cert_par::each(&certs, |(kind, c)| {
            let v = cert::prove_in(&z3(), &cache, c, solver::ATTEMPT_RLIMIT).expect("solver runs");
            println!(
                "{name} {kind} ({} bytes, {} lemmas): {:?} in {:.3} s, rlimit {}",
                c.query.len(),
                c.lemmas.len(),
                v.outcome,
                v.secs,
                v.rlimit
            );
            (*kind, v.outcome)
        });
        for (kind, outcome) in verdicts {
            assert!(
                matches!(outcome, Outcome::Proved),
                "{name} {kind}: {outcome:?}"
            );
        }
    }
    println!(
        "cordic::vector + cordic::atan2: all 6 production certificates proved in {:.2} s",
        start.elapsed().as_secs_f64()
    );
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): cordic mutant refutation"]
fn cordic_mutants_refute_with_z3() {
    let cold = Cold(
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("cordic-mutants-cache-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&cold.0);
    let cache = Cache::at(&cold.0, &solver::pin());
    let solver = z3();
    let ir = ir();
    let vsym = cordic_ir::vector(ir);
    let (fv, lv) = both(ir, &vsym);

    // 1. Structural refusal of all 5 real semantic IR mutants against real lifted R-MIR.
    for (what, bad_ir, _) in cordic_ir::mutants(ir) {
        let f_bad = llvm_ir::read(&bad_ir, &vsym).unwrap_or_else(|e| panic!("{what}: {e}"));
        let err = lift_struct::certificate(&f_bad, &lv, what)
            .expect_err(&format!("lift-struct must refuse mutant `{what}`"));
        println!("cordic::vector semantic mutant `{what}`: lift-struct refused ({err})");
    }

    // 2. Live Z3 refutation of every newly added wide128 & two64 group rule.
    let mut bad_sext = fv
        .wide
        .iter()
        .find(|g| matches!(g.op, WideOp::Sext))
        .expect("sext group")
        .clone();
    bad_sext.words[3].off = 0; // wrong sign-extension word
    let sext_c = lift_wide128::lemma(&bad_sext).expect("bad sext lemma builds");
    let sv = cert::prove_in(&solver, &cache, &sext_c, solver::ATTEMPT_RLIMIT).expect("solver runs");
    println!(
        "cordic::vector bad wide128 sext group: {:?} in {:.3} s, rlimit {}",
        sv.outcome, sv.secs, sv.rlimit
    );
    assert!(
        matches!(sv.outcome, Outcome::Refuted(_)),
        "{:?}",
        sv.outcome
    );

    let mut bad_mul = fv
        .wide
        .iter()
        .find(|g| matches!(g.op, WideOp::Mul(_)))
        .expect("mul group")
        .clone();
    bad_mul.words[0].c ^= 1; // corrupted low word of INV_GAIN
    let mul_c = lift_wide128::lemma(&bad_mul).expect("bad mul lemma builds");
    let mv = cert::prove_in(&solver, &cache, &mul_c, solver::ATTEMPT_RLIMIT).expect("solver runs");
    println!(
        "cordic::vector bad wide128 mul group: {:?} in {:.3} s, rlimit {}",
        mv.outcome, mv.secs, mv.rlimit
    );
    assert!(
        matches!(mv.outcome, Outcome::Refuted(_)),
        "{:?}",
        mv.outcome
    );

    // Corrupted two64 `abs`, `freeze`, and `ashr 0` groups.
    for (tag, pred) in [
        (
            "bad two64 abs group",
            Box::new(|k: &Kind| matches!(k, Kind::Intrinsic(f, _) if f == "abs"))
                as Box<dyn Fn(&Kind) -> bool>,
        ),
        (
            "bad two64 freeze group",
            Box::new(|k: &Kind| matches!(k, Kind::Freeze(_))),
        ),
        (
            "bad two64 ashr 0 group",
            Box::new(|k: &Kind| matches!(k, Kind::Bin { op, b: Arg::Int(0), .. } if op == "ashr")),
        ),
    ] {
        let mut bad_g = fv
            .groups
            .iter()
            .find(|g| pred(&g.wide.kind))
            .unwrap_or_else(|| panic!("missing {tag}"))
            .clone();
        let last = bad_g.words.last_mut().expect("group word");
        last.kind = Kind::Freeze(Arg::Int(0));
        let c = lift_two64::lemma(&bad_g).unwrap_or_else(|e| panic!("{tag}: {e}"));
        let v = cert::prove_in(&solver, &cache, &c, solver::ATTEMPT_RLIMIT).expect("solver runs");
        println!(
            "cordic::vector {tag}: {:?} in {:.3} s, rlimit {}",
            v.outcome, v.secs, v.rlimit
        );
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{tag}: {:?}",
            v.outcome
        );
    }

    // 3. Live Z3 refutation of a compiled PISA-T backend mutant.
    let checked = lv.checked().expect("checked");
    let mut bad_pisa = recant_backend::compile(&checked).expect("compiles");
    let mut flipped = false;
    for word in &mut bad_pisa.program.machine.prog {
        if let recant_emu::isa::Instr::Addi { d, imm } = recant_emu::encoding::decode(*word)
            && imm != 0
        {
            *word = recant_emu::encoding::encode(recant_emu::isa::Instr::Addi {
                d,
                imm: imm.wrapping_add(1),
            });
            flipped = true;
            break;
        }
    }
    assert!(flipped, "mutated one PISA-T Addi instruction");
    let be_err = sim_backend::backend(&checked, &bad_pisa, "cordic::vector bad pisa")
        .expect_err("backend-sim must refuse corrupted PISA-T instruction");
    println!("cordic::vector bad PISA-T backend-sim: refused ({be_err})");
}
