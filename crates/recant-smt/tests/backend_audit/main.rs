//! The audit run's cross-check of the structural backend check (#170,
//! scripts/ship/tiers.md): on every compiled program (each example
//! procedure as `main`, each lifted function), the structural check
//! passes, and so do the certificates it stands in for in the solver
//! suite: `backend-sim` with every word run by the encoding (no
//! statement span), and, for each program slice 1's encoder takes (no
//! loop, no recursion), the whole-function `backend` and `backend-back`.
//! It is its own test binary, so the solver suite (`--test certs --
//! --ignored`) never runs it; run it by hand:
//! `cargo test -p recant-smt --test backend_audit -- --ignored --nocapture`.

#[allow(dead_code)]
#[path = "../certs/support.rs"]
mod support;

use recant_mir::ir::Dir;
use recant_mir::wf;
use recant_smt::backend_cert;
use recant_smt::backend_struct::check;
use recant_smt::cert::{Certificate, Outcome, prove};
use recant_smt::rmir::{self, Target};
use recant_smt::sim_backend::backend_words;
use recant_smt::smtlib::{Script, Sort};
use support::{compiled_examples, compiled_lifted, z3};

/// Does slice 1's encoder take `main` of `c` (no loop, no recursion)?
fn loop_free(c: &recant_mir::wf::Checked) -> bool {
    let mut s = Script::new();
    let x: Vec<String> = (0..c.module().vars.len())
        .map(|i| s.declare(&format!("x{i}"), Sort::Bv(32)))
        .collect();
    rmir::encode(&mut s, c, Target::Main, Dir::Forward, &x).is_ok()
}

#[test]
#[ignore = "audit: the whole-function backend certificates, the structural check's cross-check"]
fn whole_function_backend_certificates_agree_with_the_structural_check() {
    let z3 = z3();
    let mut all = compiled_examples();
    all.extend(compiled_lifted());
    let (mut words, mut whole) = (0, 0);
    for b in &all {
        let c = wf::check(&b.module).expect("checked");
        let p = &b.compiled;
        check(&c, p).unwrap_or_else(|e| panic!("{}: structural: {e}", b.name));
        let mut certs: Vec<Certificate> = vec![backend_words(&c, p, &b.name).expect("built")];
        words += 1;
        if loop_free(&c) {
            certs.push(backend_cert::backend(&c, p, &b.name).expect("built"));
            certs.push(backend_cert::backend_back(p, &b.name).expect("built"));
            whole += 2;
        }
        for cert in certs {
            let v = prove(&z3, &cert).unwrap_or_else(|e| panic!("{}: {e}", b.name));
            assert_eq!(v.outcome, Outcome::Proved, "{} {:?}", b.name, cert.claim);
            println!(
                "audit: {:<44} {:?} proved in {:.3} s",
                b.name, cert.claim, v.secs
            );
        }
    }
    println!(
        "audit: {} programs pass the structural check; {words} backend-sim (every word) and {whole} whole-function certificates agree",
        all.len()
    );
}
