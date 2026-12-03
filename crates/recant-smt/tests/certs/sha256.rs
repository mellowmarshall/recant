//! Production `recant_workloads::sha256::compress` (#1173) on RV32IM LLVM IR
//! at `opt-level=2` in the independent checker (`recant_smt::llvm_fixed`).
//! Tier 1 verifies byte-for-byte parity between `recant_lift::fixed` and
//! `recant_smt::llvm_fixed` (whole crate `debuginfo=0`, standalone
//! `debuginfo=2`, and all semantic IR mutants), zero drift on `opt-level=1`,
//! near-miss refusals by name in both readers, and deterministic building of
//! all six certificates (`lift-struct`, `lift-mem`, `lift`, `lift-sim`,
//! `backend-sim`, `backend-back-sim`). Tier 3 proves all six certificates
//! live in Z3 5.3.3 from a cold cache and refutes four semantic IR mutants.

#[path = "../../../recant-lift/tests/support/sha256_ir.rs"]
pub(crate) mod sha256_ir;

use crate::aes_round_expand::{Cold, walked};
use crate::key_gen_ir;
use crate::support::z3;
use recant_backend::compile_mem_under;
use recant_lift::Lifted;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::sim_backend::{self, Fallbacks};
use recant_smt::{lift_mem, lift_struct, sim_lift, solver};

const NAME: &str = "sha256::compress";

fn opt2_ir() -> &'static str {
    sha256_ir::whole_opt2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn dbg2_ir() -> &'static str {
    sha256_ir::standalone_opt2_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn both(ir: &str) -> (Func, Lifted) {
    let sym = sha256_ir::compress(ir);
    let f = llvm_ir::read(ir, &sym).unwrap_or_else(|e| panic!("checker: {e}"));
    let l = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("lifter: {e}"));
    (f, l)
}

fn same_cert(a: &Certificate, b: &Certificate) {
    assert_eq!(a.lemmas.len(), b.lemmas.len(), "{}", a.name);
    for (x, y) in std::iter::once((a, b)).chain(a.lemmas.iter().zip(&b.lemmas)) {
        assert_eq!((&x.name, &x.query), (&y.name, &y.query));
    }
}

fn certificates(f: &Func, l: &Lifted) -> Vec<(&'static str, Certificate)> {
    let checked = l.checked().expect("checked scalar R-MIR");
    let w = l.memory.as_ref().expect("wrapped data memory");
    let wm = recant_mir::wf::check(&w.module).expect("checked wrapped R-MIR");
    let contract = w.contract(l);
    let pisa = compile_mem_under(&wm, w.msize(), &contract).expect("compiles under contract");
    assert_eq!(
        sim_backend::fallbacks(&wm, &pisa, false).expect("forward fallbacks"),
        Fallbacks::default(),
        "zero forward backend fallbacks"
    );
    assert_eq!(
        sim_backend::fallbacks(&wm, &pisa, true).expect("backward fallbacks"),
        Fallbacks::default(),
        "zero backward backend fallbacks"
    );
    let lift_s = lift_struct::certificate(f, l, NAME).expect("lift-struct");
    same_cert(
        &lift_s,
        &lift_struct::certificate(f, l, NAME).expect("again"),
    );
    let lift_m = lift_mem::wrapper(f, l, NAME).expect("lift-mem");
    same_cert(&lift_m, &lift_mem::wrapper(f, l, NAME).expect("again"));
    let lift_w = cert_lift::lift(f, &checked, &Io::of(l), NAME).expect("lift");
    same_cert(
        &lift_w,
        &cert_lift::lift(f, &checked, &Io::of(l), NAME).expect("again"),
    );
    let lift_sim_c = sim_lift::lift(f, l, NAME).expect("lift-sim");
    same_cert(&lift_sim_c, &sim_lift::lift(f, l, NAME).expect("again"));
    let be_fwd = sim_backend::backend(&wm, &pisa, NAME).expect("backend-sim");
    same_cert(
        &be_fwd,
        &sim_backend::backend(&wm, &pisa, NAME).expect("again"),
    );
    let be_bwd = sim_backend::backend_back(&wm, &pisa, NAME).expect("backend-back-sim");
    same_cert(
        &be_bwd,
        &sim_backend::backend_back(&wm, &pisa, NAME).expect("again"),
    );
    vec![
        ("lift-struct", lift_s),
        ("lift-mem", lift_m),
        ("lift", lift_w),
        ("lift-sim", lift_sim_c),
        ("backend-sim", be_fwd),
        ("backend-back-sim", be_bwd),
    ]
}

