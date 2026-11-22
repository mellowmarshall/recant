//! Deciding one certificate's own query, with no split: its lemmas
//! first ([`lemmas`]), then its abstract form ([`abstracted`]) and the
//! exact query ([`prove_once`]), each answer from the cache or kept there.
//! [`crate::cert::prove_first`] and [`crate::cert_split`] run it.

use crate::cert::{Certificate, Cex, First, Outcome, Verdict, prove_in};
use crate::cert_cache::Cache;
use crate::model::{Response, responses};
use crate::mul_lemmas::abstract_product_lemmas;
use crate::smtlib::{abstract_products, abstract_tables};
use crate::solver::{self, Z3};

/// The answers a proved query gets: `sat` for the premises, then `unsat`
/// for each other `(check-sat)`.
fn proved_answers(query: &str) -> Vec<&'static str> {
    let n = query.matches("(check-sat)").count();
    std::iter::once("sat")
        .chain(std::iter::repeat_n("unsat", n.saturating_sub(1)))
        .collect()
}

/// How [`prove_in`] gets a query's `(check-sat)` answers and the solver's
/// time.
type Answers<'a> = dyn Fn(&str) -> Result<(Vec<String>, f64, u64), String> + 'a;

/// The premises part of a query: up to its `(reset)`.
fn premises(query: &str) -> &str {
    query.split("(reset)\n").next().unwrap_or(query)
}

/// [`crate::cert::prove_first`] on `cert`'s own query, with no split.
pub(crate) fn prove_once(
    z3: &Z3,
    cache: &Cache,
    cert: &Certificate,
    rlimit: u64,
    first: First,
) -> Result<Verdict, String> {
    if cert.query.len() > crate::smtlib::MAX_QUERY_BYTES {
        // never run: undecided, not proved
        return Ok(Verdict {
            outcome: Outcome::Unknown(format!(
                "the query is {} bytes, more than MAX_QUERY_BYTES",
                cert.query.len()
            )),
            secs: 0.0,
            rlimit: 0,
            query: String::new(),
            abstracted: false,
        });
    }
    let (mut time, mut spent) = match lemmas(z3, cache, cert, rlimit)? {
        Ok(spent) => spent,
        Err(not_proved) => return Ok(not_proved),
    };
    let want = proved_answers(&cert.query);
    let answers = |q: &str| cache.answers(z3, q, rlimit);
    if first == First::Abstract
        && let Some(v) = abstracted(&answers, cert, (&mut time, &mut spent))?
    {
        return Ok(v);
    }
    let (got, t, r) = answers(&cert.query)?;
    time += t;
    spent = spent.max(r);
    let strs: Vec<&str> = got.iter().map(String::as_str).collect();
    // the first claim that fails, after the premises
    let failed = strs.iter().skip(1).position(|a| *a == "sat");
    let outcome = match (strs.as_slice(), failed) {
        (["unsat", ..], _) => Outcome::Vacuous,
        _ if strs == want => Outcome::Proved,
        (["sat", ..], Some(j)) => {
            // the query up to that claim's check-sat, then the model
            let end = cert
                .query
                .match_indices("(check-sat)\n")
                .nth(j + 1)
                .map_or(cert.query.len(), |(at, m)| at + m.len());
            let get = format!(
                "{}(get-value ({}))\n",
                &cert.query[..end],
                cert.inputs.join(" ")
            );
            let model = cache.output(z3, &get, solver::LONG_RLIMIT)?;
            // a cut row is a replay's only (`crate::cert_lock`): the solver's
            // own output and the cache's are read whole, as before
            let cut = z3
                .replaying()
                .and_then(|_| crate::cert_lock::cut_of(&get, &model.stdout));
            if let Some(why) = cut {
                return Ok(Verdict {
                    outcome: Outcome::Refuted(Cex::cut(why)),
                    secs: time,
                    rlimit: spent,
                    query: cert.query.clone(),
                    abstracted: false,
                });
            }
            match responses(&model.stdout)?.get(j + 2) {
                Some(Response::Values(v)) => Outcome::Refuted(Cex::new(v.clone())),
                other => return Err(format!("no counterexample: {other:?}")),
            }
        }
        // undecided: the abstract form, when it was not tried first
        _ if first == First::Exact => {
            if let Some(v) = abstracted(&answers, cert, (&mut time, &mut spent))? {
                return Ok(v);
            }
            Outcome::Unknown(strs.join(", "))
        }
        // the exact form is undecided too: no retry
        _ => Outcome::Unknown(strs.join(", ")),
    };
    Ok(Verdict {
        outcome,
        secs: time,
        rlimit: spent,
        query: cert.query.clone(),
        abstracted: false,
    })
}

