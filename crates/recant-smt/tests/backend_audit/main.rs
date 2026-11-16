//! The audit run's cross-check of the structural backend check (#170,
//! scripts/ship/tiers.md): on every compiled program (each example
//! procedure as `main`, each lifted function), the structural check
//! passes, and so do the certificates it stands in for in the solver
//! suite: `backend-sim` with every word run by the encoding (no
//! statement span), and, for each program slice 1's encoder takes (no
//! loop, no recursion), the whole-function `backend` and `backend-back`;
//! and the lift: the whole-function `lift` of each loop-free function and
//! `lift-sim` of each lifted function with a loop (#178, #180); and the
//! gaps fixture's whole-run backend forms against their simulation forms
//! (#196).
//! It is its own test binary, so the solver suite (its command:
//! scripts/ship/tiers.md) never runs it; run it by hand:
//! `cargo test -p recant-smt --test backend_audit -- --ignored --nocapture`.

#[allow(dead_code)]
#[path = "../certs/support.rs"]
mod support;

use recant_mir::ir::Dir;
use recant_mir::wf;
use recant_smt::backend_cert;
use recant_smt::backend_struct::check;
use recant_smt::cert::{Certificate, Claim, Outcome, prove};
use recant_smt::lift_struct;
use recant_smt::rmir::{self, Target};
use recant_smt::sim_backend::{backend_back_words, backend_words};
use recant_smt::smtlib::{Script, Sort};
use recant_smt::solver::Z3;
use support::{compiled_examples, compiled_lifted};

/// The target of the IR every audit test reads: the host's, x86-64
/// (`recant_lift::llvm::HOST_TARGET`).
const HOST: &str = "x86_64";

/// Does slice 1's encoder take `main` of `c` (no loop, no recursion)?
fn loop_free(c: &recant_mir::wf::Checked) -> bool {
    let mut s = Script::new();
    let x: Vec<String> = (0..c.module().vars.len())
        .map(|i| s.declare(&format!("x{i}"), Sort::Bv(32)))
        .collect();
    rmir::encode(&mut s, c, Target::Main, Dir::Forward, &x).is_ok()
}

/// The whole-function certificates of the structural backend check's
/// cross-check that are undecided at the attempt limit, with their
/// measured answer (#556): each must stay undecided (an entry that is
/// proved or refuted, or whose certificate is not built, is an error),
/// and every other certificate must prove.
const UNDECIDED_BACKEND: &[(&str, Claim, &str)] = &[
    (
        "lifted kernels::ops_signed",
        Claim::Backend,
        "its exact form answers [\"sat\", \"unknown\"] at the whole attempt limit (rlimit 100,000,000 spent, 40.8 s on logan-MS-7C56; 88,889 bytes, no lemmas; main e096f27); its products' abstract form does not prove it either. The repair: #525's lemmas of ops_signed's products",
    ),
    (
        "lifted kernels::ops_signed",
        Claim::BackendBack,
        "[\"sat\", \"unknown\"] at the attempt limit (the cache's answer on main e096f27, #556); the products of ops_signed, as its Backend. The repair: #525's product lemmas",
    ),
    (
        "lifted kernels::refused_wide",
        Claim::BackendSim,
        "[\"sat\", \"unknown\"] at the attempt limit, 128.3 s (cold, main e096f27, #556): the two-word product (#496), which the lift and invert claims prove only by their parts (support::BY_PARTS)",
    ),
    (
        "lifted kernels::refused_wide",
        Claim::BackendBackSim,
        "[\"sat\", \"unknown\"] at the attempt limit, 171.6 s (cold, #556): the two-word product (#496), as its BackendSim",
    ),
    (
        "lifted kernels::refused_wide",
        Claim::Backend,
        "[\"sat\", \"unknown\"] at the attempt limit, 150.7 s (cold, #556): the two-word product (#496), as its BackendSim",
    ),
    (
        "lifted kernels::refused_wide",
        Claim::BackendBack,
        "[\"sat\", \"unknown\"] at the attempt limit, 30.8 s (cold, #556): the two-word product (#496), as its BackendSim",
    ),
    (
        "lifted kernels::quant::saturating_rounding_doubling_high_mul",
        Claim::BackendSim,
        "[\"sat\", \"unknown\"] at the attempt limit, 122.6 s (cold, #556): the two-word product (#496), the same function as refused_wide not inlined",
    ),
    (
        "lifted kernels::quant::saturating_rounding_doubling_high_mul",
        Claim::BackendBackSim,
        "[\"sat\", \"unknown\"] at the attempt limit, 185.5 s (cold, #556): the two-word product (#496), as its BackendSim",
    ),
    (
        "lifted kernels::quant::saturating_rounding_doubling_high_mul",
        Claim::Backend,
        "[\"sat\", \"unknown\"] at the attempt limit, 162.6 s (cold, #556): the two-word product (#496), as its BackendSim",
    ),
    (
        "lifted kernels::quant::saturating_rounding_doubling_high_mul",
        Claim::BackendBack,
        "[\"sat\", \"unknown\"] at the attempt limit, 46.0 s (cold, #556): the two-word product (#496), as its Backend",
    ),
];

