//! The backend certificates with the data memory and park flags (#332):
//! `backend` and `backend-back` of every memory example that the R-MIR
//! encoder takes (loop-free), compiled at its run lines' memory size and,
//! when it still uses park flags, with none; built twice to the same text
//! (no solver), then proved. The simulation forms, the structural check
//! and the memory rules' lemmas are tests/certs/backend_memory_sim.rs and
//! backend_memory_rules.rs (#334).

use crate::proof_helpers::prove_all;
use recant_mir::wf;
use recant_smt::backend_cert::{BackendError, backend, backend_back, backend_backward};
use recant_smt::cert::Certificate;
use recant_smt::rmir::EncodeError;

pub use crate::proof_helpers::memory_programs;

/// The `backend` and `backend-back` certificates of every loop-free memory
/// program; a program with a loop is refused by the R-MIR encoder.
fn certificates() -> Vec<Certificate> {
    let mut out = Vec::new();
    for (name, m, p) in memory_programs() {
        let c = wf::check(&m).expect("checked");
        match backend(&c, &p, &name) {
            Ok(cert) => out.push(cert),
            Err(BackendError::Rmir(EncodeError::Loop { .. })) => continue,
            Err(e) => panic!("{name}: {e}"),
        }
        out.push(backend_back(&p, &name).unwrap_or_else(|e| panic!("{name}: {e}")));
        out.push(backend_backward(&c, &p, &name).unwrap_or_else(|e| panic!("{name}: {e}")));
    }
    out
}

/// Each certificate is built, twice to the same text.
#[test]
fn every_memory_program_builds_its_backend_certificates() {
    let (a, b) = (certificates(), certificates());
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.query, y.query, "{}", x.name);
        assert!(x.query.starts_with("(set-logic QF_ABV)"), "{}", x.name);
    }
    // 8 loop-free examples, 11 programs: the three with a memory size
    // twice (at it and at 0)
    assert_eq!(a.len(), 3 * 11);
}

/// Every certificate proves.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_memory_program_backend_certificate_proves() {
    let certs = certificates();
    let n = prove_all("backend memory", &certs, &|_, _| String::new());
    assert_eq!(n, certs.len());
}
