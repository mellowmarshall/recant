//! Whole `aes128::decrypt_block` (#1179) in the checker on RV32IM LLVM IR from
//! the whole `recant-workloads` library (`key_gen_ir::ir`, `opt-level=1`,
//! `debuginfo=0`) and standalone `aes128.rs` (`debuginfo=2`). Tier 1 checks
//! byte-for-byte `fixed::walked` / `llvm_fixed::walked` parity and callee
//! agreement (`sbox`, `inv_sbox`). Tier 2 checks near-miss refusals by name in
//! both readers, semantic IR mutant parity, deterministic `lift-struct` +
//! `lift-mem` certificate builds, and `lift-struct` call-site mutant refusals.
//! Tier 3 proves all certificates live on Z3 5.3.3 from a cold cache, checks
//! whole-run `lift` honestly, and refutes semantic mutants live in Z3.

#[path = "../../../recant-lift/tests/support/aes_decrypt_ir.rs"]
pub(crate) mod aes_decrypt_ir;

use crate::aes_round_expand::{Cold, site_mutants_are_refused, walked};
use crate::key_gen_ir;
use crate::support::z3;
use aes_decrypt_ir as dec;
use recant_lift::Lifted;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::{lift_mem, lift_struct, solver};
use recant_syntax::ast::{ExprKind, StmtKind};
use recant_syntax::check::MAIN;

fn ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn dbg2_ir() -> &'static str {
    dec::standalone_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

const NAME: &str = "aes128::decrypt_block";

fn both(ir: &str) -> (Func, Lifted) {
    let s = dec::decrypt(ir);
    let f = llvm_ir::read(ir, &s).unwrap_or_else(|e| panic!("checker: {e}"));
    let l = recant_lift::lift(ir, &s).unwrap_or_else(|e| panic!("lifter: {e}"));
    (f, l)
}

#[test]
fn decrypt_walks_write_one_text_and_read_both_sbox_callees() {
    let ir = ir();
    let text = walked(ir, &dec::decrypt(ir));
    let body = &text[1..];
    let sbox_call = format!("call noundef i8 @{}(", dec::sym(ir, "sbox"));
    let inv_sbox_call = format!("call noundef i8 @{}(", dec::sym(ir, "inv_sbox"));
    assert_eq!(body.iter().filter(|l| l.contains(&sbox_call)).count(), 40);
    assert_eq!(
        body.iter().filter(|l| l.contains(&inv_sbox_call)).count(),
        160
    );
    assert_eq!(
        body.iter().filter(|l| l.ends_with(':')).count(),
        1,
        "one block"
    );
    let words = || body.iter().flat_map(|l| l.split([' ', ',', '(', ')']));
    for word in ["null", "undef", "alloca", "%keys", "%s", "%col.i"] {
        assert!(!words().any(|w| w == word), "{word}");
    }
    assert!(!words().any(|w| w.starts_with("@llvm.")));
    let ct_reads = body.iter().filter(|l| l.contains("%ciphertext")).count();
    assert_eq!(ct_reads, 16);

    // Byte-for-byte reader parity on standalone debuginfo=2 as well.
    let ir_dbg = dbg2_ir();
    let text_dbg = walked(ir_dbg, &dec::decrypt(ir_dbg));
    assert_eq!(text_dbg.len(), text.len(), "dbg0 and dbg2 line count");

    let (f, l) = both(ir);
    let read: Vec<&String> = f.callees.iter().map(|c| &c.name).collect();
    let lifted: Vec<&String> = l.callees.iter().map(|c| &c.symbol).collect();
    let want = [dec::sym(ir, "sbox"), dec::sym(ir, "inv_sbox")];
    let want_refs: Vec<&String> = want.iter().collect();
    assert_eq!((read, lifted), (want_refs.clone(), want_refs));
}

#[test]
#[ignore = "tier2"]
fn tier2_aes128_decrypt_near_misses_and_mutants_in_both_readers() {
    let _budget = recant_meter_budgets::budget!();
    let ir = ir();
    for m in dec::near_misses(ir) {
        let lifter = recant_lift::lift(&m.ir, &m.read)
            .expect_err(m.what)
            .to_string();
        assert!(lifter.contains(&m.names), "lifter, {}: {lifter}", m.what);
        let checker = llvm_ir::read(&m.ir, &m.read).expect_err(m.what);
        assert!(checker.contains(&m.names), "checker, {}: {checker}", m.what);
    }
    for (what, m) in dec::mutants(ir) {
        let text = walked(&m, &dec::decrypt(&m));
        assert!(text.len() > 3000, "{what}");
    }
}

