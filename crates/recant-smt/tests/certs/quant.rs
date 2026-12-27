use crate::quant_ir::{PATH, ir, near_misses};
use crate::support::{demangled, edit::edited, prove, z3};
use recant_lift::Lifted;
use recant_smt::cert::{Certificate, Claim, First, Outcome, Verdict};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func, Kind};
use recant_smt::solver::{ATTEMPT_RLIMIT, Z3};
use recant_smt::{backend_cert, cert_split, lift_struct, llvm_two64, sim_backend, sim_lift};

const AT: &str = "32multiply_by_quantized_multiplier";

fn symbol(ir: &str, path: &str) -> String {
    llvm_ir::defines(ir)
        .into_iter()
        .find(|symbol| demangled(symbol) == path)
        .unwrap_or_else(|| panic!("no symbol for {path}"))
}

fn read(ir: &str, path: &str) -> Func {
    llvm_ir::read(ir, &symbol(ir, path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn whole(source: &Func, lift: &Lifted, name: &str) -> Certificate {
    cert_lift::lift(
        source,
        &lift.checked().expect("check R-MIR"),
        &Io::of(lift),
        name,
    )
    .expect("lift certificate")
}

fn certificates(ir: &str, path: &str) -> [Certificate; 7] {
    let source = read(ir, path);
    let lift = recant_lift::lift(ir, path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mir = lift.checked().expect("check R-MIR");
    let pisa = recant_backend::compile(&mir).expect("compile PISA-T");
    [
        whole(&source, &lift, path),
        lift_struct::certificate(&source, &lift, path).expect("lift-struct"),
        sim_lift::lift(&source, &lift, path).expect("lift-sim"),
        backend_cert::backend(&mir, &pisa, path).expect("backend"),
        sim_backend::backend(&mir, &pisa, path).expect("backend-sim"),
        backend_cert::backend_back(&pisa, path).expect("backend-back"),
        sim_backend::backend_back(&mir, &pisa, path).expect("backend-back-sim"),
    ]
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_multiplier_builds_certificates() {
    for dbg in [0, 2] {
        let certs = certificates(ir(dbg), PATH);
        assert!(
            certs[0]
                .lemmas
                .iter()
                .any(|l| l.name == "lift-rule two-word shl"),
            "dbg={dbg}: missing the two-word shift obligation"
        );
        assert!(
            certs[0]
                .lemmas
                .iter()
                .any(|l| l.name == "lift-rule two-word zext"),
            "dbg={dbg}: missing the shift count obligation"
        );
    }
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_real_ir_near_misses_are_refused() {
    for (bad, _, want) in near_misses() {
        let sym = symbol(&bad, PATH);
        let err = llvm_two64::read(&bad, &sym).expect_err(want);
        assert!(err.contains(want), "{err}");
        llvm_ir::read(&bad, &sym).expect_err(want);
    }
}

fn with_proved_equalities(cert: &Certificate, at: usize, equalities: [&str; 2]) -> Certificate {
    let (head, claim) = cert.query.split_at(at);
    let mut query = head.to_string();
    let mut certified = cert.clone();
    for (name, equal) in ["scaled input", "product words"]
        .into_iter()
        .zip(equalities)
    {
        certified.lemmas.push(Certificate {
            claim: cert.claim,
            name: format!("{}: {name}", cert.name),
            query: format!("{query}(assert (not {equal}))\n(check-sat)\n"),
            inputs: cert.inputs.clone(),
            lemmas: Vec::new(),
            refine: None,
        });
        query.push_str(&format!("(assert {equal})\n"));
    }
    query.push_str(claim);
    certified.query = query;
    certified
}

pub(crate) fn verify(solver: &Z3, cert: &Certificate, label: &str) -> Verdict {
    let cache = Cache::standard();
    let v = match cert.claim {
        Claim::Lift if cert.query.contains(recant_smt::rmir_wide::MARK) => {
            recant_smt::cert::prove_in(solver, &cache, cert, ATTEMPT_RLIMIT)
        }
        Claim::Lift => {
            let at = cert.query.rfind("\n(assert ").expect("lift claim") + 1;
            let cert = with_proved_equalities(
                cert,
                at,
                ["(= w293 lb67)", "(and (= w310 lb124) (= w314 lb144))"],
            );
            cert_split::prove_by_cases_first_in(
                solver,
                &cache,
                &cert,
                &["g300".into()],
                ATTEMPT_RLIMIT,
                First::Abstract,
            )
            .map(|(v, _)| v)
        }
        Claim::LiftSim if cert.query.contains(recant_smt::rmir_wide::MARK) => {
            cert_split::prove_in(solver, &cache, cert, ATTEMPT_RLIMIT)
        }
        Claim::LiftSim => {
            let at = cert.query.find("(push)\n").expect("first simulation claim");
            let cert = with_proved_equalities(
                cert,
                at,
                ["(= w32 lb171)", "(and (= w49 lb228) (= w53 lb248))"],
            );
            cert_split::prove_in(solver, &cache, &cert, ATTEMPT_RLIMIT)
        }
        _ => prove(solver, cert),
    }
    .unwrap_or_else(|e| panic!("{label} {:?}: {e}", cert.claim));
    eprintln!(
        "{label} {:?}: {:?}, rlimit={}, {:.3}s",
        cert.claim, v.outcome, v.rlimit, v.secs
    );
    v
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_multiplier_proves_and_mutations_refute() {
    let solver = z3();
    for dbg in [0, 2] {
        for cert in certificates(ir(dbg), PATH)
            .into_iter()
            .filter(|c| !matches!(c.claim, Claim::Backend | Claim::BackendBack))
        {
            let v = verify(&solver, &cert, &format!("dbg={dbg}"));
            assert_eq!(v.outcome, Outcome::Proved, "dbg={dbg} {:?}", cert.claim);
        }
    }
    let good = ir(0);
    let bad = edited(good, AT, "[ 2147483647, ", "[ 2147483646, ");
    let correct_lift = recant_lift::lift(good, PATH).expect("lift");
    let mutant_lift = recant_lift::lift(&bad, PATH).expect("mutant lift");
    for (source, lift, label) in [
        (
            &read(&bad, PATH),
            &correct_lift,
            "LLVM saturation near miss",
        ),
        (&read(good, PATH), &mutant_lift, "R-MIR saturation mutant"),
    ] {
        let outcome = verify(&solver, &whole(source, lift, label), label).outcome;
        assert!(
            matches!(outcome, Outcome::Refuted(_)),
            "{label}: {outcome:?}"
        );
    }
    let source = read(good, PATH);
    let mut group = source.groups.iter()
        .find(|g| matches!(&g.wide.kind, Kind::Bin { op, b: llvm_ir::Arg::Local(_), .. } if op == "shl"))
        .expect("variable two-word shift")
        .clone();
    let hi = group
        .words
        .iter_mut()
        .find(|w| w.name.as_deref().is_some_and(|n| n.ends_with(".hi")))
        .expect("high word");
    let Kind::Select(_, below_word, from_low) = &mut hi.kind else {
        panic!("high word selection");
    };
    std::mem::swap(below_word, from_low);
    let cert = recant_smt::lift_two64::lemma(&group).expect("mutated shift lemma");
    let outcome = verify(&solver, &cert, "two-word shift high-limb mutant").outcome;
    assert!(matches!(outcome, Outcome::Refuted(_)), "{outcome:?}");
}

fn requantize_certificates(dbg: u8) -> [Certificate; 5] {
    use crate::quant_ir::REQUANTIZE;

    let ir = ir(dbg);
    let source = read(ir, REQUANTIZE);
    let lift = recant_lift::lift(ir, REQUANTIZE).expect("lift requantize");
    let mir = lift.checked().expect("check R-MIR");
    let pisa = recant_backend::compile(&mir).expect("compile PISA-T");
    [
        whole(&source, &lift, REQUANTIZE),
        lift_struct::certificate(&source, &lift, REQUANTIZE).expect("lift-struct"),
        sim_lift::lift(&source, &lift, REQUANTIZE).expect("lift-sim"),
        sim_backend::backend(&mir, &pisa, REQUANTIZE).expect("backend-sim"),
        sim_backend::backend_back(&mir, &pisa, REQUANTIZE).expect("backend-back-sim"),
    ]
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_requantize_builds_certificates() {
    for dbg in [0, 2] {
        let [whole, structur, sim, _, _] = requantize_certificates(dbg);
        assert!(whole.query.contains("(declare-fun panic.scall."));
        for cert in [whole, structur, sim] {
            assert!(
                cert.lemmas
                    .iter()
                    .any(|l| l.name.ends_with(": panic correspondence"))
            );
        }
    }
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_requantize_proves_all_five_certificates() {
    let solver = z3();
    let cache = Cache::standard();
    for dbg in [0, 2] {
        let certs = requantize_certificates(dbg);
        let mut queries = std::collections::HashSet::new();
        fn visit<'a>(cert: &'a Certificate, queries: &mut std::collections::HashSet<&'a str>) {
            for lemma in &cert.lemmas {
                queries.insert(&lemma.query);
                visit(lemma, queries);
            }
        }
        for cert in &certs {
            visit(cert, &mut queries);
        }
        eprintln!(
            "requantize dbg={dbg} {} distinct lemma queries",
            queries.len()
        );
        for lemma in certs[2]
            .lemmas
            .iter()
            .filter(|l| l.name.ends_with(": panic correspondence"))
        {
            let prefix = lemma.query.split_once("(check-sat)\n").unwrap().0;
            let taken = prefix
                .lines()
                .find_map(|line| {
                    let word = line
                        .strip_prefix("(define-fun panic_taken")?
                        .split_whitespace()
                        .next()?;
                    Some(format!("panic_taken{word}"))
                })
                .expect("panic predicate");
            for polarity in [taken.clone(), format!("(not {taken})")] {
                let query = format!("{prefix}(assert {polarity})\n(check-sat)\n");
                let (answer, _, _) = cache.answers(&solver, &query, ATTEMPT_RLIMIT).unwrap();
                assert_eq!(answer, ["sat"], "dbg={dbg} {}: {polarity}", lemma.name);
            }
        }
        for cert in certs {
            let start = std::time::Instant::now();
            let verdict = if cert.claim == Claim::LiftSim {
                cert_split::prove_in(&solver, &cache, &cert, ATTEMPT_RLIMIT)
            } else {
                recant_smt::cert::prove_in(&solver, &cache, &cert, ATTEMPT_RLIMIT)
            }
            .unwrap_or_else(|e| panic!("dbg={dbg} {:?}: {e}", cert.claim));
            eprintln!(
                "requantize dbg={dbg} {:?}: {:?}, rlimit={}, {:.3}s wall",
                cert.claim,
                verdict.outcome,
                verdict.rlimit,
                start.elapsed().as_secs_f64()
            );
            assert_eq!(
                verdict.outcome,
                Outcome::Proved,
                "dbg={dbg} {:?}",
                cert.claim
            );
        }
    }
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_requantize_checker_refuses_real_ir_near_misses() {
    use crate::quant_ir::{REQUANTIZE, requantize_near_misses};
    for dbg in [0, 2] {
        for (label, bad) in requantize_near_misses(dbg) {
            let sym = symbol(&bad, REQUANTIZE);
            llvm_two64::read(&bad, &sym).expect_err(label);
            llvm_ir::read(&bad, &sym).expect_err(label);
        }
    }
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_requantize_checker_reads_nsw_truncation_and_smax_range() {
    use crate::quant_ir::{REQUANTIZE, requantize_edit};
    for dbg in [0, 2] {
        let with_nsw = requantize_edit(dbg, "trunc i64 %max.self.i", "trunc nsw i64 %max.self.i");
        let source = read(&with_nsw, REQUANTIZE);
        assert!(source.groups.iter().any(|g| matches!(&g.wide.kind,
            Kind::Cast { op, from: 64, flags, .. } if op == "trunc" && flags.iter().any(|flag| flag == "nsw")
        )));
        let with_max = ir(dbg).replace("@llvm.smin.i64", "@llvm.smax.i64");
        let source = read(&with_max, REQUANTIZE);
        assert!(source.groups.iter().any(|g| matches!(&g.wide.kind,
            Kind::Intrinsic(op, args) if op == "smax" && args.iter().all(|(_, range)| range.is_some())
        )));
    }
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_requantize_refutes_mutants() {
    use crate::quant_ir::REQUANTIZE;
    use recant_smt::cert::prove_in;

    let solver = z3();
    let cache = Cache::standard();
    for dbg in [0, 2] {
        let source = read(ir(dbg), REQUANTIZE);
        let mut sext = source
            .groups
            .iter()
            .find(|g| {
                matches!(&g.wide.kind,
                    Kind::Cast { op, from: 8, a: llvm_ir::Arg::Local(n), .. }
                        if op == "sext" && n == "output_zero_point"
                )
            })
            .expect("signed zero point extension")
            .clone();
        let Kind::Cast { op, .. } = &mut sext.words[0].kind else {
            panic!("the low word starts with an extension");
        };
        assert_eq!(op, "sext");
        *op = "zext".into();
        let sext = recant_smt::lift_two64::lemma(&sext).expect("signed extension lemma");

        let mut clamp = source
            .groups
            .iter()
            .find(|g| {
                matches!(&g.wide.kind,
                    Kind::Intrinsic(op, _) if op == "smin"
                )
            })
            .expect("signed upper clamp")
            .clone();
        let Kind::Intrinsic(op, _) = &mut clamp.wide.kind else {
            unreachable!();
        };
        *op = "smax".into();
        let clamp = recant_smt::lift_two64::lemma(&clamp).expect("upper clamp lemma");

        let [_, _, sim, _, _] = requantize_certificates(dbg);
        let mut panic = sim
            .lemmas
            .iter()
            .find(|lemma| {
                lemma.name.ends_with(": panic correspondence")
                    && lemma.name.contains("10requantize")
            })
            .expect("caller panic correspondence lemma")
            .clone();

        let needle = "(not (panic.scall.";
        let mut rm_guards = 0;
        panic.query = panic
            .query
            .lines()
            .map(|line| {
                if let Some(at) = line.find(needle) {
                    let from = at + "(not ".len();
                    let mut depth = 0;
                    let end = line[from..]
                        .char_indices()
                        .find_map(|(i, ch)| {
                            match ch {
                                '(' => depth += 1,
                                ')' => depth -= 1,
                                _ => {}
                            }
                            (depth == 0).then_some(from + i + 1)
                        })
                        .expect("end of panic arguments");
                    rm_guards += 1;
                    format!("{}false{}", &line[..from], &line[end..])
                } else {
                    line.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        assert!(rm_guards > 0, "mutate the R-MIR callee panic guard");

        for (label, cert) in [
            ("sext to zext", sext),
            ("smin to smax", clamp),
            ("lost callee panic guard", panic),
        ] {
            let start = std::time::Instant::now();
            let v = prove_in(&solver, &cache, &cert, ATTEMPT_RLIMIT)
                .unwrap_or_else(|e| panic!("dbg={dbg} {label}: {e}"));
            eprintln!(
                "requantize dbg={dbg} {label}: {:?}, {:.3}s wall",
                v.outcome,
                start.elapsed().as_secs_f64()
            );
            assert!(
                matches!(v.outcome, Outcome::Refuted(_)),
                "{label}: {:?}",
                v.outcome
            );
        }
    }
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_requantize_checker_validates_panic_store_definition() {
    use crate::quant_ir::{REQUANTIZE, panic_store_constants};
    for dbg in [0, 2] {
        let [valid, invalid] = panic_store_constants(dbg);
        read(&valid, REQUANTIZE);
        let sym = symbol(&invalid, REQUANTIZE);
        let error = llvm_two64::read(&invalid, &sym).expect_err("mutable panic data");
        assert!(
            error.contains("invalid panic store symbol @panic_data"),
            "{error}"
        );
        llvm_ir::read(&invalid, &sym).expect_err("mutable panic data");
    }
}
