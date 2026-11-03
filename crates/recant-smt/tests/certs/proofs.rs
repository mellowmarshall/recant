//! The certificates on the real programs, proved by Z3 and checked again
//! from the kept files: `invert` for every procedure of the examples and
//! every lifted function that the encoder takes, `lift` for every lifted
//! function whose IR is loop-free. Each prints its table (the solver times
//! and the query sizes). Needs Z3 (scripts/smt/setup.sh).

use crate::support::{cert_dir, demangled, examples, ir, lifted, targets, z3};
use recant_mir::wf;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::llvm_ir;
use recant_smt::rmir::{EncodeError, Target};

/// Prove every certificate, keep it, check the kept file again; print a
/// line per certificate and a summary; gives how many were proved.
fn prove_all(test: &str, certs: &[Certificate]) -> usize {
    let z3 = z3();
    let dir = cert_dir(test);
    let (mut total, mut largest) = (0.0, (0, String::new()));
    for c in certs {
        let v = cert::prove(&z3, c).unwrap_or_else(|e| panic!("{}: {e}", c.name));
        match &v.outcome {
            Outcome::Proved => {}
            Outcome::Refuted(cex) => panic!("{}: refuted; counterexample {cex:x?}", c.name),
            Outcome::Vacuous => panic!("{}: the premises contradict each other", c.name),
            Outcome::Unknown(why) => panic!("{}: undecided ({why})", c.name),
        }
        let path = cert::write(c, &v, &dir).unwrap_or_else(|e| panic!("{e}"));
        let again = cert::recheck(&z3, &path).unwrap_or_else(|e| panic!("{e}"));
        let form = if v.abstracted { "abstract" } else { "exact" };
        println!(
            "{test}: {:<44} unsat ({form:<8}) in {:>6.3} s (recheck {:>6.3} s), {:>7} bytes",
            c.name,
            v.secs,
            again,
            v.query.len()
        );
        total += v.secs;
        if v.query.len() > largest.0 {
            largest = (v.query.len(), c.name.clone());
        }
    }
    println!(
        "{test}: {} certificates proved and rechecked, {total:.3} s in all; largest query {} ({} bytes); kept in {}",
        certs.len(),
        largest.1,
        largest.0,
        dir.display()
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
    for (sym, l) in lifted() {
        let c = l.checked().expect("checked");
        let what = format!("lifted {}", demangled(&sym));
        match cert::invert(&c, Target::Main, &what) {
            Ok(cert) => certs.push(cert),
            Err(e @ EncodeError::Loop { .. }) => refused.push(format!("{what}: {e}")),
            Err(e) => panic!("{what}: {e}"),
        }
    }
    for r in &refused {
        println!("invert: not encoded: {r}");
    }
    let n = prove_all("invert", &certs);
    assert!(n >= 20, "{n} invert certificates");
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn lift_certificates_on_every_loop_free_lifted_function() {
    let mut certs = Vec::new();
    let mut refused = Vec::new();
    for (sym, l) in lifted() {
        let what = demangled(&sym);
        let f = llvm_ir::read(ir::ir(), &sym).unwrap_or_else(|e| panic!("{what}: {e}"));
        let c = l.checked().expect("checked");
        match cert::lift(&f, &c, &l.inputs, &what) {
            Ok(cert) => certs.push(cert),
            Err(e) if e.contains("loop") => refused.push(format!("{what}: {e}")),
            Err(e) => panic!("{what}: {e}"),
        }
    }
    for r in &refused {
        println!("lift: not encoded: {r}");
    }
    let n = prove_all("lift", &certs);
    assert!(n >= 10, "{n} lift certificates");
}
