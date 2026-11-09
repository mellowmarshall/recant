//! The backward simulation form (#418): `backend-sim backward` of every
//! memory program, `array_reverse.rc` (a loop, whose backward run no
//! whole-run certificate covers) included, built twice to the same text
//! (no solver), then proved.

use crate::backend_memory::memory_programs;
use crate::backend_memory_near::{changed, module, outcome, refuted};
use crate::backend_memory_sim_near::parsed;
use crate::proofs::prove_all;
use recant_backend::compile_mem;
use recant_mir::wf;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::sim_backend::{
    backend, backend_back, backend_back_words, backend_backward, backend_words,
};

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

/// Proved, each of `certs`.
fn proved(certs: &[Result<Certificate, recant_smt::backend_cert::BackendError>]) {
    for c in certs {
        let c = c.as_ref().expect("built");
        assert_eq!(outcome(c), Outcome::Proved, "{}", c.name);
    }
}

/// `array_reverse.rc` without the second trap stub of its last `t <=>
/// m[i]` (the backward run's check before the access; without the first
/// statement's, the program is still right: backward, the last one,
/// undone first, checks the same `i`): the forward run is unchanged,
/// so `backend-sim` and `backend-back-sim` of its words still prove (a
/// backward run from where a forward run stops retraces it; their
/// structural check refuses the edited step), and no whole-run
/// certificate is made of a loop; the backward form, from a body end with
/// `i` past the memory, reaches the access and is refuted.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_loop_without_its_backward_stub_is_refuted_backward() {
    let m = module("array_reverse.rc");
    let c = wf::check(&m).expect("checked");
    let p = compile_mem(&c, 4).expect("compiles");
    let near = changed(&p, &|a| {
        let ls: Vec<&str> = a.lines().collect();
        // the last statement's: s0's stub is not needed backward, where s2
        // (the same `m[i]`) is undone first
        let at = ls
            .iter()
            .rposition(|l| l.trim() == "EXCH r3, [r1]")
            .expect("the access");
        assert_eq!(ls[at + 1].trim(), "BNZ r6, 4", "the second stub");
        let mut out: Vec<&str> = ls[..=at].to_vec();
        out.extend(&ls[at + 6..]);
        out.join("\n") + "\n"
    });
    let what = "near: array_reverse.rc, no backward stub";
    proved(&[
        backend_words(&c, &near, what),
        backend_back_words(&c, &near, what),
    ]);
    refuted(&backend_backward(&c, &near, what).expect("built"));
}

/// Double fault (b) in a loop (`burn a; wake a` each round): the real
/// program proves all three simulation claims; without `BURN w`, a
/// backward run meets `BURN a` with `a` parked and stops with `TPark`
/// where the inverse stops with `SHorizon`. The forward claims of its
/// words still prove; the backward form refutes it (the whole-run `backend backward`,
/// which refuted it loop-free, is not made of a loop).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn double_fault_b_in_a_loop_without_its_second_burn_is_refuted_backward() {
    let m = parsed(
        "a i n\nprocedure main\n  from i == 0 do\n    burn a;\n    wake a;\n    i += 1\n  loop\n    skip\n  until i == n",
    );
    let c = wf::check(&m).expect("checked");
    let p = compile_mem(&c, 0).expect("compiles");
    assert!(p.uses_memory());
    let what = "double fault (b) in a loop";
    let all = |p| {
        [
            backend(&c, p, what),
            backend_back(&c, p, what),
            backend_backward(&c, p, what),
        ]
    };
    proved(&all(&p));
    // `burn a` is `BURN r1; BURN w`: the second line left out
    let near = changed(&p, &|a| {
        let ls: Vec<&str> = a.lines().collect();
        let at = ls
            .iter()
            .position(|l| l.trim() == "BURN r1")
            .expect("burn a");
        assert!(ls[at + 1].trim().starts_with("BURN "), "BURN w");
        let mut out = ls[..=at].to_vec();
        out.extend(&ls[at + 2..]);
        out.join("\n") + "\n"
    });
    proved(&[
        backend_words(&c, &near, what),
        backend_back_words(&c, &near, what),
    ]);
    refuted(
        &backend_backward(&c, &near, "near: double fault (b) in a loop, no BURN w").expect("built"),
    );
}

/// A memory program whose procedure calls (its link saved on the stack,
/// [`crate::backend_call_transfers::nested`]) proves all three simulation
/// claims, the backward form included: a backward call enters `p` at its
/// return, undoes its saving exit and its call of `q` (`uncall q`).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_procedure_that_calls_proves_the_backward_form() {
    let (m, p) = crate::backend_call_transfers::nested();
    let c = wf::check(&m).expect("checked");
    let what = "nested calls";
    proved(&[
        backend(&c, &p, what),
        backend_back(&c, &p, what),
        backend_backward(&c, &p, what),
    ]);
}
