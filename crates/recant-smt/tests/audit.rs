//! The audit run of the certificate cache (#160, scripts/ship/tiers.md):
//! every decided output (answers and values) kept under the tools directory
//! (`recant_smt::cert_cache`) is run again from its kept query, with no
//! cache, and must be the same. It is its own test binary, so the solver
//! suite (`--test certs -- --ignored --skip opt_in_`) never runs it; run it by hand after
//! a solver run:
//! `cargo test -p recant-smt --test audit -- --ignored --nocapture`.

use recant_smt::cert_cache::Cache;
use recant_smt::cert_cache_audit::audit;
use recant_smt::solver::Z3;

/// The solver runs at once.
const THREADS: usize = 4;

#[test]
#[ignore = "audit: reruns every kept answer of the certificate cache"]
fn audit_every_kept_answer() {
    let z3 = Z3::from_env().unwrap_or_else(|e| panic!("{e}"));
    let cache = Cache::standard();
    let a = audit(&z3, &cache, THREADS).unwrap_or_else(|e| panic!("{e}"));
    println!(
        "audit: {}: {} decided entries run again ({} of them models), {} undecided, {} of another checker or pin, {} corrupt",
        cache.dir().display(),
        a.rerun,
        a.models,
        a.undecided,
        a.stale,
        a.corrupt
    );
    assert!(
        a.failed.is_empty(),
        "outputs the solver does not give: {:#?}",
        a.failed
    );
    assert!(
        a.rerun > 0,
        "no decided entry to audit: run the solver suite first"
    );
}
