//! The certificates on the real programs, proved by Z3 (the audit run
//! checks the kept answers again): `invert` for every procedure of the examples and
//! every lifted function that the encoder takes, `lift` for every lifted
//! function whose IR is loop-free. Each prints its table (the solver times
//! and the query sizes). Negative controls show that a wrong claim on the
//! same real programs is refuted, with a counterexample that the
//! interpreter and native execution confirm. Needs Z3
//! (scripts/smt/setup.sh).

use crate::support::{
    BY_PARTS, EXAMPLE_LOOPS, EXAMPLE_PROCEDURES, LIFTED_FUNCTIONS, LIFTED_LOOPS, demangled,
    examples, ir, lifted, prove, prove_cases, solved, targets, z3,
};
use crate::target32::target32_ir::KERNELS32;
use recant_lift_kernels as k;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_mir::wf;
use recant_smt::cert::{self, Certificate, Claim, LiftError, Outcome};
use recant_smt::llvm_ir;
use recant_smt::llvm_unroll;
use recant_smt::llvm_walk;
use recant_smt::model::Val;
use recant_smt::rmir::{EncodeError, Target, encode};
use recant_smt::smtlib::{Script, Sort, and, eq, not};

/// What the real programs do on a counterexample, for the failure message.
pub type Confirm<'a> = &'a dyn Fn(&Certificate, &[(String, Val)]) -> String;

