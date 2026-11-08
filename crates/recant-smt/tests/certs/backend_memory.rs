//! The backend certificates with the data memory and park flags (#332):
//! `backend` and `backend-back` of every memory example that the R-MIR
//! encoder takes (loop-free), compiled at its run lines' memory size and,
//! when it still uses park flags, with none; built twice to the same text
//! (no solver), then proved. The certificates that stay refused for a
//! program that uses the memory or flags (the simulation forms, the
//! structural check, the memory rules' lemmas) say so with one reason.

use crate::proofs::prove_all;
use crate::support::memory_examples;
use recant_backend::{Compiled, MEMORY_REFUSED, compile, compile_mem};
use recant_mir::ir::Module;
use recant_mir::wf;
use recant_smt::backend_cert::{BackendError, backend, backend_back, backend_backward};
use recant_smt::cert::Certificate;
use recant_smt::rmir::EncodeError;
use recant_smt::{backend_struct, sim_backend};

/// Every memory example compiled at its memory size and with none, when
/// that program uses the memory or park flags: its name, module and code.
pub fn memory_programs() -> Vec<(String, Module, Compiled)> {
    let mut out = Vec::new();
    for ex in memory_examples() {
        let c = wf::check(&ex.module).expect("checked");
        let msize = (ex.runs[0].start.len() - ex.module.vars.len()) as u32;
        let both = [(msize, compile_mem(&c, msize)), (0, compile(&c))];
        for (n, (k, p)) in both.into_iter().enumerate() {
            let p = p.unwrap_or_else(|e| panic!("{}: {e}", ex.file));
            if p.uses_memory() && (n == 0 || msize != 0) {
                out.push((format!("{} msize {k}", ex.file), ex.module.clone(), p));
            }
        }
    }
    out
}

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

/// Each certificate is built, twice to the same text; the simulation
/// forms and the structural check still refuse, with the one reason.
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
    for (name, m, p) in memory_programs() {
        let c = wf::check(&m).expect("checked");
        let sim = sim_backend::backend(&c, &p, "m")
            .err()
            .map(|e| e.to_string());
        assert!(sim.is_some_and(|e| e.contains(MEMORY_REFUSED)), "{name}");
        let back = sim_backend::backend_back(&c, &p, "m")
            .err()
            .map(|e| e.to_string());
        assert!(back.is_some_and(|e| e.contains(MEMORY_REFUSED)), "{name}");
        let s = backend_struct::check(&c, &p).err();
        assert_eq!(s.as_deref(), Some(MEMORY_REFUSED), "{name}");
    }
}

/// Every certificate proves.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_memory_program_backend_certificate_proves() {
    let certs = certificates();
    let n = prove_all("backend memory", &certs, &|_, _| String::new());
    assert_eq!(n, certs.len());
}
