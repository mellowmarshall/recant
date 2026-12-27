//! #732 Stage 1: the register-resident RFC 8439 ChaCha20 block written in
//! reversible R-MIR (`vetted`; recant-core-model's
//! `tests/support/chacha_reg_src.rs`, shared by `#[path]`), compiled by
//! `recant-backend` (all 28 variables in registers, r29 the constant adds'
//! one temporary: the scratch layout, #1046; #1042 spilled 7 inputs to the
//! frame). Tier 1: the structural check passes, and the
//! `backend` and `backend-back` certificates and their simulation forms
//! (`backend-sim`, `backend-back-sim`) are built, each the same text twice.
//! Tier 3 (Z3): all four prove, the simulation forms with no fallback,
//! and a mutant's program (the feedforward left out) against the RFC's
//! R-MIR is refuted, its counterexample confirmed on the emulator.

#[path = "../../../recant-core-model/tests/support/chacha_reg_src.rs"]
mod src;

use crate::chacha20_block_rv32::native;
use crate::support::{LIMIT, z3};
use recant_backend::Compiled;
use recant_backend::exec::Outcome as Emu;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp::run;
use recant_mir::ir::{Dir, Module};
use recant_mir::wf::{self, Checked};
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::sim_backend::{self, Fallbacks};
use recant_smt::{backend_cert, backend_struct};
use src::Mutant;

/// The block with `mutant`: its module and its program (the module
/// checked and compiled).
fn compiled(mutant: Mutant) -> (Module, Compiled) {
    let p = recant_syntax::parse(&src::source(mutant)).unwrap_or_else(|d| panic!("{d:?}"));
    let m = recant_mir::lower::lower(&p).unwrap_or_else(|d| panic!("{d:?}"));
    let c = wf::check(&m).unwrap_or_else(|e| panic!("{e:?}"));
    recant_mir::park::check(&c).expect("no SParked possible");
    let b = recant_backend::compile(&c).unwrap_or_else(|e| panic!("{e}"));
    (m, b)
}

/// The four certificates of the RFC's block: `backend`, `backend-back`,
/// `backend-sim`, `backend-back-sim`.
fn certificates(c: &Checked, p: &Compiled) -> [Certificate; 4] {
    let name = "chacha20_reg::main";
    let e = |e: backend_cert::BackendError| panic!("{name}: {e}");
    [
        backend_cert::backend(c, p, name).unwrap_or_else(e),
        backend_cert::backend_back(p, name).unwrap_or_else(e),
        sim_backend::backend(c, p, name).unwrap_or_else(e),
        sim_backend::backend_back(c, p, name).unwrap_or_else(e),
    ]
}

/// The structural check passes and the four certificates are built, each
/// the same query twice; the layout keeps every variable in its register
/// and r29 as a temporary, with no memory instruction. The program is the one the certificates are about: on RFC 8439
/// §2.3.2's inputs it gives `block_words` (the native ChaCha20) and runs
/// back to its start, and both mutants give other words.
#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_register_resident_chacha20_certificates_are_built() {
    let (m, p) = compiled(Mutant::None);
    let c = wf::check(&m).expect("checked");
    assert_eq!(m.vars.len(), src::VARS);
    assert_eq!(m.main.blocks[0].body.len(), src::STATEMENTS);
    assert_eq!(src::STATEMENTS, 32 + 80 * src::QR_STATEMENTS);
    let key: [u8; 32] = core::array::from_fn(|i| i as u8);
    let nonce = [0, 0, 0, 9, 0, 0, 0, 0x4a, 0, 0, 0, 0];
    let s = src::start(&key, 1, &nonce);
    let ends = |b: &Compiled| match b.run(b.load(&s, EmuDir::Forward), LIMIT) {
        Emu::Done(end) => end,
        o => panic!("{o:?}"),
    };
    let end = ends(&p);
    assert_eq!(src::keystream(&end), native::block_words(&key, 1, &nonce));
    assert_eq!(
        p.run(p.load(&end, EmuDir::Backward), LIMIT),
        Emu::Done(s.clone())
    );
    for mutant in [Mutant::Rot15, Mutant::NoFeedforward] {
        let (_, b) = compiled(mutant);
        assert_ne!(
            src::keystream(&ends(&b)),
            src::keystream(&end),
            "{mutant:?}"
        );
    }
    let l = p.layout;
    assert_eq!(
        (
            l.is_scratch(),
            l.is_spilled(),
            l.resident_vars(),
            l.first_temp()
        ),
        (true, false, 28, 29)
    );
    assert!(!p.uses_memory() && recant_backend::scratch::plain(&p.program));
    backend_struct::check(&c, &p).unwrap_or_else(|e| panic!("{e}"));
    let (a, b) = (certificates(&c, &p), certificates(&c, &p));
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.query, y.query, "{:?}", x.claim);
        println!(
            "{:?}: {} query bytes, {} lemmas",
            x.claim,
            x.query.len(),
            x.lemmas.len()
        );
    }
}

/// Z3 proves `backend` and `backend-back` (PISA-T runs the R-MIR forward
/// and backward) and their simulation forms with no fallback; each
/// verdict's time and most rlimit spent is printed (0 for an answer the
/// cache kept). A mutant's program, the feedforward left out, against the
/// RFC's R-MIR: `backend` is refuted, and on the counterexample the
/// emulator gives the mutant's R-MIR end, not the RFC's. (The first
/// rotation by 15 is the RFC vectors' near miss, in Tier 1: against it Z3
/// compares two unshared 960-step circuits and runs out of its memory.)
#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_register_resident_chacha20_is_certified() {
    let (m, p) = compiled(Mutant::None);
    let c = wf::check(&m).expect("checked");
    let z3 = z3();
    let certs = certificates(&c, &p);
    let verdicts = recant_smt::cert_par::each(&certs, |x| {
        cert::prove(&z3, x).unwrap_or_else(|e| panic!("{:?}: {e}", x.claim))
    });
    for (x, v) in certs.iter().zip(&verdicts) {
        println!(
            "{:?} {}: {:?}, {:.2} s, rlimit {} ({} lemmas)",
            x.claim,
            x.name,
            v.outcome,
            v.secs,
            v.rlimit,
            x.lemmas.len()
        );
        assert!(matches!(v.outcome, Outcome::Proved), "{:?}", x.claim);
    }
    for back in [false, true] {
        let f = sim_backend::fallbacks(&c, &p, back).expect("fallbacks");
        assert_eq!(f, Fallbacks::default(), "back {back}");
    }
    let (mm, pm) = compiled(Mutant::NoFeedforward);
    let cm = wf::check(&mm).expect("checked");
    let wrong = backend_cert::backend(
        &c,
        &pm,
        "chacha20_reg::main (no feedforward) against the RFC's",
    )
    .expect("built");
    let v = cert::prove(&z3, &wrong).expect("decided");
    println!(
        "near miss: {:?}, {:.2} s, rlimit {}",
        wrong.claim, v.secs, v.rlimit
    );
    let Outcome::Refuted(cex) = v.outcome else {
        panic!("the mutant's program is not refuted: {:?}", v.outcome);
    };
    let start: Vec<u32> = (0..src::VARS)
        .map(|i| crate::proof_helpers::word(&cex, i))
        .collect();
    let rfc = run(&c, Dir::Forward, 1, 1, &start).expect("runs");
    let mutant = run(&cm, Dir::Forward, 1, 1, &start).expect("runs");
    let emu = pm.run(pm.load(&start, EmuDir::Forward), LIMIT);
    assert_eq!(emu, Emu::Done(mutant));
    assert_ne!(emu, Emu::Done(rfc));
}
