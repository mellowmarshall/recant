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
#[path = "../certs_common/support.rs"]
mod support;
#[allow(unused_imports)]
pub(crate) use support::{ir, pid_fft_ir};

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
/// cross-check that are undecided at the attempt limit (now empty, #507).
const UNDECIDED_BACKEND: &[(&str, Claim, &str)] = &[];

#[cfg(feature = "opt-in")]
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
    let per = recant_smt::cert_par::each(&all, |b| {
        let c = wf::check(&b.module).expect("checked");
        let p = &b.compiled;
        check(&c, p).unwrap_or_else(|e| panic!("{}: structural: {e}", b.name));
        let mut certs: Vec<(Certificate, Vec<String>)> = vec![
            (backend_words(&c, p, &b.name).expect("built"), Vec::new()),
            (
                backend_back_words(&c, p, &b.name).expect("built"),
                Vec::new(),
            ),
        ];
        let words = 2usize;
        let mut whole = 0usize;
        if loop_free(&c) {
            certs.push(backend_cert::backend_cases(&c, p, &b.name).expect("built"));
            certs.push(backend_cert::backend_back_cases(p, &b.name).expect("built"));
            whole += 2;
        }
        let (mut seen, mut failed) = (Vec::new(), Vec::new());
        for (cert, cases) in certs {
            let split_cases = match support::BY_PARTS_ABSTRACT
                .iter()
                .any(|(n, k)| *n == b.name && *k == cert.claim)
            {
                true => cases.as_slice(),
                false => &[],
            };
            let v = support::prove_cases(z3, &cert, split_cases)
                .unwrap_or_else(|e| panic!("{}: {e}", b.name));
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
        (words, whole, seen, failed)
    });
    let (mut words, mut whole, mut seen, mut failed) = (0, 0, Vec::new(), Vec::new());
    for (w, wh, s, f) in per {
        words += w;
        whole += wh;
        seen.extend(s);
        failed.extend(f);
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
#[cfg(feature = "opt-in")]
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
    let per = recant_smt::cert_par::each(support::accepted(), |x| {
        let (l, p) = (&x.lifted, &x.compiled);
        let c = l.checked().expect("checked");
        let name = format!("suite {}", x.algo.path);
        check(&c, p).unwrap_or_else(|e| panic!("{name}: structural: {e}"));
        if !l.headers.is_empty() {
            return (0usize, None, 0usize);
        }
        let cert = match backend_cert::backend(&c, p, &name) {
            Ok(cert) => cert,
            Err(e) => {
                // a run with too many paths has no whole-run form
                println!("audit: {name:<44} no whole-run form ({e})");
                return (0, None, 1);
            }
        };
        let v = support::prove(z3, &cert).unwrap_or_else(|e| panic!("{name}: {e}"));
        let res = match v.outcome {
            Outcome::Proved => (1, None, 0),
            Outcome::Unknown(why) => (0, Some(format!("{name} ({why})")), 0),
            other => panic!("{name}: {other:?}"),
        };
        println!("audit: {name:<44} Backend in {:.3} s", v.secs);
        res
    });
    let (mut proved, mut undecided, mut long) = (0, Vec::new(), 0);
    for (p, u, l) in per {
        proved += p;
        if let Some(u) = u {
            undecided.push(u);
        }
        long += l;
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
#[cfg(feature = "opt-in")]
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
    let items: Vec<_> = all
        .iter()
        .filter(|(_, _, l)| l.headers.is_empty() && l.unrolled.is_empty())
        .collect();
    let per = recant_smt::cert_par::each(&items, |(name, f, l)| {
        lift_struct::check(f, l).unwrap_or_else(|e| panic!("{name}: structural: {e}"));
        let c = l.checked().expect("checked");
        let cert = recant_smt::cert_lift::lift(f, &c, &recant_smt::cert_lift::Io::of(l), name)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        // the long limit for every one: the audit tier runs under the hang
        // guard (isqrt's exact form takes about 58 s)
        let cache = recant_smt::cert_cache::Cache::standard();
        let v = recant_smt::cert::prove_in(z3, &cache, &cert, recant_smt::solver::LONG_RLIMIT)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let res = match v.outcome {
            Outcome::Proved => (1usize, None),
            Outcome::Unknown(why) => (0, Some(format!("{name} ({why})"))),
            other => panic!("{name}: {other:?}"),
        };
        println!("audit: {name:<44} Lift in {:.3} s", v.secs);
        res
    });
    let (mut proved, mut undecided) = (0, Vec::new());
    for (p, u) in per {
        proved += p;
        if let Some(u) = u {
            undecided.push(u);
        }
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

#[cfg(feature = "opt-in")]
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
    let items: Vec<_> = all
        .iter()
        .filter(|(name, _, _)| !SLOW_LIFT_SIM.contains(&name.as_str()))
        .collect();
    let pairs = recant_smt::cert_par::each(&items, |(name, f, l)| {
        let s = lift_struct::certificate(f, l, name).unwrap_or_else(|e| panic!("{e}"));
        let m = recant_smt::sim_lift::lift(f, l, name).unwrap_or_else(|e| panic!("{name}: {e}"));
        let vs = prove(z3, &s).unwrap_or_else(|e| panic!("{}: {e}", s.name));
        let vm = prove(z3, &m).unwrap_or_else(|e| panic!("{}: {e}", m.name));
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
        (a, b)
    });
    let mut tally = std::collections::BTreeMap::new();
    for pair in pairs {
        *tally.entry(pair).or_insert(0) += 1;
    }
    println!("audit: lift-sim against the structural check: {tally:?}");
    assert!(tally.get(&("proved", "proved")).is_some_and(|n| *n > 0));
}

/// The gaps fixture's whole-run `backend` and `backend-back` certificates
/// of each loop-free function, against its simulation forms (#196): the
/// solver suite's gaps test tries the whole-run form only where the
/// simulation form is not proved, so this is their cross-check. Wherever
/// both decide, they agree; neither is refuted or vacuous.
#[cfg(feature = "opt-in")]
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
    let items: Vec<_> = support::gaps_lifted()
        .into_iter()
        .filter(|(_, _, l)| l.headers.is_empty())
        .collect();
    let per = recant_smt::cert_par::each(&items, |(sym, _, l)| {
        let name = support::demangled(sym);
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
        let (mut both, mut one) = (0usize, Vec::new());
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
        (both, one)
    });
    let (mut both, mut one) = (0, Vec::new());
    for (b, o) in per {
        both += b;
        one.extend(o);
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
    let _budget = recant_meter_budgets::budget!();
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

#[test]
fn backend_cases_split_the_two_word_product_claims() {
    use recant_smt::cert_split::Parts;
    let targets = [
        "lifted kernels::quant::saturating_rounding_doubling_high_mul",
        "lifted kernels::refused_wide",
    ];
    let mut found = 0usize;
    for b in compiled_lifted() {
        if !targets.contains(&b.name.as_str()) {
            continue;
        }
        found += 1;
        let c = wf::check(&b.module).expect("checked");
        let p = &b.compiled;
        let fwd_plain = backend_cert::backend(&c, p, &b.name).expect("backend");
        let (fwd, fwd_cases) = backend_cert::backend_cases(&c, p, &b.name).expect("backend_cases");
        assert_eq!(fwd.query, fwd_plain.query, "{}: fwd query", b.name);
        assert_eq!(fwd_cases.len(), 2, "{}: fwd cases {fwd_cases:?}", b.name);
        for t in &fwd_cases {
            assert!(
                fwd.query
                    .contains(&format!("(define-fun {t} () Bool (and true ")),
                "{}: {t} is not a top-level guard",
                b.name
            );
        }
        let back_plain = backend_cert::backend_back(p, &b.name).expect("backend_back");
        let (back, back_cases) =
            backend_cert::backend_back_cases(p, &b.name).expect("backend_back_cases");
        assert_eq!(back.query, back_plain.query, "{}: back query", b.name);
        assert_eq!(back_cases.len(), 1, "{}: back cases {back_cases:?}", b.name);
        for t in &back_cases {
            assert!(
                back.query
                    .contains(&format!("(define-fun {t} () Bool (and true ")),
                "{}: {t} is not a top-level guard",
                b.name
            );
        }
        for (cert, cases, want_parts) in [(fwd, fwd_cases, 144usize), (back, back_cases, 66usize)] {
            let parts = Parts::by_cases(&cert, &cases).expect("splits");
            let base = Parts::of(&cert).expect("base splits");
            assert_eq!(
                parts.claims().len(),
                want_parts,
                "{}: {:?}",
                b.name,
                cert.claim
            );
            assert_eq!(
                parts.claims().len(),
                base.claims().len() * (1usize << cases.len()),
                "{}: {:?}",
                b.name,
                cert.claim
            );
            for (i, cl) in base.claims().iter().enumerate() {
                let slice = &parts.claims()[i * (1 << cases.len())..(i + 1) * (1 << cases.len())];
                for (a, part) in slice.iter().enumerate() {
                    let mut want = cl.clone();
                    for (j, t) in cases.iter().enumerate().rev() {
                        let lit = if a >> j & 1 == 1 {
                            t.clone()
                        } else {
                            format!("(not {t})")
                        };
                        want = format!("(=> {lit} {want})");
                    }
                    assert_eq!(part, &want, "{}: part {i}.{a}", b.name);
                }
            }
            assert!(
                support::BY_PARTS
                    .iter()
                    .any(|(n, k, _)| *n == b.name && *k == cert.claim),
                "{} {:?} missing from BY_PARTS",
                b.name,
                cert.claim
            );
            assert!(
                support::BY_PARTS_ABSTRACT
                    .iter()
                    .any(|(n, k)| *n == b.name && *k == cert.claim),
                "{} {:?} missing from BY_PARTS_ABSTRACT",
                b.name,
                cert.claim
            );
        }
    }
    assert_eq!(found, targets.len());
    assert!(UNDECIDED_BACKEND.is_empty());
}