/// Prove every certificate; print a line per certificate and a summary; gives how many were proved. A
/// refuted one fails with its counterexample and what `confirm` says the
/// real programs do on it.
pub fn prove_all(test: &str, certs: &[Certificate], confirm: Confirm) -> usize {
    let z3 = z3();
    let (mut total, mut largest) = (0.0, (0, String::new()));
    // decided at once (#194), read in order
    let verdicts = recant_smt::cert_par::each(certs, |c| prove(&z3, c));
    for (c, v) in certs.iter().zip(verdicts) {
        let v = v.unwrap_or_else(|e| panic!("{}: {e}", c.name));
        match &v.outcome {
            Outcome::Proved => {}
            Outcome::Refuted(cex) => panic!(
                "{}: refuted; counterexample {cex:x?}\n{}",
                c.name,
                confirm(c, cex)
            ),
            Outcome::Vacuous => panic!("{}: the premises contradict each other", c.name),
            Outcome::Unknown(why) => panic!("{}: undecided ({why})", c.name),
        }
        let form = if v.abstracted { "abstract" } else { "exact" };
        println!(
            "{test}: {:<44} proved ({form:<8}) in {:>6.3} s, rlimit {:>11}, {:>7} bytes",
            c.name,
            v.secs,
            v.rlimit,
            v.query.len()
        );
        total += v.secs;
        if v.query.len() > largest.0 {
            largest = (v.query.len(), c.name.clone());
        }
    }
    println!(
        "{test}: {} certificates proved, {total:.3} s in all; largest query {} ({} bytes)",
        certs.len(),
        largest.1,
        largest.0,
    );
    certs.len()
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn invert_certificates_on_the_real_programs() {
    let mut certs = Vec::new();
    let mut refused = Vec::new();
    for ex in examples() {
        let c = wf::check(&ex.module).expect("checked");
        for (name, target) in targets(&c) {
            let what = format!("{} {name}", ex.file);
            match cert::invert(&c, target, &what) {
                Ok(cert) => certs.push(cert),
                Err(e @ (EncodeError::Loop { .. } | EncodeError::Recursion { .. })) => {
                    refused.push(format!("{what}: {e}"))
                }
                Err(e) => panic!("{what}: {e}"),
            }
        }
    }
    let mut by_cases = Vec::new();
    for (sym, l) in lifted() {
        let c = l.checked().expect("checked");
        let what = format!("lifted {}", demangled(&sym));
        if BY_PARTS
            .iter()
            .any(|(n, k, _)| *n == what && *k == Claim::Invert)
        {
            // undecided as one query: by its parts, in its cases
            let got = cert::invert_cases(&c, Target::Main, &what);
            by_cases.push(got.unwrap_or_else(|e| panic!("{what}: {e}")));
            continue;
        }
        match cert::invert(&c, Target::Main, &what) {
            Ok(cert) => certs.push(cert),
            Err(e @ EncodeError::Loop { .. }) => refused.push(format!("{what}: {e}")),
            Err(e) => panic!("{what}: {e}"),
        }
    }
    for r in &refused {
        println!("invert: not encoded: {r}");
    }
    let listed = BY_PARTS.iter().filter(|(_, k, _)| *k == Claim::Invert);
    assert_eq!(
        by_cases.len(),
        listed.count(),
        "every BY_PARTS invert claim"
    );
    for (cert, cases) in &by_cases {
        let v = prove_cases(&z3(), cert, cases).unwrap_or_else(|e| panic!("{}: {e}", cert.name));
        assert_eq!(v.outcome, Outcome::Proved, "{}", cert.name);
        println!(
            "invert: {:<44} proved (by {} cases of its parts) in {:>6.3} s, rlimit {:>11}",
            cert.name,
            1 << cases.len(),
            v.secs,
            v.rlimit
        );
    }
    let n = prove_all("invert", &certs, &|_, _| String::new()) + by_cases.len();
    assert_eq!(
        (n, refused.len()),
        (
            EXAMPLE_PROCEDURES + LIFTED_FUNCTIONS - EXAMPLE_LOOPS - LIFTED_LOOPS,
            EXAMPLE_LOOPS + LIFTED_LOOPS
        ),
        "invert certificates, refusals"
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn lift_certificates_on_every_loop_free_lifted_function() {
    let smt_gated = llvm_ir::gate(ir::ir_host()).expect("gate");
    let mut certs = Vec::new();
    let mut refused = Vec::new();
    for (sym, l) in lifted() {
        let what = demangled(&sym);
        let f = llvm_ir::read_gated(&smt_gated, &sym).unwrap_or_else(|e| panic!("{what}: {e}"));
        // the loops the lifter unrolled, unrolled by the checker
        let f = llvm_unroll::by(&f, &l.unrolled).unwrap_or_else(|e| panic!("{what}: {e}"));
        let c = l.checked().expect("checked");
        if l.headers.is_empty() && l.unrolled.is_empty() {
            // the structural check and its rule lemmas (#178); the
            // whole-function form is the audit run's (tests/backend_audit)
            let s = recant_smt::lift_struct::certificate(&f, &l, &what);
            certs.push(s.unwrap_or_else(|e| panic!("{e}")));
            continue;
        }
        match recant_smt::cert_lift::lift(&f, &c, &recant_smt::cert_lift::Io::of(&l), &what) {
            Ok(cert) => certs.push(cert),
            Err(LiftError::Loop(e)) => refused.push(format!("{what}: {e}")),
            Err(e) => panic!("{what}: {e}"),
        }
    }
    for r in &refused {
        println!("lift: not encoded: {r}");
    }
    let n = prove_all("lift", &certs, &|_, _| String::new());
    assert_eq!(
        (n, refused.len()),
        (LIFTED_FUNCTIONS - LIFTED_LOOPS, LIFTED_LOOPS),
        "lift certificates, refusals"
    );
}

/// The preconditions are no loophole on the real functions: every one but
/// the parameter ranges and the guarded panics follows from them, and the
/// result is never poison under them (rustc marks results `noundef`), so no
/// input that rustc's caller may pass and that returns is left out of a
/// lift certificate, and the poison waiver of `out` never applies. A
/// guarded panic (`pre_*panic_*`, the `assert!` of
/// `quant::rounding_divide_by_pot`, #488) is a stated precondition: a run
/// that breaks it panics in Rust and returns no result. That precondition
/// also holds a branch on a poison guard (undefined behaviour), so the
/// functions with one are counted: a new fixture with a guard fails here
/// first and is looked at, not assumed.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn lift_preconditions_exclude_no_valid_input() {
    let cases: [(&str, &str, usize, &[&str]); 2] = [
        (
            "x86_64",
            ir::ir_host(),
            LIFTED_FUNCTIONS - LIFTED_LOOPS,
            &["kernels::quant::rounding_divide_by_pot"],
        ),
        (
            "rv32im",
            KERNELS32,
            34,
            &[
                "kernels::quant::requantize",
                "kernels::quant::rounding_divide_by_pot",
                "kernels::quant::multiply_by_quantized_multiplier",
            ],
        ),
    ];
    for (tag, ir_text, want_checked, want_guarded) in cases {
        let lift_gated = recant_lift::gate(ir_text).expect("gate");
        let smt_gated = llvm_ir::gate(ir_text).expect("gate");
        let (mut checked, mut guarded) = (0, Vec::new());
        for sym in llvm_ir::defines(ir_text) {
            let Ok(l) = recant_lift::lift_gated(&lift_gated, &sym)
                .map_err(drop)
                .and_then(|l| match l.memory {
                    None => Ok(l),
                    Some(_) => Err(()),
                })
            else {
                continue;
            };
            let f = llvm_ir::read_gated(&smt_gated, &sym).expect("read");
            let f = llvm_unroll::by(&f, &l.unrolled).expect("unrolled");
            let mut s = Script::new();
            let Ok(r) = llvm_walk::encode(&mut s, &f, "p") else {
                continue;
            };
            let (ranges, rest): (Vec<_>, Vec<_>) = r
                .pre
                .iter()
                .partition(|(n, _)| n.starts_with("pre_range_") || n.contains("panic_"));
            if ranges.iter().any(|(n, _)| n.contains("panic_")) {
                guarded.push(demangled(&sym));
            }
            for (n, t) in &ranges {
                s.assert_named(n, t);
            }
            s.raw("(check-sat)");
            let mut rest: Vec<String> = rest.iter().map(|(_, t)| t.clone()).collect();
            rest.push(not(&r.ret_poison[0]));
            s.assert(&not(&and(&rest)));
            s.raw("(check-sat)");
            let ans = solved(s.text()).expect("z3");
            let got: Vec<&str> = ans.stdout.split_whitespace().collect();
            assert_eq!(got, ["sat", "unsat"], "{tag} {}: {rest:?}", demangled(&sym));
            checked += 1;
        }
        println!("precond ({tag}): checked={checked}, guarded={guarded:?}");
        assert_eq!(checked, want_checked, "{tag} loop-free lifted functions");
        assert_eq!(
            guarded, want_guarded,
            "{tag} the functions with a guarded panic"
        );
    }
}

/// The word of a counterexample value.
pub fn word(cex: &[(String, Val)], i: usize) -> u32 {
    match cex[i].1 {
        Val::Bv(b) => b as u32,
        Val::Bool(_) => panic!("a word"),
    }
}

/// A wrong lift claim on real code: the LLVM `qr_a` against the lifted
/// `qr_b` (the same signature). It is refuted, and on the counterexample
/// the lifted `qr_b`, run by the interpreter, gives native `qr_b`, not
/// native `qr_a`.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_wrong_lift_claim_is_refuted_with_a_real_counterexample() {
    let z3 = z3();
    for (tag, ir_text) in [("x86_64", ir::ir_host()), ("rv32im", KERNELS32)] {
        let find = |p: &str| {
            llvm_ir::defines(ir_text)
                .into_iter()
                .find(|s| demangled(s) == p)
                .unwrap_or_else(|| panic!("{tag}: missing {p}"))
        };
        let (qa, qb) = (find("kernels::qr_a"), find("kernels::qr_b"));
        let f = llvm_ir::read(ir_text, &qa).expect("read");
        let lb = recant_lift::lift(ir_text, &qb).expect("lift");
        let c = lb.checked().expect("checked");
        let wrong = recant_smt::cert_lift::lift(
            &f,
            &c,
            &recant_smt::cert_lift::Io::of(&lb),
            &format!("qr_a as qr_b ({tag})"),
        )
        .expect("built");
        let Outcome::Refuted(cex) = cert::prove(&z3, &wrong).expect("decided").outcome else {
            panic!("{tag}: the wrong claim is not refuted");
        };
        let a: Vec<u32> = (0..4).map(|i| word(&cex, i)).collect();
        let end = run(&c, Dir::Forward, recant_lift::FUEL, 0, &lb.store(&a)).expect("runs");
        let (na, nb) = (
            k::qr_a(a[0], a[1], a[2], a[3]),
            k::qr_b(a[0], a[1], a[2], a[3]),
        );
        println!(
            "refuted ({tag}): qr_a as qr_b at {a:x?}: lifted qr_b gives {:x}, native qr_a {na:x}",
            end[lb.out()]
        );
        assert_eq!(end[lb.out()], nb, "{tag}");
        assert_ne!(nb, na, "{tag}");
    }
}

/// A wrong invert claim on real code: the ChaCha quarter round run twice
/// forward does not give its start back. It is refuted, and the
/// interpreter confirms the counterexample.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_wrong_invert_claim_is_refuted_with_a_real_counterexample() {
    let ex = examples()
        .into_iter()
        .find(|e| e.file == "chacha_quarter_round.rc")
        .expect("the example");
    let c = wf::check(&ex.module).expect("checked");
    let mut s = Script::new();
    let x: Vec<String> = (0..ex.module.vars.len())
        .map(|i| s.declare(&format!("x{i}"), Sort::Bv(32)))
        .collect();
    let one = encode(&mut s, &c, Target::Main, Dir::Forward, &x).expect("encoded");
    let two = encode(&mut s, &c, Target::Main, Dir::Forward, &one.store).expect("encoded");
    s.raw("(check-sat)");
    let same: Vec<String> = two.store.iter().zip(&x).map(|(a, b)| eq(a, b)).collect();
    s.assert(&not(&and(&same)));
    s.raw("(check-sat)");
    let wrong = Certificate {
        claim: Claim::Invert,
        name: "the quarter round as its own inverse".to_string(),
        query: s.text().to_string(),
        inputs: x,
        lemmas: Vec::new(),
        refine: None,
    };
    let Outcome::Refuted(cex) = cert::prove(&z3(), &wrong).expect("decided").outcome else {
        panic!("the wrong claim is not refuted");
    };
    let start: Vec<u32> = (0..cex.len()).map(|i| word(&cex, i)).collect();
    let mid = run(&c, Dir::Forward, 4, 0, &start).expect("runs");
    let end = run(&c, Dir::Forward, 4, 0, &mid).expect("runs");
    println!("refuted: twice forward from {start:x?} ends at {end:x?}");
    assert_ne!(end, start);
}
