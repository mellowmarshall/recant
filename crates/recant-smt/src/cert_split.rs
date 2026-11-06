//! A near miss one check each (#196): a certificate whose claims are
//! checked alone ([`crate::cert`]'s `each_check`, the `lift-sim` and
//! `lower-sim` certificates) split into one query per claim, each the
//! premises, `(check-sat)`, `(reset)`, the script and that claim negated,
//! `(check-sat)`. The queries are decided at once
//! ([`crate::cert_par::each`]), each with its exact form first
//! ([`First::Exact`]), and read in the claims' order, as the merged query's
//! answers are. Where both decide, the verdict is the merged query's; one
//! may decide a claim the other leaves undecided (a part is smaller, and
//! solved without `(push)`). Each
//! refuted part fetches its own counterexample (one more solver run each);
//! an error there is the verdict's error, never a proof.

use crate::cert::{CHECK_CLOSE, CHECK_OPEN, Certificate, First, Outcome, Verdict, prove_first};
use crate::cert_cache::Cache;
use crate::solver::{self, Z3};

/// One certificate per claim of `cert`, in order, or `None` when its query
/// is not of `each_check`'s form (no claim after its `(reset)`) or it has
/// lemmas (those are a claim's own, decided by [`crate::cert::prove_in`]).
pub fn split(cert: &Certificate) -> Option<Vec<Certificate>> {
    let reset = cert.query.find("(reset)\n")?;
    let at = reset + cert.query[reset..].find(CHECK_OPEN)?;
    if !cert.lemmas.is_empty() {
        return None;
    }
    let head = &cert.query[..at];
    let mut out = Vec::new();
    for part in cert.query[at..].split(CHECK_OPEN).skip(1) {
        let claim = part.strip_suffix(CHECK_CLOSE)?;
        out.push(Certificate {
            claim: cert.claim,
            name: cert.name.clone(),
            query: format!("{head}(assert (not {claim}))\n(check-sat)\n"),
            inputs: cert.inputs.clone(),
            lemmas: Vec::new(),
            refine: None,
        });
    }
    Some(out)
}

/// Decide `cert` one check each ([`split`]) with the standard cache and
/// the attempt's limit [`solver::ATTEMPT_RLIMIT`]: [`prove_in`].
pub fn prove(z3: &Z3, cert: &Certificate) -> Result<Verdict, String> {
    prove_in(z3, &Cache::standard(), cert, solver::ATTEMPT_RLIMIT)
}

/// Decide `cert` one check each: every claim's query at once, then read in
/// order, as [`crate::cert::prove_in`] reads the merged query's answers:
/// vacuous when the premises are `unsat`; else refuted by the first claim
/// in order that is refuted, with its counterexample; else proved when
/// every claim is; else undecided. An error when `cert` does not
/// [`split`], or when not every claim of the merged query is decided.
/// Every claim is decided, also those after the first refuted one, as in
/// the merged query.
pub fn prove_in(
    z3: &Z3,
    cache: &Cache,
    cert: &Certificate,
    rlimit: u64,
) -> Result<Verdict, String> {
    let parts = split(cert).ok_or_else(|| format!("{}: not one check per claim", cert.name))?;
    let got = crate::cert_par::each(&parts, |p| prove_first(z3, cache, p, rlimit, First::Exact));
    let mut vs = Vec::new();
    for v in got {
        vs.push(v?);
    }
    // every claim of the merged query decided, none left out
    let claims = cert.query.matches(CHECK_OPEN).count();
    if vs.len() != claims {
        return Err(format!(
            "{}: {} of {claims} claims decided",
            cert.name,
            vs.len()
        ));
    }
    let secs = vs.iter().map(|v| v.secs).sum();
    let spent = vs.iter().map(|v| v.rlimit).max().unwrap_or(0);
    let verdict = |v: &Verdict, outcome: Outcome| Verdict {
        outcome,
        secs,
        rlimit: spent,
        query: v.query.clone(),
        abstracted: v.abstracted,
    };
    if let Some(v) = vs.iter().find(|v| v.outcome == Outcome::Vacuous) {
        return Ok(verdict(v, Outcome::Vacuous));
    }
    if let Some(v) = vs.iter().find(|v| matches!(v.outcome, Outcome::Refuted(_))) {
        return Ok(verdict(v, v.outcome.clone()));
    }
    match vs
        .iter()
        .enumerate()
        .find(|(_, v)| v.outcome != Outcome::Proved)
    {
        Some((j, v)) => {
            let why = format!("claim {j}: {:?}", v.outcome);
            Ok(verdict(v, Outcome::Unknown(why)))
        }
        None => Ok(Verdict {
            outcome: Outcome::Proved,
            secs,
            rlimit: spent,
            query: cert.query.clone(),
            abstracted: vs.iter().any(|v| v.abstracted),
        }),
    }
}