#[test]
#[ignore = "audit: the whole-function backend certificates, the structural check's cross-check"]
fn whole_function_backend_certificates_agree_with_the_structural_check() {
    whole_function_backend_certificates_agree_with_the_structural_check_body(&support::solver(
        "whole_function_backend_certificates_agree_with_the_structural_check",
        HOST,
    ));
}

/// The body of [`whole_function_backend_certificates_agree_with_the_structural_check`], with the solver handle `z3`.
fn whole_function_backend_certificates_agree_with_the_structural_check_body(z3: &Z3) {
    let mut all = compiled_examples();
    all.extend(compiled_lifted());
    let (mut words, mut whole, mut seen, mut failed) = (0, 0, Vec::new(), Vec::new());
    for b in &all {
        let c = wf::check(&b.module).expect("checked");
        let p = &b.compiled;
        check(&c, p).unwrap_or_else(|e| panic!("{}: structural: {e}", b.name));
        let mut certs: Vec<Certificate> = vec![
            backend_words(&c, p, &b.name).expect("built"),
            backend_back_words(&c, p, &b.name).expect("built"),
        ];
        words += 2;
        if loop_free(&c) {
            certs.push(backend_cert::backend(&c, p, &b.name).expect("built"));
            certs.push(backend_cert::backend_back(p, &b.name).expect("built"));
            whole += 2;
        }
        for cert in certs {
            let v = prove(z3, &cert).unwrap_or_else(|e| panic!("{}: {e}", b.name));
            let listed = UNDECIDED_BACKEND
                .iter()
                .any(|(n, k, _)| *n == b.name && *k == cert.claim);
            // every failure is collected, so one run shows them all
            match (listed, &v.outcome) {
                (true, Outcome::Unknown(_)) => seen.push((b.name.clone(), cert.claim)),
                (true, o) => failed.push(format!(
                    "{} {:?} is in UNDECIDED_BACKEND, but is {o:?}: remove its entry",
                    b.name, cert.claim
                )),
                (false, Outcome::Proved) => {}
                (false, o) => {
                    failed.push(format!("{} {:?}: {o:?}, not proved", b.name, cert.claim))
                }
            }
            println!(
                "audit: {:<44} {:?} {:?} in {:.3} s",
                b.name, cert.claim, v.outcome, v.secs
            );
        }
    }
    for (n, k, _) in UNDECIDED_BACKEND {
        if !seen.iter().any(|(m, j)| m == n && j == k)
            && !failed.iter().any(|f| f.starts_with(&format!("{n} {k:?} ")))
        {
            failed.push(format!(
                "{n} {k:?} is in UNDECIDED_BACKEND, but no such certificate is built: remove its entry"
            ));
        }
    }
    assert!(
        failed.is_empty(),
        "{} failure(s):\n{}",
        failed.len(),
        failed.join("\n")
    );
    println!(
        "audit: {} programs pass the structural check; {words} backend-sim and backend-back-sim (every word) and {whole} whole-function certificates agree, {} undecided as listed",
        all.len(),
        seen.len()
    );
}

/// The differential suite's algorithms (the table's, `support::accepted`):
/// for each loop-free one, the whole-function `backend` certificate,
/// which the solver suite no longer runs (it proves the structural
/// `backend-sim`). Each is proved, or undecided within its limit (as on
/// main, where the suite then proved the simulation form); none is
/// refuted.
#[test]
#[ignore = "audit: the suite's whole-function backend certificates, the structural check's cross-check"]
fn suite_whole_function_backend_certificates_agree() {
    suite_whole_function_backend_certificates_agree_body(&support::solver(
        "suite_whole_function_backend_certificates_agree",
        HOST,
    ));
}

