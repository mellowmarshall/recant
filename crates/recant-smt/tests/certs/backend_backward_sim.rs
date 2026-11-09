//! The backward simulation form (#418): `backend-sim backward` of every
//! memory program, `array_reverse.rc` (a loop, whose backward run no
//! whole-run certificate covers) included, built twice to the same text
//! (no solver), then proved.

use crate::backend_memory::memory_programs;
use crate::proofs::prove_all;
use recant_mir::wf;
use recant_smt::cert::Certificate;
use recant_smt::sim_backend::backend_backward;

/// `backend-sim backward` of every memory program.
pub fn backward_certificates() -> Vec<Certificate> {
    let mut out = Vec::new();
    for (name, m, p) in memory_programs() {
        let c = wf::check(&m).expect("checked");
        out.push(backend_backward(&c, &p, &name).unwrap_or_else(|e| panic!("{name}: {e}")));
    }
    out
}

/// Each is built, twice to the same text, in `QF_ABV`; `array_reverse.rc`
/// is among them.
#[test]
fn every_memory_program_builds_its_backward_form() {
    let (a, b) = (backward_certificates(), backward_certificates());
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.query, y.query, "{}", x.name);
        assert!(x.query.starts_with("(set-logic QF_ABV)"), "{}", x.name);
    }
    assert_eq!(a.len(), 13);
    assert!(
        a.iter()
            .any(|c| c.name == "array_reverse.rc msize 4 backward")
    );
}

/// Every certificate proves.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_memory_program_backward_form_proves() {
    let certs = backward_certificates();
    let n = prove_all("backend-sim backward", &certs, &|_, _| String::new());
    assert_eq!(n, certs.len());
}
