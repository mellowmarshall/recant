//! The call code's transfers as their lemmas say in the simulation forms
//! (#418): a call's `SWAPBR`s into its callee and back, and `main`'s
//! `HALT` ([`recant_smt::backend_transfer`]).
//!
//! - **Counted** ([`fallbacks`]'s `transfers`): the transfer starts
//!   reached forward and the transfer ends reached backward whose words
//!   ran by the encoding, over every example and every memory program;
//!   and the link `EXCH`s reached (`exchs`), which still run by the
//!   encoding. Pinned.
//! - **The lemmas**: every call's transfer lemma and every program's
//!   `HALT` lemma proves, with park flags in a memory program (r31 live).

use crate::backend_call_links::programs;
use crate::backend_memory_near::refuted;
use crate::proofs::prove_all;
use recant_mir::wf;
use recant_smt::backend_struct;
use recant_smt::backend_transfer::{Transfer, halt_lemma, lemma, transfers};
use recant_smt::cert::Certificate;
use recant_smt::sim_backend::fallbacks;
use recant_smt::sim_relation::Relation;

/// No transfer runs by the encoding, forward or backward, in any example
/// or memory program; the link `EXCH`s still do. Light: about 1 s (builds
/// every program's simulation queries without a solver).
#[test]
fn every_call_transfer_runs_as_its_lemma() {
    let mut n = [0; 4];
    for (name, m, p) in programs() {
        let c = wf::check(&m).expect("checked");
        let f = fallbacks(&c, &p, false).unwrap_or_else(|e| panic!("{name}: {e}"));
        let b = fallbacks(&c, &p, true).unwrap_or_else(|e| panic!("{name}: {e}"));
        n[0] += f.transfers;
        n[1] += b.transfers;
        n[2] += f.exchs;
        n[3] += b.exchs;
        // the spans, paths and stretches stay as before
        assert_eq!((f.spans, f.paths, f.links), (0, 0, 0), "{name}");
    }
    println!(
        "transfers run by the encoding: forward {}, backward {}; link EXCHs forward {}, backward {}",
        n[0], n[1], n[2], n[3]
    );
    assert_eq!(n, [0, 0, 0, 0]);
}

/// Every program's call transfers and `main`'s `HALT`, with the program's
/// words and memory flag.
fn lemmas(live: bool) -> Vec<(Transfer, Certificate)> {
    let mut out = Vec::new();
    for (name, m, p) in programs() {
        let c = wf::check(&m).expect("checked");
        let r = backend_struct::check(&c, &p).unwrap_or_else(|e| panic!("{name}: {e}"));
        let prog = &p.program.machine.prog;
        let flags = p.uses_memory().then_some(live);
        for t in transfers(&r.flow_placed).expect("transfers") {
            out.push((t, lemma(prog, &t, flags).expect("built")));
        }
        let halt = Relation::of(&m, &p).expect("relation").codes[0].exit;
        let t = Transfer { site: halt, entry: halt, exit: halt };
        out.push((t, halt_lemma(prog, halt, p.uses_memory()).expect("built")));
    }
    out
}

/// Every transfer lemma and `HALT` lemma proves.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_call_transfer_lemma_proves() {
    let certs: Vec<Certificate> = lemmas(true).into_iter().map(|(_, c)| c).collect();
    assert!(certs.len() >= 20, "{} lemmas", certs.len());
    prove_all("call transfers", &certs, &|_, _| String::new());
}