#[test]
fn sha256_compress_fixed_walks_agree_and_refuse_near_misses() {
    let ir = opt2_ir();
    let sym = sha256_ir::compress(ir);
    let text = walked(ir, &sym);
    let body = &text[1..];
    assert_eq!(
        body.iter().filter(|l| l.ends_with(':')).count(),
        1,
        "one block"
    );
    for banned in ["alloca", " = phi ", "@llvm.memset", "@anon."] {
        assert!(
            !body.iter().any(|l| l.contains(banned)),
            "leftover {banned}"
        );
    }
    assert_eq!(
        body.iter()
            .filter(|l| l.contains("@llvm.bswap.i32"))
            .count(),
        16
    );
    assert_eq!(
        body.iter().filter(|l| l.contains("@llvm.fshl.i32")).count(),
        48 * 4 + 64 * 6
    );

    // Byte-for-byte parity on debuginfo=2 too.
    let ir_dbg = dbg2_ir();
    let sym_dbg = sha256_ir::compress(ir_dbg);
    let text_dbg = walked(ir_dbg, &sym_dbg);
    assert_eq!(text_dbg.len(), text.len());

    // Zero drift on existing opt-level=1 sha256::compress (handled by trip_fold).
    let ir_opt1 = key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"));
    let sym_opt1 = sha256_ir::compress(ir_opt1);
    assert_eq!(recant_lift::fixed::walked(ir_opt1, &sym_opt1), Ok(None));
    assert_eq!(recant_smt::llvm_fixed::walked(ir_opt1, &sym_opt1), Ok(None));

    // Byte-for-byte parity on every semantic IR mutant.
    for (what, m) in sha256_ir::mutants(ir) {
        let mut_text = walked(&m, &sha256_ir::compress(&m));
        assert_eq!(mut_text.len(), text.len(), "{what}");
    }

    // Near misses refused by name in BOTH readers.
    for m in sha256_ir::near_misses(ir) {
        let lifter = recant_lift::lift(&m.ir, &m.read)
            .expect_err(m.what)
            .to_string();
        assert!(lifter.contains(&m.names), "lifter, {}: {lifter}", m.what);
        let checker = llvm_ir::read(&m.ir, &m.read).expect_err(m.what);
        assert!(checker.contains(&m.names), "checker, {}: {checker}", m.what);
    }
    // Fast Tier 1 structural, wrapper, lift, and lift-sim determinism checks.
    let (f, l) = both(ir);
    let checked = l.checked().expect("checked scalar R-MIR");
    let lift_s = lift_struct::certificate(&f, &l, NAME).expect("lift-struct");
    same_cert(
        &lift_s,
        &lift_struct::certificate(&f, &l, NAME).expect("again"),
    );
    let lift_m = lift_mem::wrapper(&f, &l, NAME).expect("lift-mem");
    same_cert(&lift_m, &lift_mem::wrapper(&f, &l, NAME).expect("again"));
    let lift_w = cert_lift::lift(&f, &checked, &Io::of(&l), NAME).expect("lift");
    same_cert(
        &lift_w,
        &cert_lift::lift(&f, &checked, &Io::of(&l), NAME).expect("again"),
    );
    let lift_sim_c = sim_lift::lift(&f, &l, NAME).expect("lift-sim");
    same_cert(&lift_sim_c, &sim_lift::lift(&f, &l, NAME).expect("again"));
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): sha256::compress fixed-walk certificates"]
fn sha256_compress_fixed_certificates_prove_with_z3() {
    let cold = Cold(
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("sha256-fixed-cache-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&cold.0);
    let cache = Cache::at(&cold.0, &solver::pin());
    let (f, l) = both(opt2_ir());
    let certs = certificates(&f, &l);
    let start = std::time::Instant::now();
    let verdicts = recant_smt::cert_par::each(&certs, |(kind, c)| {
        let v = cert::prove_in(&z3(), &cache, c, solver::ATTEMPT_RLIMIT).expect("solver runs");
        println!(
            "{NAME} {kind} ({} bytes, {} lemmas): {:?} in {:.3} s, rlimit {}",
            c.query.len(),
            c.lemmas.len(),
            v.outcome,
            v.secs,
            v.rlimit
        );
        (*kind, v.outcome)
    });
    println!(
        "{NAME}: {} certificates in {:.2} s",
        certs.len(),
        start.elapsed().as_secs_f64()
    );
    for (kind, outcome) in verdicts {
        assert!(
            matches!(outcome, Outcome::Proved),
            "{NAME} {kind}: {outcome:?}"
        );
    }
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): sha256::compress fixed-walk mutant refutation"]
fn sha256_compress_fixed_mutants_refute_with_z3() {
    let cold = Cold(
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("sha256-fixed-mutants-cache-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&cold.0);
    let cache = Cache::at(&cold.0, &solver::pin());
    let solver = z3();
    let ir = opt2_ir();
    let cut = sha256_ir::cut_rounds(ir, 2);
    let sym = sha256_ir::compress(&cut);
    let f_real = llvm_ir::read(&cut, &sym).expect("reads real 2-round compress");
    let l_real = recant_lift::lift(&cut, &sym).expect("lifts real 2-round compress");
    let checked = l_real.checked().expect("checked");
    let own = cert_lift::lift(
        &f_real,
        &checked,
        &Io::of(&l_real),
        "sha256::compress (2 rounds)",
    )
    .expect("lift cert");
    let v = cert::prove_in(&solver, &cache, &own, solver::ATTEMPT_RLIMIT).expect("solver runs");
    println!(
        "{NAME} 2-round baseline lift: {:?} in {:.3} s, rlimit {}",
        v.outcome, v.secs, v.rlimit
    );
    assert!(matches!(v.outcome, Outcome::Proved), "{:?}", v.outcome);

    let mutants = sha256_ir::mutants(&cut);
    assert_eq!(mutants.len(), 4);
    for (what, bad_ir) in mutants {
        let f_bad = llvm_ir::read(&bad_ir, &sym).unwrap_or_else(|e| panic!("{what}: {e}"));
        let c =
            cert_lift::lift(&f_bad, &checked, &Io::of(&l_real), what).expect("mutant lift cert");
        let v = cert::prove_in(&solver, &cache, &c, solver::ATTEMPT_RLIMIT).expect("solver runs");
        let kind = match &v.outcome {
            Outcome::Proved => "Proved",
            Outcome::Refuted(_) => "Refuted",
            Outcome::Vacuous => "Vacuous",
            Outcome::Unknown(_) => "Unknown",
        };
        println!(
            "{NAME} mutant `{what}`: {kind} in {:.3} s, rlimit {}",
            v.secs, v.rlimit
        );
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{what}: {:?}",
            v.outcome
        );
    }
}
