//! The `rewrite` certificates of the e-graph pass (`recant_opt::updates`,
//! issue #152) on the real programs: every candidate it makes, kept or
//! not, is proved against the module it rewrites; every program optimized
//! by both passes of `--opt` (`recant_opt::pipeline`) is proved against
//! its original, and keeps its backend and inverter certificates. Needs
//! Z3 (scripts/smt/setup.sh).

use crate::proof_helpers::prove_all;
use crate::rewrite::{certs, changed_by, keep_their_certificates};
use crate::support::opt_programs::{EGRAPH_CANDIDATES, PIPELINE_CHANGED, real_programs};
use recant_opt::{pipeline, updates};
use recant_smt::cert::Certificate;

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_egraph_candidate_is_proved() {
    let programs = real_programs();
    let per_prog = recant_smt::cert_par::each(&programs, |p| {
        let (mut pairs, mut k) = (Vec::new(), 0usize);
        let _ = updates::optimize_with(&p.module, &mut |before, after| {
            k += 1;
            pairs.push((before.clone(), after.clone(), format!("{} e{k}", p.name)));
        });
        (pairs, k)
    });
    let (mut pairs, mut candidates) = (Vec::new(), 0usize);
    for (ps, k) in per_prog {
        pairs.extend(ps);
        candidates += k;
    }
    let all: Vec<Certificate> =
        recant_smt::cert_par::each(&pairs, |(before, after, name)| certs(before, after, name))
            .into_iter()
            .flatten()
            .collect();
    prove_all("rewrite-egraph", &all, &|_, _| String::new());
    assert_eq!(candidates, EGRAPH_CANDIDATES);
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_program_of_both_passes_is_proved_against_its_original() {
    let ch = changed_by(&|m| pipeline::optimize(m).0);
    assert_eq!(ch.len(), PIPELINE_CHANGED);
    let all: Vec<Certificate> = ch
        .iter()
        .flat_map(|(p, o)| certs(&p.module, o, &format!("{} both passes", p.name)))
        .collect();
    prove_all("rewrite-both", &all, &|_, _| String::new());
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn programs_of_both_passes_keep_their_backend_and_inverter_certificates() {
    let ch = changed_by(&|m| pipeline::optimize(m).0);
    assert_eq!(ch.len(), PIPELINE_CHANGED);
    keep_their_certificates("both-passes", &ch);
}
