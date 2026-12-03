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
fn multiplier_builds_certificates() {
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
fn real_ir_near_misses_are_refused() {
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

fn verify(solver: &Z3, cert: &Certificate, label: &str) -> Verdict {
    let cache = Cache::standard();
    let v = match cert.claim {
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
#[ignore = "needs Z3 (scripts/smt/setup.sh): quant multiplier"]
fn multiplier_proves_and_mutations_refute() {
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
