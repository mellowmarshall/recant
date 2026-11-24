//! The branch pairs of a program with memory or park flags as their flow
//! lemmas with park flags (#386): `backend-sim` and `backend-back-sim` run
//! each path as its lemma says, as for a program of words alone, on a
//! lemma from a free flag on every register with the condition register's
//! live, every flag unchanged at the path's end.

use crate::backend_far_join::program;
use crate::backend_memory::memory_programs;
use crate::backend_memory_near::{outcome, refuted};
use crate::backend_memory_sim_near::parsed;
use recant_backend::compile_mem;
use recant_backend::rules::flows::{FLOWS, Flow, To};
use recant_mir::wf;
use recant_smt::backend_flow::Placed;
use recant_smt::backend_rules::{flow_lemma_with, parked_flow_lemma, parked_flow_lemma_with};
use recant_smt::backend_struct;
use recant_smt::cert::Outcome;
use recant_smt::sim_backend::{backend, backend_back};
use std::collections::BTreeSet;

/// The placed branch pairs whose lemmas the memory programs rely on.
fn memory_flow_lemmas() -> BTreeSet<Placed> {
    let mut out = BTreeSet::new();
    for (name, m, p) in memory_programs() {
        let c = wf::check(&m).expect("checked");
        let r = backend_struct::check(&c, &p).unwrap_or_else(|e| panic!("{name}: {e}"));
        out.extend(r.flow_lemmas);
    }
    out
}

/// A memory program's simulation certificates carry each of its branch
/// pairs' lemmas with park flags, not the lemma that takes every flag
/// live, and each pair on a resident home register's parked stop lemma
/// (#784).
#[test]
fn a_memory_program_carries_its_branch_pairs_lemmas_with_park_flags() {
    let mut pairs = 0;
    for (name, m, p) in memory_programs() {
        let c = wf::check(&m).expect("checked");
        let r = backend_struct::check(&c, &p).unwrap_or_else(|e| panic!("{name}: {e}"));
        let paths = r
            .flow_lemmas
            .iter()
            .filter(|pl| {
                recant_backend::rules::flows::flow(&pl.inst.flow)
                    .is_some_and(|f| f.links.is_empty())
            })
            .count();
        // the canonical placements of the real pairs on a home register
        let cond = p.layout.cond();
        let homes = r
            .flow_placed
            .iter()
            .filter(|pl| {
                let f = recant_backend::rules::flows::flow(&pl.inst.flow);
                let c = f.and_then(|f| f.roles.iter().position(|r| *r == "c"));
                c.is_some_and(|k| pl.inst.regs[k] != cond)
            })
            .map(|pl| {
                recant_smt::backend_place::canonical(pl)
                    .expect("canonical")
                    .0
            })
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        for cert in [
            backend(&c, &p, &name).expect("built"),
            backend_back(&c, &p, &name).expect("built"),
        ] {
            let flows: Vec<&str> = cert
                .lemmas
                .iter()
                .map(|l| l.name.as_str())
                .filter(|n| n.starts_with("flow "))
                .collect();
            let stops = flows.iter().filter(|n| n.ends_with(" parked stop"));
            assert_eq!(stops.count(), homes, "{name}");
            let parked = flows.iter().filter(|n| n.ends_with(" parked"));
            assert_eq!(parked.count(), paths, "{name}");
            assert_eq!(flows.len(), paths + homes, "{name}");
        }
        pairs += paths;
    }
    assert!(pairs > 0, "the memory programs have branch pairs");
}

/// Each lemma with park flags proves; without the premise that the
/// condition register is live, each that names it is refuted (a branch
/// word on a parked register stops with `TPark`). Returns how many name it.
fn prove_parked(lemmas: &BTreeSet<Placed>) -> usize {
    let mut named = 0;
    for pl in lemmas {
        let cert = parked_flow_lemma(pl).expect("built");
        assert_eq!(outcome(&cert), Outcome::Proved, "{}", cert.name);
        println!("proved: {}", cert.name);
        if pl.inst.regs.is_empty() {
            continue;
        }
        let f = FLOWS
            .iter()
            .find(|f| f.name == pl.inst.flow)
            .expect("table");
        let near = parked_flow_lemma_with(f, pl, false).expect("built");
        refuted(&near);
        println!("refuted without a live c: {}", near.name);
        named += 1;
    }
    named
}

/// Each lemma with park flags of the memory programs proves, and needs a
/// live condition register ([`prove_parked`]).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_branch_pair_lemma_with_park_flags_proves_and_needs_a_live_condition() {
    let named = prove_parked(&memory_flow_lemmas());
    assert!(named > 0, "a pair on the condition register");
}

/// The far forms in a memory program, at the lemma level only: the
/// 34,000-statement programs of `backend_far_join`, compiled with `msize`
/// 1, have a `far-entry` and a `far-jump` (and a near `cond-entry` and
/// `cond-jump`); each pair's lemma with park flags proves and needs a live
/// condition register ([`prove_parked`]). The programs do not run through
/// the simulation forms here: that takes over 5 GB before the solver.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_far_pair_s_lemma_with_park_flags_proves_and_needs_a_live_condition() {
    let forms = ["far-entry", "far-jump", "cond-entry", "cond-jump"];
    let fill = vec!["c += 1"; 34_000].join("; ");
    let mut lemmas = BTreeSet::new();
    for src in [program("b += 1", &fill), program(&fill, "b += 1")] {
        let m = parsed(&src);
        let c = wf::check(&m).expect("checked");
        let p = compile_mem(&c, 1).expect("compiles");
        assert!(p.uses_memory());
        let r = backend_struct::check(&c, &p).unwrap_or_else(|e| panic!("{e}"));
        let branch = |pl: &Placed| forms.contains(&pl.inst.flow.as_str());
        lemmas.extend(r.flow_lemmas.into_iter().filter(branch));
    }
    let by: BTreeSet<&str> = lemmas.iter().map(|pl| pl.inst.flow.as_str()).collect();
    assert_eq!(by, BTreeSet::from(forms));
    assert_eq!(prove_parked(&lemmas), lemmas.len(), "{by:?}");
}

/// A `cond-jump` whose fall-through parks the condition register (`PARK
/// c` after its `BNZ`): every register and data word is unchanged, so the
/// lemma that takes every flag live proves it, but the lemma with park
/// flags is refuted (the flag at the landing differs).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_path_that_changes_a_flag_is_refuted_by_the_lemma_with_park_flags() {
    let pl = memory_flow_lemmas()
        .into_iter()
        .find(|pl| pl.inst.flow == "cond-jump")
        .expect("a cond-jump in a memory program");
    let f = FLOWS.iter().find(|f| f.name == "cond-jump").expect("table");
    let mut paths = f.paths.to_vec();
    paths[1].to = To::Land(0, 2);
    let wrong: &'static Flow = Box::leak(Box::new(Flow {
        pieces: &[&["{s}: BNZ {c}, {t}", "PARK {c}"], &["{t}: CBRA {s}"]],
        paths: Box::leak(paths.into_boxed_slice()),
        ..*f
    }));
    let words = flow_lemma_with(wrong, &pl).expect("built");
    assert_eq!(outcome(&words), Outcome::Proved, "{}", words.name);
    refuted(&parked_flow_lemma_with(wrong, &pl, true).expect("built"));
}