/// The body of [`suite_whole_function_backend_certificates_agree`], with the solver handle `z3`.
fn suite_whole_function_backend_certificates_agree_body(z3: &Z3) {
    let (mut proved, mut undecided, mut long) = (0, Vec::new(), 0);
    for x in support::accepted() {
        let (l, p) = (&x.lifted, &x.compiled);
        let c = l.checked().expect("checked");
        let name = format!("suite {}", x.algo.path);
        check(&c, p).unwrap_or_else(|e| panic!("{name}: structural: {e}"));
        if !l.headers.is_empty() {
            continue;
        }
        let cert = match backend_cert::backend(&c, p, &name) {
            Ok(cert) => cert,
            Err(e) => {
                // a run with too many paths has no whole-run form
                println!("audit: {name:<44} no whole-run form ({e})");
                long += 1;
                continue;
            }
        };
        let v = support::prove(z3, &cert).unwrap_or_else(|e| panic!("{name}: {e}"));
        match v.outcome {
            Outcome::Proved => proved += 1,
            Outcome::Unknown(why) => undecided.push(format!("{name} ({why})")),
            other => panic!("{name}: {other:?}"),
        }
        println!("audit: {name:<44} Backend in {:.3} s", v.secs);
    }
    println!(
        "audit: suite whole-function backend: {proved} proved, {} undecided {undecided:?}, {long} with no whole-run form",
        undecided.len()
    );
    assert!(proved > 0);
}

/// The whole-function `lift` certificates of every loop-free lifted
/// function (the suite's and the kernels'), which the solver suite no
/// longer runs (#178: it proves the structural check's rule lemmas): the
/// structural check passes on each, and each whole-function certificate
/// proves, or is undecided within its limit; none is refuted.
#[test]
#[ignore = "audit: the whole-function lift certificates, the structural lift check's cross-check"]
fn whole_function_lift_certificates_agree_with_the_structural_check() {
    whole_function_lift_certificates_agree_with_the_structural_check_body(&support::solver(
        "whole_function_lift_certificates_agree_with_the_structural_check",
        HOST,
    ));
}

/// The body of [`whole_function_lift_certificates_agree_with_the_structural_check`], with the solver handle `z3`.
fn whole_function_lift_certificates_agree_with_the_structural_check_body(z3: &Z3) {
    let mut all: Vec<(String, recant_smt::llvm_ir::Func, recant_lift::Lifted)> =
        support::accepted()
            .iter()
            .map(|x| {
                (
                    format!("suite {}", x.algo.path),
                    x.func.clone(),
                    x.lifted.clone(),
                )
            })
            .collect();
    for (sym, l) in support::lifted() {
        let f = recant_smt::llvm_ir::read(support::ir::ir_host(), &sym).expect("read");
        all.push((format!("lifted {}", support::demangled(&sym)), f, l));
    }
    let (mut proved, mut undecided) = (0, Vec::new());
    for (name, f, l) in all
        .iter()
        .filter(|(_, _, l)| l.headers.is_empty() && l.unrolled.is_empty())
    {
        lift_struct::check(f, l).unwrap_or_else(|e| panic!("{name}: structural: {e}"));
        let c = l.checked().expect("checked");
        let cert = recant_smt::cert_lift::lift(f, &c, &recant_smt::cert_lift::Io::of(l), name)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        // the long limit for every one: the audit tier runs under the hang
        // guard (isqrt's exact form takes about 58 s)
        let cache = recant_smt::cert_cache::Cache::standard();
        let v = recant_smt::cert::prove_in(z3, &cache, &cert, recant_smt::solver::LONG_RLIMIT)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        match v.outcome {
            Outcome::Proved => proved += 1,
            Outcome::Unknown(why) => undecided.push(format!("{name} ({why})")),
            other => panic!("{name}: {other:?}"),
        }
        println!("audit: {name:<44} Lift in {:.3} s", v.secs);
    }
    println!(
        "audit: whole-function lift: {proved} proved, {} undecided {undecided:?}",
        undecided.len()
    );
    assert!(proved > 0);
}

