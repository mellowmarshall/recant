use crate::quant_ir::{PATH, REQUANTIZE, WHOLE_MULTIPLIER, WHOLE_REQUANTIZE, ir};
use crate::support::{demangled, z3};
use recant_smt::cert::{Certificate, Claim, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func, Kind};
use recant_smt::sim_backend::{self, Fallbacks};
use recant_smt::solver::ATTEMPT_RLIMIT;
use recant_smt::{cert_split, lift_struct, llvm_two64, sim_lift};

fn whole_ir() -> &'static str {
    crate::key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn variants() -> [(&'static str, &'static str, [&'static str; 2]); 3] {
    [
        (
            "whole crate dbg=0",
            whole_ir(),
            [WHOLE_MULTIPLIER, WHOLE_REQUANTIZE],
        ),
        ("quant.rs dbg=0", ir(0), [PATH, REQUANTIZE]),
        ("quant.rs dbg=2", ir(2), [PATH, REQUANTIZE]),
    ]
}

fn symbol(ir: &str, path: &str) -> String {
    llvm_ir::defines(ir)
        .into_iter()
        .find(|symbol| demangled(symbol) == path)
        .unwrap_or_else(|| panic!("no symbol for {path}"))
}

fn read(ir: &str, path: &str) -> Func {
    let sym = symbol(ir, path);
    llvm_two64::read(ir, &sym).unwrap_or_else(|e| panic!("{path} two words: {e}"));
    llvm_ir::read(ir, &sym).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn certificates(ir: &str, path: &str) -> [Certificate; 5] {
    let source = read(ir, path);
    let lift = recant_lift::lift(ir, path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mir = lift.checked().expect("check R-MIR");
    let pisa = recant_backend::compile(&mir).expect("compile PISA-T");
    for back in [false, true] {
        assert_eq!(
            sim_backend::fallbacks(&mir, &pisa, back).expect("fallbacks"),
            Fallbacks::default(),
            "{path}: zero backend fallbacks (backward: {back})"
        );
    }
    [
        cert_lift::lift(&source, &mir, &Io::of(&lift), path).expect("lift"),
        lift_struct::certificate(&source, &lift, path).expect("lift-struct"),
        sim_lift::lift(&source, &lift, path).expect("lift-sim"),
        sim_backend::backend(&mir, &pisa, path).expect("backend-sim"),
        sim_backend::backend_back(&mir, &pisa, path).expect("backend-back-sim"),
    ]
}

fn same(a: &Certificate, b: &Certificate) {
    assert_eq!(a.lemmas.len(), b.lemmas.len(), "{}", a.name);
    assert_eq!((&a.name, &a.query), (&b.name, &b.query));
    for (x, y) in a.lemmas.iter().zip(&b.lemmas) {
        same(x, y);
    }
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_whole_crate_readers_agree_refuse_near_misses_and_build_certificates() {
    for (label, ir, paths) in variants() {
        for path in paths {
            let certs = certificates(ir, path);
            for (a, b) in certs.iter().zip(&certificates(ir, path)) {
                same(a, b);
            }
            let claims = certs.iter().map(|c| c.claim).collect::<Vec<_>>();
            assert_eq!(
                claims,
                [
                    Claim::Lift,
                    Claim::LiftStruct,
                    Claim::LiftSim,
                    Claim::BackendSim,
                    Claim::BackendBackSim
                ],
                "{label} {path}"
            );
        }
    }
    let whole = whole_ir();
    for nm in crate::quant_ir::whole_near_misses(whole) {
        let sym = symbol(&nm.ir, nm.path);
        let two = llvm_two64::read(&nm.ir, &sym).expect_err(nm.what);
        assert!(two.contains(&nm.want), "{}: {two}", nm.what);
        llvm_ir::read(&nm.ir, &sym).expect_err(nm.what);
        let lifter = recant_lift::two64::read(&nm.ir, nm.path).expect_err(nm.what);
        assert!(
            lifter.to_string().contains(&nm.want),
            "{}: {lifter}",
            nm.what
        );
    }
    for (what, path, bad) in crate::quant_ir::whole_mutants(whole) {
        read(&bad, path);
        recant_lift::lift(&bad, path).unwrap_or_else(|e| panic!("{what}: {e}"));
    }
    let source = read(whole, WHOLE_REQUANTIZE);
    assert!(source.groups.iter().any(|g| matches!(&g.wide.kind,
        Kind::Intrinsic(op, args) if op == "smin"
            && args[0].1.is_none()
            && args[1].1.is_some_and(|r| r.lo > r.hi)
    )));
}

fn prove(cert: &Certificate, label: &str) -> Outcome {
    let (solver, cache) = (z3(), Cache::standard());
    if cert.name == WHOLE_MULTIPLIER {
        return crate::quant::verify(&solver, cert, label).outcome;
    }
    let start = std::time::Instant::now();
    let v = match cert.claim {
        Claim::LiftSim => cert_split::prove_in(&solver, &cache, cert, ATTEMPT_RLIMIT)
            .unwrap_or_else(|e| panic!("{label} {:?}: {e}", cert.claim)),
        _ => recant_smt::cert::prove_in(&solver, &cache, cert, ATTEMPT_RLIMIT)
            .unwrap_or_else(|e| panic!("{label} {:?}: {e}", cert.claim)),
    };
    eprintln!(
        "{label} {:?}: {:?}, rlimit={}, solver {:.3}s, {:.3}s wall",
        cert.claim,
        v.outcome,
        v.rlimit,
        v.secs,
        start.elapsed().as_secs_f64()
    );
    v.outcome
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_whole_crate_proves_all_five_and_refutes_mutants() {
    let whole = whole_ir();
    for path in [WHOLE_MULTIPLIER, WHOLE_REQUANTIZE] {
        for cert in certificates(whole, path) {
            let outcome = prove(&cert, path);
            assert_eq!(outcome, Outcome::Proved, "{path} {:?}", cert.claim);
        }
    }
    for (what, path, bad) in crate::quant_ir::whole_mutants(whole) {
        let good = recant_lift::lift(whole, path).expect("lift");
        let mutant = recant_lift::lift(&bad, path).expect("mutant lift");
        for (source, lift, side) in [
            (read(&bad, path), &good, "LLVM"),
            (read(whole, path), &mutant, "R-MIR"),
        ] {
            let mir = lift.checked().expect("check R-MIR");
            match cert_lift::lift(&source, &mir, &Io::of(lift), path) {
                Err(e) => {
                    assert_eq!(path, WHOLE_REQUANTIZE, "{side} {what}: {e:?}");
                    assert!(
                        format!("{e:?}").contains("a call with no structurally checked site"),
                        "{side} {what}: {e:?}"
                    );
                    let structural = lift_struct::certificate(&source, lift, path)
                        .expect_err("the structural check refuses the mutant");
                    let want = match (what, side) {
                        ("zero point subtracted", "LLVM") => {
                            "`%v1.lo`: the lifter cites Some(\"add\"), the rule is sub"
                        }
                        ("zero point subtracted", "R-MIR") => {
                            "`%v1.lo`: the lifter cites Some(\"sub\"), the rule is add"
                        }
                        ("lower clamp to the upper bound", _) => {
                            "the copies of the result words into the outputs are not there"
                        }
                        _ => {
                            panic!("unexpected structural refusal for {side} {what}: {structural}")
                        }
                    };
                    assert!(
                        structural.contains(want),
                        "{side} {what}: expected `{want}`, got `{structural}`"
                    );
                    eprintln!("{side} mutant {what}: refused, {e:?}; {structural}");
                }
                Ok(cert) => {
                    let outcome = prove(&cert, &format!("{side} mutant {what}"));
                    assert!(
                        matches!(outcome, Outcome::Refuted(_)),
                        "{side} {what}: {outcome:?}"
                    );
                }
            }
        }
    }
    let source = read(whole, WHOLE_REQUANTIZE);
    let mut clamp = source
        .groups
        .iter()
        .find(|g| matches!(&g.wide.kind, Kind::Intrinsic(op, _) if op == "smin"))
        .expect("wrapping-range upper clamp")
        .clone();
    let Kind::Intrinsic(op, _) = &mut clamp.wide.kind else {
        unreachable!();
    };
    *op = "smax".into();
    let lemma = recant_smt::lift_two64::lemma(&clamp).expect("upper clamp lemma");
    let outcome = prove(&lemma, "smin to smax on the wrapping range");
    assert!(matches!(outcome, Outcome::Refuted(_)), "{outcome:?}");
}
