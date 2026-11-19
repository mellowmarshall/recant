//! The rules on the rows of the certificates lock ([`crate::cert_lock`]),
//! checked with no solver and no certificate text built:
//!
//! - every query, lemma and part a certificate row names has its row, and
//!   every query row is named by a certificate row;
//! - a certificate's status follows from its rows ([`derive`]): from the
//!   outputs of the queries its own decision read, as
//!   `crate::cert::prove_first` reads them, then from its lemmas' and its
//!   parts' statuses. So a status edited alone is refused; an output
//!   edited too is caught only by the suite's own expectation in the
//!   replay, or by the verify run with Z3;
//! - one certificate (its query and lemmas) at one rlimit has one
//!   status, wherever it is a row;
//! - the audit's rule (#551): no function of one test has its
//!   `lift-struct` certificate proved and its `lift-sim` refuted, or the
//!   reverse.

use crate::cert_lock::{CertRow, Lock, Ref, Status, answers};
use std::collections::{BTreeMap, BTreeSet};

/// The status a certificate's own decision gives, from the outputs of the
/// queries it read (`crate::cert::prove_first`): vacuous when a query's
/// premises are `unsat`; proved when one query has every claim `unsat`
/// after `sat` premises and every premises-only query is `sat`; refuted
/// when one query has a claim `sat` and a counterexample was printed;
/// else undecided.
pub fn own(outputs: &[&str]) -> Option<Status> {
    let read: Vec<(Vec<String>, bool)> =
        outputs.iter().map(|o| answers(o)).collect::<Option<_>>()?;
    let is = |s: &String, w: &str| s == w;
    if read
        .iter()
        .any(|(st, _)| st.first().is_some_and(|s| is(s, "unsat")))
    {
        return Some(Status::Vacuous);
    }
    let proves = |st: &[String]| {
        st.len() >= 2 && is(&st[0], "sat") && st[1..].iter().all(|s| is(s, "unsat"))
    };
    let premises_sat = read
        .iter()
        .filter(|(st, _)| st.len() == 1)
        .all(|(st, _)| is(&st[0], "sat"));
    if premises_sat && read.iter().any(|(st, _)| proves(st)) {
        return Some(Status::Proved);
    }
    let fails =
        |st: &[String]| st.len() >= 2 && is(&st[0], "sat") && st[1..].iter().any(|s| is(s, "sat"));
    match read.iter().any(|(st, _)| fails(st)) && read.iter().any(|(_, v)| *v) {
        true => Some(Status::Refuted),
        false => Some(Status::Undecided),
    }
}

/// The status `row` must have, from the lock's rows (`statuses`: each
/// certificate row's status by its hash and rlimit); an error names a row
/// it names that is missing.
pub fn derive(
    row: &CertRow,
    lock: &Lock,
    statuses: &BTreeMap<Ref, Status>,
) -> Result<Status, String> {
    let status = |r: &Ref| {
        statuses.get(r).copied().ok_or_else(|| {
            format!(
                "names the certificate row {}@{}, which the lock does not have",
                r.0, r.1
            )
        })
    };
    let mut lemmas_ok = true;
    for l in &row.lemmas {
        if status(l)? != Status::Proved {
            lemmas_ok = false;
        }
    }
    let outs: Vec<&str> = row
        .asked
        .iter()
        .map(|q| {
            lock.queries.get(q).map(String::as_str).ok_or_else(|| {
                format!(
                    "names the query {}@{}, which the lock does not have",
                    q.0, q.1
                )
            })
        })
        .collect::<Result<_, _>>()?;
    let own_status = own(&outs).ok_or("names a query whose output is not one the solver prints")?;
    let base = if lemmas_ok {
        own_status
    } else {
        Status::Undecided
    };
    if row.parts.is_empty() {
        return Ok(base);
    }
    if let Some((k, _)) = row
        .parts
        .iter()
        .find(|(k, _)| !matches!(k, 's' | 'r' | 'c'))
    {
        return Err(format!("names a part of unknown kind '{k}'"));
    }
    if row.parts.iter().any(|(k, _)| *k == 's') {
        let [(_, fallback)] = row.parts.as_slice() else {
            return Err("names a fallback alongside other parts".into());
        };
        return match base {
            Status::Proved => Err("is proved by its own query, but names a fallback".into()),
            _ => status(fallback),
        };
    }
    if base != Status::Undecided {
        return Err("is decided by its own query, but names halves".into());
    }
    let mut out = Status::Proved;
    for (k, p) in &row.parts {
        match (status(p)?, k) {
            (Status::Proved, _) => {}
            (Status::Vacuous, 'r') if row.asked.is_empty() => out = Status::Vacuous,
            (Status::Refuted, 'r') if out != Status::Vacuous => out = Status::Refuted,
            _ if !matches!(out, Status::Vacuous | Status::Refuted) => out = Status::Undecided,
            _ => {}
        }
    }
    Ok(out)
}

