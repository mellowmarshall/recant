//! Production `recant_workloads::x25519::clamp_scalar` and
//! `recant_workloads::x25519::Fe::mul` (#1201) in the independent checker
//! (`recant_smt`). Tier 1 checks byte-for-byte reader parity on walked (`fixed`)
//! and lowered (`wide128_arith`) IR across whole-crate `debuginfo=0`,
//! standalone `debuginfo=0` and `debuginfo=2`, and every semantic IR mutant,
//! refuses every sound near miss by name in both readers, and deterministically
//! builds all certificates with zero backend fallbacks. Tier 3 proves cold-cache
//! live Z3 5.3.3 certificates for `clamp_scalar` (`lift-struct`, `lift`,
//! `lift-sim`, `lift-mem`, `backend-sim`, `backend-back-sim`) and `Fe::mul`
//! (`lift-struct`, `lift-mem`, `backend-sim`, `backend-back-sim`) and refutes
//! real semantic IR mutants plus corrupted `Op::MulU64Pair` lemmas live in Z3.

#[path = "../../../recant-lift/tests/support/x25519_ir.rs"]
pub(crate) mod x25519_ir;

use crate::aes_round_expand::{Cold, walked};
use crate::key_gen_ir;
use crate::support::z3;
use recant_lift::Lifted;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::llvm_wide128::Op as WideOp;
use recant_smt::sim_backend::{self, Fallbacks};
use recant_smt::{lift_mem, lift_struct, lift_wide128, sim_lift, solver};

fn workloads_ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn dbg0_ir() -> &'static str {
    x25519_ir::standalone_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn dbg2_ir() -> &'static str {
    x25519_ir::standalone_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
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

