//! The backend simulation certificates with the data memory, park flags
//! and stop codes (#334): `backend-sim` and `backend-back-sim` of every
//! memory program, `array_reverse.rc` (a loop) included, built twice to
//! the same text (no solver), then proved.

use crate::backend_memory::memory_programs;
use crate::proof_helpers::prove_all;
use recant_mir::wf;
use recant_smt::cert::Certificate;
use recant_smt::sim_backend::{backend, backend_back};

/// `backend-sim` and `backend-back-sim` of every memory program.
pub fn sim_certificates() -> Vec<Certificate> {
    let mut out = Vec::new();
    for (name, m, p) in memory_programs() {
        let c = wf::check(&m).expect("checked");
        out.push(backend(&c, &p, &name).unwrap_or_else(|e| panic!("{name}: {e}")));
        out.push(
            backend_back(&c, &p, &format!("{name} back")).unwrap_or_else(|e| panic!("{name}: {e}")),
        );
    }
    out
}

/// Each is built, twice to the same text, in `QF_ABV`; `array_reverse.rc`
/// is among them.
#[test]
fn every_memory_program_builds_its_simulation_certificates() {
    let (a, b) = (sim_certificates(), sim_certificates());
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.query, y.query, "{}", x.name);
        assert!(x.query.starts_with("(set-logic QF_ABV)"), "{}", x.name);
    }
    // 9 examples, 13 programs (the four with a memory size also at 0)
    assert_eq!(a.len(), 2 * 13);
    assert!(a.iter().any(|c| c.name == "array_reverse.rc msize 4"));
}

/// Every certificate proves.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_memory_program_simulation_certificate_proves() {
    let certs = sim_certificates();
    let n = prove_all("backend-sim memory", &certs, &|_, _| String::new());
    assert_eq!(n, certs.len());
}
