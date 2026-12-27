//! The call code's stretches as their lemmas say in the simulation forms
//! (#396): a call's `ADDI r31`s (near and long), a procedure's exit
//! (`ADDI r31; NEG r31`), a saving entry's and exit's `ADDI r30`, and
//! `main`'s stack start and end ([`recant_smt::backend_link::stretches`]).
//!
//! - **Counted** ([`fallbacks`]'s `links`): the stretch starts reached
//!   forward, and the stretch ends reached backward, whose words ran by the
//!   encoding, over every example and every memory program. Main: every
//!   one (no call code had a lemma the simulation used). Here: 0 and 0,
//!   pinned.
//! - **The lemmas**: every placed stretch of those programs proves, both
//!   with every flag live and with park flags (the stretch's register's
//!   flag live); without that premise each is refuted (a parked `r31` or
//!   `r30` stops the `ADDI` with `TPark`).

use crate::backend_memory::memory_programs;
use crate::backend_memory_near::refuted;
use crate::proof_helpers::prove_all;
use crate::support::examples;
use recant_backend::rules::flows::{Flow, LinkAdd, flow};
use recant_backend::{Compiled, compile};
use recant_mir::ir::Module;
use recant_mir::wf;
use recant_smt::backend_rules::{
    flow_lemma, flow_lemma_with, parked_flow_lemma, parked_flow_lemma_with,
};
use recant_smt::backend_struct;
use recant_smt::cert::Certificate;
use recant_smt::sim_backend::fallbacks;

/// Every example compiled (words alone), and every memory program.
pub fn programs() -> Vec<(String, Module, Compiled)> {
    let mut out = Vec::new();
    for ex in examples() {
        let c = wf::check(&ex.module).expect("checked");
        let p = compile(&c).unwrap_or_else(|e| panic!("{}: {e}", ex.file));
        out.push((ex.file.clone(), ex.module.clone(), p));
    }
    out.extend(memory_programs());
    out
}

/// The call templates' placed instances of every program, with their
/// program's memory flag.
fn placed() -> Vec<(bool, recant_smt::backend_flow::Placed)> {
    let mut out = Vec::new();
    for (name, m, p) in programs() {
        let c = wf::check(&m).expect("checked");
        let r = backend_struct::check(&c, &p).unwrap_or_else(|e| panic!("{name}: {e}"));
        let links = r
            .flow_lemmas
            .into_iter()
            .filter(|pl| flow(&pl.inst.flow).is_some_and(|f| !f.links.is_empty()));
        out.extend(links.map(|pl| (p.uses_memory(), pl)));
    }
    out
}

/// No stretch of the call code runs by the encoding, forward or backward,
/// in any example or memory program (main: every one). Light: about 1 s
/// (builds every program's simulation queries without a solver).
#[test]
fn every_call_code_stretch_runs_as_its_lemma() {
    let (mut forward, mut backward) = (0, 0);
    for (name, m, p) in programs() {
        let c = wf::check(&m).expect("checked");
        let f = fallbacks(&c, &p, false).unwrap_or_else(|e| panic!("{name}: {e}"));
        let b = fallbacks(&c, &p, true).unwrap_or_else(|e| panic!("{name}: {e}"));
        println!(
            "{name}: stretches forward {}, backward {}",
            f.links, b.links
        );
        forward += f.links;
        backward += b.links;
    }
    println!("stretches run by the encoding: forward {forward}, backward {backward}");
    assert_eq!((forward, backward), (0, 0));
}

/// Every placed stretch's lemma proves, with every flag live in a program
/// of words alone and with park flags in a memory program.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_call_code_stretch_lemma_proves() {
    let certs: Vec<Certificate> = placed()
        .into_iter()
        .map(|(mem, pl)| match mem {
            false => flow_lemma(&pl),
            true => parked_flow_lemma(&pl),
        })
        .collect::<Result<_, _>>()
        .expect("built");
    assert!(certs.len() >= 10, "{} stretch lemmas", certs.len());
    prove_all("call code stretches", &certs, &|_, _| String::new());
}

/// Without the premise that the stretch's register is live, each memory
/// program's stretch lemma with park flags is refuted.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_stretch_lemma_without_its_live_register_is_refuted() {
    let mut n = 0;
    for (_, pl) in placed().into_iter().filter(|(mem, _)| *mem) {
        let f = flow(&pl.inst.flow).expect("a template");
        let near = parked_flow_lemma_with(f, &pl, false).expect("built");
        refuted(&near);
        n += 1;
    }
    assert!(n > 0);
}

/// A stretch lemma whose template states the wrong meaning is refuted: a
/// procedure's exit without its negation (`r31 + exit - entry`), and
/// `main`'s stack start subtracting its frame.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_stretch_lemma_of_the_wrong_meaning_is_refuted() {
    let (mut exits, mut starts) = (0, 0);
    for (_, pl) in placed() {
        let f = flow(&pl.inst.flow).expect("a template");
        let links: Vec<LinkAdd> = match f.name {
            "exit" => f
                .links
                .iter()
                .map(|l| LinkAdd { neg: false, ..*l })
                .collect(),
            "main-start" if pl.inst.k != 0 => f
                .links
                .iter()
                .map(|l| LinkAdd { add: "-{k}", ..*l })
                .collect(),
            _ => continue,
        };
        let wrong = Flow {
            links: Box::leak(links.into_boxed_slice()),
            ..*f
        };
        refuted(&flow_lemma_with(&wrong, &pl).expect("built"));
        match f.name {
            "exit" => exits += 1,
            _ => starts += 1,
        }
    }
    assert!(exits > 0 && starts > 0, "{exits} exits, {starts} starts");
}
