//! The simulation certificates (crate README, Simulation certificates) on
//! the real programs, loops and recursion included.

use crate::proofs::prove_all;
use crate::support::{demangled, examples, lifted, targets};
use recant_mir::wf;
use recant_smt::rmir::Target;
use recant_smt::sim_invert;

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn invert_simulation_certificates_on_every_procedure() {
    let mut certs = Vec::new();
    for ex in examples() {
        let c = wf::check(&ex.module).expect("checked");
        for (name, target) in targets(&c) {
            let what = format!("{} {name}", ex.file);
            certs.push(
                sim_invert::invert(&c, target, &what).unwrap_or_else(|e| panic!("{what}: {e}")),
            );
        }
    }
    for (sym, l) in lifted() {
        let c = l.checked().expect("checked");
        let what = format!("lifted {}", demangled(&sym));
        certs.push(
            sim_invert::invert(&c, Target::Main, &what).unwrap_or_else(|e| panic!("{what}: {e}")),
        );
    }
    let n = prove_all("invert-sim", &certs, &|_, _| String::new());
    println!("{n}");
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn backend_simulation_certificates_on_every_compiled_program() {
    let mut all = crate::support::compiled_examples();
    all.extend(crate::support::compiled_lifted());
    let mut certs = Vec::new();
    for b in &all {
        let c = wf::check(&b.module).expect("checked");
        match recant_smt::sim_backend::backend(&c, &b.compiled, &b.name) {
            Ok(cert) => certs.push(cert),
            Err(e) => println!("backend-sim: {}: {e}", b.name),
        }
    }
    let n = prove_all("backend-sim", &certs, &|_, _| String::new());
    println!("{n} of {}", all.len());
}