/// The `lift-sim` certificates (#146), which the solver suite no longer
/// runs (#180: it proves the structural check's lemmas, loops included),
/// against the structural lift certificates: on every lifted function of
/// the kernels, and every one with a loop of the suite and the gaps
/// fixture, the two agree. None is proved in one form and refuted in the
/// other (`gaps::wrong_bound` is refuted in both: its bound lemma, and
/// lift-sim's bound claim); each is proved, refuted or undecided within
/// the attempt limit.
/// The functions whose `lift-sim` the audit leaves out, with their
/// measured answer (#551): `fix16_div`'s (64,536,724 bytes, 1,405 claims)
/// is undecided at the attempt limit, 1,400 claims proved, 5 unknown, none
/// refuted, and its first run takes minutes. Its lift claim is proved in
/// the structural form (the division chain, #158). `modexp16` left the
/// list in #551: its `lift-sim` proves since #548 (rlimit 2,962,231).
const SLOW_LIFT_SIM: &[&str] = &["suite suite::arith::fix16_div"];

#[test]
#[ignore = "audit: the lift-sim certificates, the structural lift check's cross-check"]
fn lift_sim_certificates_agree_with_the_structural_check() {
    lift_sim_certificates_agree_with_the_structural_check_body(&support::solver(
        "lift_sim_certificates_agree_with_the_structural_check",
        HOST,
    ));
}

/// The body of [`lift_sim_certificates_agree_with_the_structural_check`], with the solver handle `z3`.
fn lift_sim_certificates_agree_with_the_structural_check_body(z3: &Z3) {
    let mut all: Vec<(String, recant_smt::llvm_ir::Func, recant_lift::Lifted)> =
        support::accepted()
            .iter()
            .map(|x| {
                (
                    format!("suite {}", x.algo.path),
                    x.func.clone(),
                    x.lifted.clone(),
                )
            })
            .chain(
                support::gaps_lifted()
                    .into_iter()
                    .map(|(s, f, l)| (format!("gaps {}", support::demangled(&s)), f, l)),
            )
            .filter(|(_, _, l)| !l.headers.is_empty() || !l.unrolled.is_empty())
            .collect();
    for (sym, l) in support::lifted() {
        let f = recant_smt::llvm_ir::read(support::ir::ir_host(), &sym).expect("read");
        all.push((format!("lifted {}", support::demangled(&sym)), f, l));
    }
    // the attempt limit, as the solver suite proved `lift-sim` before
    let prove = |c: &Certificate| prove(z3, c).unwrap_or_else(|e| panic!("{}: {e}", c.name));
    let mut tally = std::collections::BTreeMap::new();
    for (name, f, l) in &all {
        if SLOW_LIFT_SIM.contains(&name.as_str()) {
            continue;
        }
        let s = lift_struct::certificate(f, l, name).unwrap_or_else(|e| panic!("{e}"));
        let m = recant_smt::sim_lift::lift(f, l, name).unwrap_or_else(|e| panic!("{name}: {e}"));
        let (vs, vm) = (prove(&s), prove(&m));
        let kind = |o: &Outcome| match o {
            Outcome::Proved => "proved",
            Outcome::Refuted(_) => "refuted",
            Outcome::Unknown(_) => "undecided",
            Outcome::Vacuous => panic!("{name}: vacuous"),
        };
        let (a, b) = (kind(&vs.outcome), kind(&vm.outcome));
        assert!(
            !matches!((a, b), ("proved", "refuted") | ("refuted", "proved")),
            "{name}: structural {a}, lift-sim {b}"
        );
        println!(
            "audit: {name:<44} structural {a} in {:.3} s, lift-sim {b} in {:.3} s",
            vs.secs, vm.secs
        );
        *tally.entry((a, b)).or_insert(0) += 1;
    }
    println!("audit: lift-sim against the structural check: {tally:?}");
    assert!(tally.get(&("proved", "proved")).is_some_and(|n| *n > 0));
}

/// The gaps fixture's whole-run `backend` and `backend-back` certificates
/// of each loop-free function, against its simulation forms (#196): the
/// solver suite's gaps test tries the whole-run form only where the
/// simulation form is not proved, so this is their cross-check. Wherever
/// both decide, they agree; neither is refuted or vacuous.
#[test]
#[ignore = "audit: the gaps fixture's whole-run backend certificates, the simulation forms' cross-check"]
fn gaps_whole_run_backend_certificates_agree_with_the_simulation_forms() {
    gaps_whole_run_backend_certificates_agree_with_the_simulation_forms_body(&support::solver(
        "gaps_whole_run_backend_certificates_agree_with_the_simulation_forms",
        HOST,
    ));
}