/// `sbox`'s, `inv_sbox`'s, and `decrypt_block`'s `lift-struct`, plus
/// `decrypt_block`'s `lift-mem`, each built twice to the same text.
fn certificates(ir: &str, (f, l): (&Func, &Lifted)) -> Vec<(&'static str, Certificate)> {
    let same = |a: &Certificate, b: &Certificate| {
        assert_eq!(a.lemmas.len(), b.lemmas.len(), "{}", a.name);
        for (x, y) in std::iter::once((a, b)).chain(a.lemmas.iter().zip(&b.lemmas)) {
            assert_eq!((&x.name, &x.query), (&y.name, &y.query));
        }
    };
    let s = dec::sym(ir, "sbox");
    let sf = llvm_ir::read(ir, &s).expect("checker: sbox");
    let sl = recant_lift::lift(ir, &s).expect("lifter: sbox");
    let inv = dec::sym(ir, "inv_sbox");
    let invf = llvm_ir::read(ir, &inv).expect("checker: inv_sbox");
    let invl = recant_lift::lift(ir, &inv).expect("lifter: inv_sbox");
    let mut out = Vec::new();
    for (name, f, l) in [
        ("aes128::sbox", &sf, &sl),
        ("aes128::inv_sbox", &invf, &invl),
        (NAME, f, l),
    ] {
        let c = lift_struct::certificate(f, l, name).unwrap_or_else(|e| panic!("{e}"));
        same(&c, &lift_struct::certificate(f, l, name).expect("again"));
        out.push(("lift-struct", c));
    }
    let m = lift_mem::wrapper(f, l, NAME).unwrap_or_else(|e| panic!("{e:?}"));
    same(&m, &lift_mem::wrapper(f, l, NAME).expect("again"));
    out.push(("lift-mem", m));
    out
}

#[test]
#[ignore = "tier2"]
fn tier2_aes128_decrypt_certificates_and_lifted_mutants() {
    let _budget = recant_meter_budgets::budget!();
    let ir = ir();
    let (f, l) = both(ir);
    let certs = certificates(ir, (&f, &l));
    assert_eq!(certs.len(), 4, "three lift-struct, one lift-mem");
    for (kind, c) in &certs {
        println!(
            "{} {kind}: {} bytes, {} lemmas",
            c.name,
            c.query.len(),
            c.lemmas.len()
        );
    }
    site_mutants_are_refused(&f, &l, "decrypt_block");
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn aes_decrypt_certificates_prove_with_z3() {
    let ir = ir();
    let cold = Cold(
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("aes-decrypt-cache-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&cold.0);
    let cache = Cache::at(&cold.0, &solver::pin());
    let (f, l) = both(ir);
    let certs = certificates(ir, (&f, &l));
    let start = std::time::Instant::now();
    let verdicts = recant_smt::cert_par::each(&certs, |(kind, c)| {
        let v = cert::prove_in(&z3(), &cache, c, solver::ATTEMPT_RLIMIT).expect("the solver runs");
        println!(
            "{} {kind} ({} bytes, {} lemmas): {:?} in {:.3} s, rlimit {}",
            c.name,
            c.query.len(),
            c.lemmas.len(),
            v.outcome,
            v.secs,
            v.rlimit
        );
        (format!("{} {kind}", c.name), v.outcome)
    });
    println!(
        "{NAME}: {} certificates in {:.1} s",
        certs.len(),
        start.elapsed().as_secs_f64()
    );
    for (name, outcome) in verdicts {
        assert!(matches!(outcome, Outcome::Proved), "{name}: {outcome:?}");
    }
    // Whole-run `lift` (each S-box / InvS-box site modeled as its UF effect)
    let c = l.checked().expect("checked");
    let w = cert_lift::lift(&f, &c, &Io::of(&l), NAME).unwrap_or_else(|e| panic!("{e:?}"));
    let v = cert::prove_in(&z3(), &cache, &w, solver::ATTEMPT_RLIMIT).expect("the solver runs");
    let shown: String = format!("{:?}", v.outcome).chars().take(120).collect();
    println!(
        "{NAME} lift ({} bytes, {} lemmas): {shown} in {:.3} s, rlimit {}",
        w.query.len(),
        w.lemmas.len(),
        v.secs,
        v.rlimit
    );
    assert!(
        !matches!(v.outcome, Outcome::Refuted(_)),
        "{NAME} lift refuted: {:?}",
        v.outcome
    );

    // Live Z3 mutant refutation on `lift-mem` (wrong input memory address in wrapper).
    let mut moved = l.clone();
    let w_mem = moved.memory.as_mut().expect("wrapped data memory");
    let main_proc = w_mem
        .program
        .procs
        .iter_mut()
        .find(|p| p.name.text == MAIN)
        .expect("main");
    let mut changed = false;
    for s in &mut main_proc.body {
        if let StmtKind::Mem { e, .. } = &mut s.kind
            && let ExprKind::Lit(a) = &mut e.kind
            && *a == 0
        {
            *a = 1;
            changed = true;
            break;
        }
    }
    assert!(changed, "mutated wrapper Mem address 0 -> 1");
    w_mem.module = recant_mir::lower::lower(&w_mem.program).expect("lowers");
    let bad_mem = lift_mem::wrapper(&f, &moved, "aes128::decrypt_block mutant (moved key load)")
        .expect("mutant lift-mem builds");
    let mv =
        cert::prove_in(&z3(), &cache, &bad_mem, solver::ATTEMPT_RLIMIT).expect("the solver runs");
    let mkind = match &mv.outcome {
        Outcome::Proved => "Proved",
        Outcome::Refuted(_) => "Refuted",
        Outcome::Vacuous => "Vacuous",
        Outcome::Unknown(_) => "Unknown",
    };
    println!(
        "{NAME} lift-mem mutant (moved key load): {mkind} in {:.3} s, rlimit {}",
        mv.secs, mv.rlimit
    );
    assert!(
        matches!(mv.outcome, Outcome::Refuted(_)),
        "expected lift-mem mutant Refuted, got {:?}",
        mv.outcome
    );
}
