//! The `rewrite` certificates of the e-graph pass (`recant_opt::updates`,
//! issue #152) on the real programs: every candidate it makes, kept or
//! not, is proved against the module it rewrites; every program optimized
//! by both passes of `--opt` (`recant_opt::pipeline`) is proved against
//! its original, and keeps its backend and inverter certificates. Needs
//! Z3 (scripts/smt/setup.sh).

use crate::proofs::prove_all;
use crate::rewrite::{certs, changed_by, keep_their_certificates};
use crate::support::opt_programs::{EGRAPH_CANDIDATES, PIPELINE_CHANGED, real_programs};
use crate::support::{prove, z3};
use recant_opt::{pipeline, updates};
use recant_smt::cert::{Certificate, Outcome};

/// Unkept e-graph candidates whose `QF_BV` rewrite certificate is undecided at
/// `ATTEMPT_RLIMIT` (and times out even at `LONG_RLIMIT` = 500M, #557): since
/// #656 folded `sext i8` into `mul`, `ops_sext` emits two unkept candidates
/// (`kept = 0`) distributing `h2 * ((h1 ^ 128) - 128)` into
/// `((h1 ^ 128) * h2) - (h2 << 7)` via `mul-comm` + `mul-sub-dist` +
/// `mul-pow2`, which bit-blasts two independent 32-bit multipliers and is not
/// closed by `mul_lemmas`. Each listed candidate must still exist, stay
/// `Unknown` (never `Refuted`), and be removed here if a future solver proves
/// it.
const UNDECIDED_CANDIDATES: &[&str] = &[
    "lifted kernels::ops_sext e1 main b0",
    "lifted kernels::ops_sext e2 main b0",
];

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_egraph_candidate_is_proved() {
    let programs = real_programs();
    let per_prog = recant_smt::cert_par::each(&programs, |p| {
        let (mut pairs, mut k) = (Vec::new(), 0usize);
        let (optimized, _) = updates::optimize_with(&p.module, &mut |before, after| {
            k += 1;
            pairs.push((before.clone(), after.clone(), format!("{} e{k}", p.name)));
        });
        if UNDECIDED_CANDIDATES
            .iter()
            .any(|name| name.starts_with(&format!("{} ", p.name)))
        {
            assert_eq!(
                optimized, p.module,
                "{}: program with UNDECIDED_CANDIDATES must keep 0 rewrites",
                p.name
            );
        }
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
    let (undecided, provable): (Vec<_>, Vec<_>) = all
        .into_iter()
        .partition(|c| UNDECIDED_CANDIDATES.contains(&c.name.as_str()));
    assert_eq!(
        undecided.len(),
        UNDECIDED_CANDIDATES.len(),
        "every listed undecided candidate exists"
    );
    prove_all("rewrite-egraph", &provable, &|_, _| String::new());
    let z3 = z3();
    for c in &undecided {
        let v = prove(&z3, c).unwrap_or_else(|e| panic!("{}: {e}", c.name));
        assert!(
            matches!(v.outcome, Outcome::Unknown(_)),
            "{}: expected Unknown (remove from UNDECIDED_CANDIDATES if proved): {:?}",
            c.name,
            v.outcome
        );
    }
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