/// Every rule's refusals of `lock` (module doc); none: it passes.
pub fn check(lock: &Lock) -> Vec<String> {
    let mut out = Vec::new();
    let mut statuses: BTreeMap<Ref, Status> = BTreeMap::new();
    for r in &lock.certs {
        match statuses.insert(r.key.clone(), r.status) {
            Some(s) if s != r.status => out.push(format!(
                "{}@{} has two statuses: {} and {}",
                r.key.0,
                r.key.1,
                s.word(),
                r.status.word()
            )),
            _ => {}
        }
    }
    let at = |r: &CertRow| {
        format!(
            "{} {} {} {} #{}",
            r.test, r.claim, r.target, r.name, r.ordinal
        )
    };
    let mut named: BTreeSet<&Ref> = BTreeSet::new();
    for r in &lock.certs {
        named.extend(&r.asked);
        match derive(r, lock, &statuses) {
            Ok(s) if s == r.status => {}
            Ok(s) => out.push(format!(
                "{}: its status is {}, but its rows give {}",
                at(r),
                r.status.word(),
                s.word()
            )),
            Err(e) => out.push(format!("{}: {e}", at(r))),
        }
    }
    for q in lock.queries.keys().filter(|q| !named.contains(q)) {
        out.push(format!(
            "the query row {}@{} is named by no certificate row",
            q.0, q.1
        ));
    }
    out.extend(disagreements(lock));
    out
}

/// The statuses of a function's `lift-struct` and `lift-sim` rows.
type Pair = (BTreeSet<Status>, BTreeSet<Status>);

/// The audit's rule (#551): each function of a test whose `lift-struct`
/// certificate is proved and whose `lift-sim` one is refuted, or the
/// reverse.
pub fn disagreements(lock: &Lock) -> Vec<String> {
    let mut by: BTreeMap<(&str, &str, &str), Pair> = BTreeMap::new();
    for r in &lock.certs {
        let e = by.entry((&r.test, &r.target, &r.name)).or_default();
        match r.claim.as_str() {
            "LiftStruct" => _ = e.0.insert(r.status),
            "LiftSim" => _ = e.1.insert(r.status),
            _ => {}
        }
    }
    let (p, f) = (Status::Proved, Status::Refuted);
    by.into_iter()
        .filter(|(_, (s, m))| {
            (s.contains(&p) && m.contains(&f)) || (s.contains(&f) && m.contains(&p))
        })
        .map(|((t, g, n), _)| {
            format!("{t} {g} {n}: lift-struct and lift-sim disagree (one proved, one refuted)")
        })
        .collect()
}

/// The rule of the recorded tests (#564): every certificate row's test is
/// one of [`crate::cert_lock::RECORDED`], and each of those has a row; so
/// a row of a test that no longer exists, or that no Tier 2 test
/// reproduces, is refused with no solver.
pub fn listed(lock: &Lock) -> Vec<String> {
    let names: std::collections::BTreeSet<&str> =
        crate::cert_lock::RECORDED.iter().map(|(_, t)| *t).collect();
    let tests: std::collections::BTreeSet<&str> =
        lock.certs.iter().map(|r| r.test.as_str()).collect();
    let mut out: Vec<String> = tests
        .difference(&names)
        .map(|t| format!("the rows of the test {t}: not a recorded test (cert_lock::RECORDED)"))
        .collect();
    out.extend(
        names
            .difference(&tests)
            .map(|t| format!("the recorded test {t} has no row")),
    );
    out
}