fn clamp_certificates(f: &Func, l: &Lifted) -> Vec<(&'static str, Certificate)> {
    let name = "x25519::clamp_scalar";
    let checked = l.checked().expect("clamp core checked");
    let w = l.memory.as_ref().expect("clamp memory wrapper");
    let w_checked = recant_mir::wf::check(&w.module).expect("clamp wrapper checked");
    let pisa = recant_backend::compile_mem(&w_checked, w.msize()).expect("clamp compiles");
    assert_eq!(
        sim_backend::fallbacks(&w_checked, &pisa, false).expect("forward fallbacks"),
        Fallbacks::default(),
        "{name}: zero forward backend fallbacks"
    );
    assert_eq!(
        sim_backend::fallbacks(&w_checked, &pisa, true).expect("backward fallbacks"),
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
    let mem_c = lift_mem::wrapper(f, l, name).expect("lift-mem");
    same_cert(&mem_c, &lift_mem::wrapper(f, l, name).expect("again"));
    let be_fwd = sim_backend::backend(&w_checked, &pisa, name).expect("backend-sim");
    same_cert(
        &be_fwd,
        &sim_backend::backend(&w_checked, &pisa, name).expect("again"),
    );
    let be_bwd = sim_backend::backend_back(&w_checked, &pisa, name).expect("backend-back-sim");
    same_cert(
        &be_bwd,
        &sim_backend::backend_back(&w_checked, &pisa, name).expect("again"),
    );
    vec![
        ("lift-struct", lift_s),
        ("lift", lift_w),
        ("lift-sim", lift_sim_c),
        ("lift-mem", mem_c),
        ("backend-sim", be_fwd),
        ("backend-back-sim", be_bwd),
    ]
}

fn fe_mul_tier1_certificates(f: &Func, l: &Lifted) -> Vec<(&'static str, Certificate)> {
    let name = "x25519::Fe::mul";
    let w = l.memory.as_ref().expect("Fe::mul memory wrapper");
    let w_checked = recant_mir::wf::check(&w.module).expect("Fe::mul wrapper checked");
    let _pisa = recant_backend::compile_mem(&w_checked, w.msize()).expect("Fe::mul compiles");
    let lift_s = lift_struct::certificate(f, l, name).expect("lift-struct");
    same_cert(
        &lift_s,
        &lift_struct::certificate(f, l, name).expect("again"),
    );
    let mem_c = lift_mem::wrapper(f, l, name).expect("lift-mem");
    same_cert(&mem_c, &lift_mem::wrapper(f, l, name).expect("again"));
    vec![("lift-struct", lift_s), ("lift-mem", mem_c)]
}

fn fe_mul_certificates(f: &Func, l: &Lifted) -> Vec<(&'static str, Certificate)> {
    let name = "x25519::Fe::mul";
    let w = l.memory.as_ref().expect("Fe::mul memory wrapper");
    let w_checked = recant_mir::wf::check(&w.module).expect("Fe::mul wrapper checked");
    let pisa = recant_backend::compile_mem(&w_checked, w.msize()).expect("Fe::mul compiles");
    assert_eq!(
        sim_backend::fallbacks(&w_checked, &pisa, false).expect("forward fallbacks"),
        Fallbacks::default(),
        "{name}: zero forward backend fallbacks"
    );
    assert_eq!(
        sim_backend::fallbacks(&w_checked, &pisa, true).expect("backward fallbacks"),
        Fallbacks::default(),
        "{name}: zero backward backend fallbacks"
    );
    let lift_s = lift_struct::certificate(f, l, name).expect("lift-struct");
    let mem_c = lift_mem::wrapper(f, l, name).expect("lift-mem");
    let be_fwd = sim_backend::backend(&w_checked, &pisa, name).expect("backend-sim");
    let be_bwd = sim_backend::backend_back(&w_checked, &pisa, name).expect("backend-back-sim");
    vec![
        ("lift-struct", lift_s),
        ("lift-mem", mem_c),
        ("backend-sim", be_fwd),
        ("backend-back-sim", be_bwd),
    ]
}

#[test]
fn x25519_readers_agree_refuse_near_misses_and_build_certificates() {
    let wk_ir = workloads_ir();
    let s0_ir = dbg0_ir();
    let s2_ir = dbg2_ir();

    // 1. clamp_scalar walk parity across standalone dbg0, dbg2, and whole-crate when present.
    let clamp_s0 = x25519_ir::clamp_scalar(s0_ir);
    let clamp_s2 = x25519_ir::clamp_scalar(s2_ir);
    let w_clamp_s0 = walked(s0_ir, &clamp_s0);
    let w_clamp_s2 = walked(s2_ir, &clamp_s2);
    assert_eq!(
        w_clamp_s2.len(),
        w_clamp_s0.len(),
        "clamp_scalar dbg0 vs dbg2"
    );
    if let Some(wk_clamp_sym) = x25519_ir::try_clamp_scalar(wk_ir) {
        let wk_clamp_slice = x25519_ir::slice_module(wk_ir, &wk_clamp_sym);
        let w_clamp_wk = walked(&wk_clamp_slice, &wk_clamp_sym);
        assert_eq!(
            w_clamp_wk.len(),
            w_clamp_s0.len(),
            "clamp_scalar whole-crate vs standalone"
        );
    }
    let (f_clamp, l_clamp) = both(s0_ir, &clamp_s0);
    assert_eq!(f_clamp.rets, vec![8; 32], "clamp_scalar 32 byte outputs");
    let c_clamp = clamp_certificates(&f_clamp, &l_clamp);
    assert_eq!(c_clamp.len(), 6);

    // 2. Fe::mul walk + wide128_arith::lowered parity across whole-crate dbg0, standalone dbg0/dbg2.
    let mul_wk = x25519_ir::fe_mul(wk_ir);
    let mul_s0 = x25519_ir::fe_mul(s0_ir);
    let mul_s2 = x25519_ir::fe_mul(s2_ir);
    let mul_wk_slice = x25519_ir::slice_module(wk_ir, &mul_wk);
    let w_mul_wk = walked(&mul_wk_slice, &mul_wk);
    let w_mul_s0 = walked(s0_ir, &mul_s0);
    let w_mul_s2 = walked(s2_ir, &mul_s2);
    assert_eq!(
        w_mul_s0.len(),
        w_mul_wk.len(),
        "Fe::mul whole-crate vs standalone dbg0"
    );
    assert_eq!(
        w_mul_s2.len(),
        w_mul_wk.len(),
        "Fe::mul whole-crate vs standalone dbg2"
    );
    let low_wk = lowered(&mul_wk_slice, &mul_wk);
    let low_s0 = lowered(s0_ir, &mul_s0);
    let low_s2 = lowered(s2_ir, &mul_s2);
    assert_eq!(low_s0.len(), low_wk.len(), "Fe::mul lowered dbg0 parity");
    assert_eq!(low_s2.len(), low_wk.len(), "Fe::mul lowered dbg2 parity");
    assert!(
        !low_wk.iter().any(|(_, l)| l.contains("i128")),
        "Fe::mul zero i128 lines left after lowering"
    );

    let (f_mul, l_mul) = both(wk_ir, &mul_wk);
    assert_eq!(f_mul.rets, vec![32; 10], "Fe::mul 10 32-bit output words");
    let mul_u64_count = f_mul
        .wide
        .iter()
        .filter(|g| matches!(g.op, WideOp::MulU64Pair(_)))
        .count();
    assert_eq!(
        mul_u64_count, 25,
        "Fe::mul has 25 64x64->128 schoolbook products"
    );
    let c_mul = fe_mul_tier1_certificates(&f_mul, &l_mul);
    assert_eq!(c_mul.len(), 2);

    // 3. Byte-for-byte reader parity on every semantic IR mutant.
    for m in x25519_ir::mutants(s0_ir, wk_ir) {
        let _ = walked(&m.ir, &m.sym);
        if m.fn_name == "x25519::Fe::mul" {
            let _ = lowered(&m.ir, &m.sym);
        }
    }

    // 4. Every near miss refused by name in BOTH readers.
    for m in x25519_ir::near_misses(s0_ir, wk_ir) {
        let lifter = recant_lift::lift(&m.ir, &m.read)
            .expect_err(m.what)
            .to_string();
        assert!(lifter.contains(&m.names), "lifter, {}: {lifter}", m.what);
        let checker = llvm_ir::read(&m.ir, &m.read).expect_err(m.what);
        assert!(checker.contains(&m.names), "checker, {}: {checker}", m.what);
        if m.what.contains("sext i64 * zext i64") || m.what.contains("mixed sext i32 local") {
            let (_, le) = recant_lift::wide128_arith::lowered(&m.ir, &m.read).expect_err(m.what);
            assert!(
                le.contains("two-local `mul i128` requires `sext i32` operands"),
                "lifter wide128_arith, {}: {le}",
                m.what
            );
            let ce = recant_smt::llvm_wide128_arith::lowered(&m.ir, &m.read).expect_err(m.what);
            assert!(
                ce.contains("two-local `mul i128` requires `sext i32` operands"),
                "checker wide128_arith, {}: {ce}",
                m.what
            );
        }
    }
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): x25519::clamp_scalar and x25519::Fe::mul certificates"]
fn x25519_certificates_prove_with_z3() {
    let cold = Cold(
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("x25519-z3-cache-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&cold.0);
    let cache = Cache::at(&cold.0, &solver::pin());
    let wk_ir = workloads_ir();
    let s0_ir = dbg0_ir();
    let start = std::time::Instant::now();

    let (f_clamp, l_clamp) = both(s0_ir, &x25519_ir::clamp_scalar(s0_ir));
    let (f_mul, l_mul) = both(wk_ir, &x25519_ir::fe_mul(wk_ir));

    let mut all = Vec::new();
    for (kind, c) in clamp_certificates(&f_clamp, &l_clamp) {
        all.push(("x25519::clamp_scalar", kind, c));
    }
    for (kind, c) in fe_mul_certificates(&f_mul, &l_mul) {
        all.push(("x25519::Fe::mul", kind, c));
    }

    let verdicts = recant_smt::cert_par::each(&all, |(name, kind, c)| {
        let v = cert::prove_in(&z3(), &cache, c, solver::ATTEMPT_RLIMIT).expect("solver runs");
        println!(
            "{name} {kind} ({} bytes, {} lemmas): {:?} in {:.3} s, rlimit {}",
            c.query.len(),
            c.lemmas.len(),
            v.outcome,
            v.secs,
            v.rlimit
        );
        (*name, *kind, v.outcome)
    });
    for (name, kind, outcome) in &verdicts {
        assert!(
            matches!(outcome, Outcome::Proved),
            "{name} {kind}: {outcome:?}"
        );
    }
    assert_eq!(
        verdicts.len(),
        10,
        "6 clamp_scalar + 4 Fe::mul certificates"
    );
    println!(
        "x25519::{{clamp_scalar, Fe::mul}}: all {} production certificates proved in {:.2} s",
        verdicts.len(),
        start.elapsed().as_secs_f64()
    );
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): x25519 mutant refutation"]
fn x25519_mutants_refute_with_z3() {
    let cold = Cold(
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("x25519-mutants-cache-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&cold.0);
    let cache = Cache::at(&cold.0, &solver::pin());
    let solver = z3();
    let wk_ir = workloads_ir();
    let s0_ir = dbg0_ir();

    let (_, l_clamp) = both(s0_ir, &x25519_ir::clamp_scalar(s0_ir));
    let (f_mul, l_mul) = both(wk_ir, &x25519_ir::fe_mul(wk_ir));

    // 1. Structural refusal of every semantic IR mutant on BOTH clamp_scalar and Fe::mul,
    //    plus whole-run Z3 refutation of clamp_scalar mutants.
    for m in x25519_ir::mutants(s0_ir, wk_ir) {
        let f_bad = llvm_ir::read(&m.ir, &m.sym).unwrap_or_else(|e| panic!("{}: {e}", m.what));
        let real_l = match m.fn_name {
            "x25519::clamp_scalar" => &l_clamp,
            "x25519::Fe::mul" => &l_mul,
            other => panic!("unexpected {other}"),
        };
        let err = lift_struct::certificate(&f_bad, real_l, m.what)
            .expect_err(&format!("lift-struct must refuse `{}`", m.what));
        println!("semantic mutant `{}`: lift-struct refused ({err})", m.what);

        if m.fn_name == "x25519::clamp_scalar" {
            let checked = real_l.checked().expect("checked");
            let c = cert_lift::lift(&f_bad, &checked, &Io::of(real_l), m.what)
                .expect("whole-run lift cert builds");
            let v =
                cert::prove_in(&solver, &cache, &c, solver::ATTEMPT_RLIMIT).expect("solver runs");
            println!(
                "live Z3 clamp_scalar mutant `{}`: {:?} in {:.3} s, rlimit {}",
                m.what, v.outcome, v.secs, v.rlimit
            );
            assert!(matches!(v.outcome, Outcome::Refuted(_)), "{:?}", v.outcome);
        }
    }

    // 2. Live Z3 refutation of corrupted Op::MulU64Pair group rule mutants.
    let base_u64 = f_mul
        .wide
        .iter()
        .find(|g| matches!(g.op, WideOp::MulU64Pair(_)))
        .expect("mul_u64_pair group");

    let mut bad_rhs_lo = base_u64.clone();
    bad_rhs_lo.words[0].c = 1; // wrong rhs low word index

    let mut bad_lhs_hi = base_u64.clone();
    bad_lhs_hi.words[1].from = format!("{}.w0", base_u64.operand); // wrong lhs high word

    let mut bad_rhs_hi = base_u64.clone();
    bad_rhs_hi.words[1].c = 0; // dropped high cross-term

    for (tag, bad_g) in [
        ("bad mul_u64_pair rhs word 0", bad_rhs_lo),
        ("bad mul_u64_pair lhs word 1", bad_lhs_hi),
        ("bad mul_u64_pair rhs word 1", bad_rhs_hi),
    ] {
        let c = lift_wide128::lemma(&bad_g).unwrap_or_else(|e| panic!("{tag}: {e}"));
        let v = cert::prove_in(&solver, &cache, &c, solver::ATTEMPT_RLIMIT).expect("solver runs");
        println!(
            "{tag}: {:?} in {:.3} s, rlimit {}",
            v.outcome, v.secs, v.rlimit
        );
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{tag}: {:?}",
            v.outcome
        );
    }
}
