use crate::support::demangled;
use recant_smt::cert::{Certificate, Outcome, prove_in};
use recant_smt::cert_cache::Cache;
use recant_smt::llvm_ir;
use recant_smt::solver::{ATTEMPT_RLIMIT, pin};
use std::process::Command;

fn panic_lemma() -> (Certificate, String) {
    let output = Command::new(std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into()))
        .args([
            "--crate-type=lib",
            "--crate-name=scall_domain",
            "--emit=llvm-ir",
        ])
        .args(["--target", recant_lift::llvm::RUSTC_TARGET])
        .args(recant_lift::llvm::RUSTC_FLAGS)
        .args(["-o", "-"])
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/certs/scall_domain_source.rs"
        ))
        .output()
        .expect("rustc runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let ir = String::from_utf8(output.stdout).expect("LLVM IR");
    let symbols = llvm_ir::defines(&ir);
    let find = |name| {
        symbols
            .iter()
            .find(|s| demangled(s) == name)
            .expect("symbol")
    };
    let f = llvm_ir::read(&ir, find("scall_domain::entry")).expect("read fixture");
    let l = recant_lift::lift(&ir, "scall_domain::entry").expect("lift fixture");
    let cert = recant_smt::lift_struct::certificate(&f, &l, "scalar panic domain")
        .expect("check lifted call sites");
    let guarded = find("scall_domain::guarded");
    let pure = find("scall_domain::pure");
    let leaf = f.callees.iter().find(|c| c.name == *pure).unwrap();
    assert!(leaf.callees.is_empty());
    assert!(
        l.callees
            .iter()
            .find(|c| c.symbol == *pure)
            .unwrap()
            .lifted
            .panics
            .is_empty()
    );
    let lemma = cert
        .lemmas
        .into_iter()
        .find(|c| c.name == format!("{guarded}: panic correspondence"))
        .expect("guarded callee's panic lemma");
    assert!(!lemma.query.contains("panic.scall."));
    (lemma, recant_smt::llvm_scall::uf(pure))
}

#[test]
fn panic_correspondence_checks_unguarded_call_domain() {
    let (lemma, _) = panic_lemma();
    assert!(
        lemma.query.contains("(_ bv0 3)"),
        "domain failure needs a distinct stop code:\n{}",
        lemma.query
    );
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): unguarded scalar call on a panic path"]
fn dirty_unguarded_call_cannot_match_later_panic() {
    let (good, pure) = panic_lemma();
    let solver = crate::support::z3();
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("scall-domain-{}", std::process::id()));
    let cache = Cache::at(&path, &pin());
    let prove = |cert: &Certificate| {
        let at = std::time::Instant::now();
        let v = prove_in(&solver, &cache, cert, ATTEMPT_RLIMIT).expect("Z3 result");
        eprintln!(
            "{}: {:?}, {:.3}s wall",
            cert.name,
            v.outcome,
            at.elapsed().as_secs_f64()
        );
        v.outcome
    };
    assert_eq!(prove(&good), Outcome::Proved);

    let pins = format!(
        "(assert (= a0 (_ bv0 8)))\n(assert (= a1 (_ bv1 32)))\n(assert (= ({pure} a0) (_ bv0 32)))\n"
    );
    let (premises, claim) = good.query.split_once("(check-sat)\n(reset)\n").unwrap();
    let mut mutant = good.clone();
    let prepare = |query: &str| {
        let input = "(bvxor (_ bv0 32) ((_ zero_extend 24) a0))";
        assert_eq!(query.matches(input).count(), 2, "{query}");
        query.replacen(input, "(_ bv256 32)", 1)
    };
    let premises = prepare(premises);
    let claim = prepare(claim);
    mutant.name = "out-of-range scalar input on a local panic path".into();
    let (claim, _) = claim.split_once("(check-sat)\n").unwrap();
    mutant.query = format!("{premises}{pins}(check-sat)\n(reset)\n{claim}{pins}(check-sat)\n");
    assert!(matches!(prove(&mutant), Outcome::Refuted(_)));

    assert!(mutant.query.contains("(_ bv0 3)"));
    mutant.name = "legacy stop code would mask the domain violation".into();
    mutant.query = mutant.query.replace("(_ bv0 3)", "(_ bv1 3)");
    assert_eq!(prove(&mutant), Outcome::Proved);
}