/// Decide every lemma of `cert`, at once (#194), each with [`prove_in`]:
/// the time and the most rlimit they spent, or, when one is not proved,
/// the claim's verdict (undecided: it rests on that lemma). They are read
/// in order, as one by one: the first that is not proved gives the
/// verdict. An error of a lemma is the claim's error.
pub(crate) fn lemmas(
    z3: &Z3,
    cache: &Cache,
    cert: &Certificate,
    rlimit: u64,
) -> Result<Result<(f64, u64), Verdict>, String> {
    let (mut time, mut spent) = (0.0, 0);
    let got = crate::cert_par::each(&cert.lemmas, |l| prove_in(z3, cache, l, rlimit));
    for v in got.iter().flatten() {
        time += v.secs;
        spent = spent.max(v.rlimit);
    }
    for (l, v) in cert.lemmas.iter().zip(got) {
        let v = v?;
        if v.outcome != Outcome::Proved {
            // the claim rests on a lemma that is not proved: not proved
            return Ok(Err(Verdict {
                outcome: Outcome::Unknown(format!("lemma {}: {:?}", l.name, v.outcome)),
                secs: time,
                rlimit: spent,
                query: l.query.clone(),
                abstracted: false,
            }));
        }
    }
    Ok(Ok((time, spent)))
}

/// The verdict of `cert`'s abstract form ([`abstract_products`], then
/// [`crate::mul_lemmas::abstract_product_lemmas`]), when it has products and
/// gets [`proved_answers`]: proved once the exact premises alone are `sat`
/// too (the abstract ones are weaker).
fn abstracted(
    answers: &Answers,
    cert: &Certificate,
    (secs, spent): (&mut f64, &mut u64),
) -> Result<Option<Verdict>, String> {
    let mut proved_q = None;
    let candidates: [fn(&str) -> Option<String>; 3] =
        [abstract_tables, abstract_products, abstract_product_lemmas];
    for mk in candidates {
        let Some(candidate) = mk(&cert.query) else {
            continue;
        };
        let (got, t, r) = answers(&candidate)?;
        *secs += t;
        *spent = (*spent).max(r);
        if got == proved_answers(&candidate) {
            proved_q = Some(candidate);
            break;
        }
    }
    let Some(q) = proved_q else {
        return Ok(None);
    };
    let (exact, t, r) = answers(premises(&cert.query))?;
    *secs += t;
    *spent = (*spent).max(r);
    let outcome = match exact.as_slice() {
        [s] if s == "sat" => Outcome::Proved,
        [s] if s == "unsat" => Outcome::Vacuous,
        _ => Outcome::Unknown(format!("exact premises: {exact:?}")),
    };
    Ok(Some(Verdict {
        outcome,
        secs: *secs,
        rlimit: *spent,
        query: q,
        abstracted: true,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cert::{Claim, two_checks};
    use crate::smtlib::{Script, Sort, eq, not};

    #[test]
    fn abstracted_builds_lemma_candidate_lazily_after_plain_abstract_fails() {
        let mut prem = Script::new();
        let a = prem.declare("a", Sort::Bv(32));
        prem.assert_named("pre_table_0", &eq(&a, &a));
        let mut s = prem.clone();
        s.assert_named(
            "bad",
            &not(&eq(&crate::smtlib::mul(32, "(_ bv1 32)", &a), &a)),
        );
        let cert = Certificate {
            lemmas: Vec::new(),
            claim: Claim::Lift,
            name: "lazy".to_string(),
            query: two_checks(&prem, &s),
            inputs: vec![a],
            refine: None,
        };
        let tables = abstract_tables(&cert.query).expect("tables");
        let plain = abstract_products(&cert.query).expect("plain");
        let lemmas_q = abstract_product_lemmas(&cert.query).expect("lemmas");
        let prem_q = premises(&cert.query);

        crate::mul_lemmas::reset_test_calls();
        let seen = std::cell::RefCell::new(Vec::new());
        let (mut secs, mut spent) = (0.0, 0);
        let v = abstracted(
            &|q| {
                seen.borrow_mut().push(q.to_string());
                let ans = if q == plain {
                    vec!["sat".into(), "unsat".into()]
                } else if q == prem_q {
                    vec!["sat".into()]
                } else {
                    vec!["sat".into(), "unknown".into()]
                };
                Ok((ans, 0.0, 1))
            },
            &cert,
            (&mut secs, &mut spent),
        )
        .expect("ok")
        .expect("proved");
        assert_eq!(v.outcome, Outcome::Proved);
        assert_eq!(crate::mul_lemmas::test_calls(), 0);
        assert_eq!(
            seen.into_inner(),
            vec![tables.clone(), plain.clone(), prem_q.to_string()]
        );

        crate::mul_lemmas::reset_test_calls();
        let seen2 = std::cell::RefCell::new(Vec::new());
        let v2 = abstracted(
            &|q| {
                seen2.borrow_mut().push(q.to_string());
                let ans = if q == lemmas_q {
                    vec!["sat".into(), "unsat".into(), "unsat".into()]
                } else if q == prem_q {
                    vec!["sat".into()]
                } else {
                    vec!["sat".into(), "unknown".into()]
                };
                Ok((ans, 0.0, 1))
            },
            &cert,
            (&mut secs, &mut spent),
        )
        .expect("ok")
        .expect("proved by lemmas");
        assert_eq!(v2.outcome, Outcome::Proved);
        assert_eq!(crate::mul_lemmas::test_calls(), 1);
        assert_eq!(
            seen2.into_inner(),
            vec![tables, plain, lemmas_q, prem_q.to_string()]
        );
    }
}