/// The body of [`gaps_whole_run_backend_certificates_agree_with_the_simulation_forms`], with the solver handle `z3`.
fn gaps_whole_run_backend_certificates_agree_with_the_simulation_forms_body(z3: &Z3) {
    use recant_smt::sim_backend;
    let decide = |c: &Certificate| -> Option<bool> {
        let v = support::prove(z3, c).unwrap_or_else(|e| panic!("{} {:?}: {e}", c.name, c.claim));
        println!(
            "audit: {:<44} {:?} {:?} in {:.3} s",
            c.name, c.claim, v.outcome, v.secs
        );
        match v.outcome {
            Outcome::Proved => Some(true),
            Outcome::Unknown(_) => None,
            other => panic!("{} {:?}: {other:?}", c.name, c.claim),
        }
    };
    let (mut both, mut one) = (0, Vec::new());
    for (sym, _, l) in support::gaps_lifted() {
        let name = support::demangled(&sym);
        if !l.headers.is_empty() {
            continue;
        }
        let c = l.checked().expect("checked");
        let p = recant_backend::compile(&c).unwrap_or_else(|e| panic!("{name}: {e}"));
        let pairs = [
            (
                backend_cert::backend(&c, &p, &name),
                sim_backend::backend(&c, &p, &name).map_err(|e| e.to_string()),
            ),
            (
                backend_cert::backend_back(&p, &name),
                sim_backend::backend_back(&c, &p, &name).map_err(|e| e.to_string()),
            ),
        ];
        for (whole, sim) in pairs {
            let whole = whole.unwrap_or_else(|e| panic!("{name}: whole-run: {e}"));
            let sim = sim.unwrap_or_else(|e| panic!("{name}: simulation: {e}"));
            match (decide(&whole), decide(&sim)) {
                (Some(a), Some(b)) => {
                    assert_eq!(a, b, "{name} {:?}", whole.claim);
                    both += 1;
                }
                (w, s) => one.push(format!("{name} {:?}: whole {w:?}, sim {s:?}", whole.claim)),
            }
        }
    }
    println!(
        "audit: gaps whole-run backend: {both} agree in both forms; decided in one form only: {one:?}"
    );
    assert!(both > 0);
}

/// The recorded bodies of this binary, as recant_smt::cert_lock::RECORDED
/// lists them (#564).
const BODIES: &[support::lock_reproduction::Body] = &[
    (
        "whole_function_backend_certificates_agree_with_the_structural_check",
        HOST,
        whole_function_backend_certificates_agree_with_the_structural_check_body,
    ),
    (
        "suite_whole_function_backend_certificates_agree",
        HOST,
        suite_whole_function_backend_certificates_agree_body,
    ),
    (
        "whole_function_lift_certificates_agree_with_the_structural_check",
        HOST,
        whole_function_lift_certificates_agree_with_the_structural_check_body,
    ),
    (
        "lift_sim_certificates_agree_with_the_structural_check",
        HOST,
        lift_sim_certificates_agree_with_the_structural_check_body,
    ),
    (
        "gaps_whole_run_backend_certificates_agree_with_the_simulation_forms",
        HOST,
        gaps_whole_run_backend_certificates_agree_with_the_simulation_forms_body,
    ),
];

/// The audit tier's reproduction (#564), with no solver: the 5 bodies run
/// on the answers of `certs.lock` with a replay that records, their own
/// assertions hold, and the rows they record are the lock's rows of these
/// 5 tests, byte for byte.
#[test]
#[ignore = "tier2"]
fn tier2_audit_reproduces_certs_lock() {
    let _budget = recant_meter::budget!();
    support::lock_reproduction::reproduce("backend_audit", BODIES);
}

/// The bodies the Tier 2 reproduction runs are the lock tool's list of
/// this binary (recant_smt::cert_lock::RECORDED), in its order.
#[test]
fn the_reproduced_bodies_are_the_recorded_tests() {
    let names: Vec<&str> = BODIES.iter().map(|(n, _, _)| *n).collect();
    let listed: Vec<&str> = recant_smt::cert_lock::RECORDED
        .iter()
        .filter(|(b, _)| *b == "backend_audit")
        .map(|(_, t)| *t)
        .collect();
    assert_eq!(names, listed);
}
