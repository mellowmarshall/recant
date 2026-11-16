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
//!
//! **A claim by its parts (#456).** A certificate of two checks
//! ([`crate::cert`]'s `two_checks`: the premises and `(check-sat)`,
//! `(reset)`, the script with the negated claim and `(check-sat)`), its
//! lemmas included, split by its claim's conjunction ([`Parts`]): the
//! premises' check alone, then one query per part, each the same script
//! with that part negated. A part is a conjunct of the claim, under the
//! antecedents of the implications it is in: the claim's text is read, and
//! `(and c1 .. cn)` gives the parts of each `ci`, `(=> a b)` the parts of
//! `b`, each as `(=> a p)`; anything else is one part. The two laws are
//! exact (`(=> a (and b c))` is `(and (=> a b) (=> a c))`), so the parts'
//! conjunction is the claim, and the claim's second check is `unsat`
//! exactly when each part's is. The lemmas are decided first, once; the
//! parts are proved only when each lemma is ([`prove_by_parts_in`]). The
//! `backend-sim backward` form of `count_lengths` is undecided as one
//! query, and every part of it proves alone.
//!
//! **A part by cases (#500).** [`Parts::by_cases`] splits each part `p`
//! again by `k` Boolean terms of the script `c1 .. ck`: one part per
//! assignment, `(=> l1 (=> l2 .. (=> lk p)))`, each `li` `ci` or
//! `(not ci)`, the `2^k` assignments in order. In every model exactly one
//! assignment holds, so the conjunction of the `2^k` parts is `p` (the
//! law of the excluded middle, whatever the terms say). Each term must be
//! one term (one atom or one balanced list, no text this reading does not
//! take), so a case cannot add text outside its implication. With no
//! terms the parts are [`Parts::of`]'s. The whole-run `invert` of the
//! two-word product is undecided as one query and by its parts; by its
//! parts in the cases of the guard of each direction's first branch
//! (`crate::cert::invert_cases`), every part proves.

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
    // the lemmas first, all of them (`crate::cert::lemmas`): one not
    // proved leaves the claim undecided; then each claim without them
    let (time, spent) = match crate::cert::lemmas(z3, cache, cert, rlimit)? {
        Ok(spent) => spent,
        Err(not_proved) => return Ok(not_proved),
    };
    let bare = Certificate {
        lemmas: Vec::new(),
        ..cert.clone()
    };
    let parts = split(&bare).ok_or_else(|| format!("{}: not one check per claim", cert.name))?;
    // a division chain's effect proves in the abstract form (its
    // divisions uninterpreted, `crate::rmir_div`): that form first there
    let first = match cert.query.contains(crate::rmir_div::MARK) {
        true => First::Abstract,
        false => First::Exact,
    };
    let got = crate::cert_par::each(&parts, |p| prove_first(z3, cache, p, rlimit, first));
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
    let secs = time + vs.iter().map(|v| v.secs).sum::<f64>();
    let spent = vs.iter().map(|v| v.rlimit).max().unwrap_or(0).max(spent);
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

/// A certificate of two checks split by its claim's conjunction (module
/// doc): the premises' check, and one check per part of its claim, each on
/// the same script. The parts are in the claim's order.
pub struct Parts<'c> {
    cert: &'c Certificate,
    /// The premises and their `(check-sat)`.
    premises: &'c str,
    /// The script of the second check, before its claim.
    head: &'c str,
    claims: Vec<String>,
}

impl<'c> Parts<'c> {
    /// The parts of `cert`, or `None` when its query is not of two checks
    /// whose second ends with the negated claim (`(assert (not c))`, or
    /// named) and `(check-sat)`, or its claim holds text this reading does
    /// not take (a quoted symbol, a string, a comment).
    pub fn of(cert: &'c Certificate) -> Option<Parts<'c>> {
        Parts::by_cases(cert, &[])
    }

    /// [`Parts::of`], each part split by the cases of `terms` (module
    /// doc, A part by cases): `None` also when a term is not one term.
    pub fn by_cases(cert: &'c Certificate, terms: &[String]) -> Option<Parts<'c>> {
        let q = &cert.query;
        let reset = q.find("(reset)\n")?;
        let (premises, second) = (&q[..reset], &q[reset + "(reset)\n".len()..]);
        let body = second.strip_suffix("(check-sat)\n")?;
        let checks = premises.matches("(check-sat)").count();
        if !premises.ends_with("(check-sat)\n") || checks != 1 || body.contains("(check-sat)") {
            return None;
        }
        let at = body.rfind("\n(assert ")? + 1;
        let (head, last) = body.split_at(at);
        let negated = match items(last.strip_suffix('\n')?)?.as_slice() {
            [assert] => match items(list(assert)?)?.as_slice() {
                ["assert", t] => match items(list(t)?)?.as_slice() {
                    ["!", n, ":named", _] => *n,
                    _ => *t,
                },
                _ => return None,
            },
            _ => return None,
        };
        let claim = match items(list(negated)?)?.as_slice() {
            ["not", c] => c.to_string(),
            _ => return None,
        };
        let mut parts = Vec::new();
        conjuncts(&claim, &mut Vec::new(), &mut parts)?;
        for t in terms {
            if items(t)?.as_slice() != [t.as_str()] {
                return None;
            }
        }
        let mut claims = Vec::new();
        for p in &parts {
            for a in 0..1usize << terms.len() {
                let mut part = p.clone();
                for (i, t) in terms.iter().enumerate().rev() {
                    let l = match a >> i & 1 {
                        1 => t.clone(),
                        _ => format!("(not {t})"),
                    };
                    part = format!("(=> {l} {part})");
                }
                claims.push(part);
            }
        }
        Some(Parts {
            cert,
            premises,
            head,
            claims,
        })
    }

    /// The parts of the claim, each under its antecedents, in order.
    pub fn claims(&self) -> &[String] {
        &self.claims
    }

    /// The premises' check alone: proved when the premises are `sat`,
    /// vacuous when they are `unsat` (one `(check-sat)`). It takes no
    /// lemma: it claims nothing.
    pub fn premises(&self) -> Certificate {
        Certificate {
            claim: self.cert.claim,
            name: format!("{} premises", self.cert.name),
            query: self.premises.to_string(),
            inputs: self.cert.inputs.clone(),
            lemmas: Vec::new(),
            refine: None,
        }
    }

    /// Part `i`'s check alone, with the certificate's lemmas: its premises
    /// are none (the first check is `sat`), then the second check's script
    /// with part `i` negated. Proved, it proves part `i` of the claim on
    /// the script, given the lemmas.
    pub fn part(&self, i: usize) -> Certificate {
        Certificate {
            lemmas: self.cert.lemmas.clone(),
            ..self.bare(i)
        }
    }

    /// [`Parts::part`] without the lemmas: only where they are decided
    /// already ([`prove_by_parts_in`]).
    fn bare(&self, i: usize) -> Certificate {
        Certificate {
            claim: self.cert.claim,
            name: format!("{} part {i}", self.cert.name),
            query: format!(
                "(check-sat)\n(reset)\n{}(assert (not {}))\n(check-sat)\n",
                self.head, self.claims[i]
            ),
            inputs: self.cert.inputs.clone(),
            lemmas: Vec::new(),
            refine: None,
        }
    }
}

/// The text inside the list `t`, or `None` when `t` is not a list.
fn list(t: &str) -> Option<&str> {
    t.strip_prefix('(')?.strip_suffix(')')
}

/// The top-level items of `s` (atoms and whole lists), or `None` when it
/// is not balanced or holds `|`, `"` or `;` (text this reading does not
/// take, so it splits nothing).
fn items(s: &str) -> Option<Vec<&str>> {
    if s.contains(['|', '"', ';']) {
        return None;
    }
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        let start = i;
        match b[i] {
            c if c.is_ascii_whitespace() => {
                i += 1;
                continue;
            }
            b')' => return None,
            b'(' => {
                let mut depth = 0usize;
                loop {
                    match b.get(i)? {
                        b'(' => depth += 1,
                        b')' => depth -= 1,
                        _ => {}
                    }
                    i += 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
            _ => {
                while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'(' | b')') {
                    i += 1;
                }
            }
        }
        out.push(&s[start..i]);
    }
    Some(out)
}

/// The parts of `f` under the antecedents `ants` (outermost first), added
/// to `out`: each conjunct of an `and`, the consequent of a two-argument
/// `=>` under one more antecedent, else `f` itself.
fn conjuncts<'a>(f: &'a str, ants: &mut Vec<&'a str>, out: &mut Vec<String>) -> Option<()> {
    if let Some(inner) = list(f) {
        match items(inner)?.as_slice() {
            ["and", cs @ ..] => {
                for c in cs {
                    conjuncts(c, ants, out)?;
                }
                return Some(());
            }
            ["=>", a, b] => {
                ants.push(a);
                conjuncts(b, ants, out)?;
                ants.pop();
                return Some(());
            }
            _ => {}
        }
    }
    let mut part = f.to_string();
    for a in ants.iter().rev() {
        part = format!("(=> {a} {part})");
    }
    out.push(part);
    Some(())
}

/// Decide `cert` by its parts ([`Parts`]) with the standard cache and the
/// attempt's limit [`solver::ATTEMPT_RLIMIT`]: [`prove_by_parts_in`].
pub fn prove_by_parts(z3: &Z3, cert: &Certificate) -> Result<(Verdict, Vec<Verdict>), String> {
    prove_by_parts_in(z3, &Cache::standard(), cert, solver::ATTEMPT_RLIMIT)
}

/// Decide `cert` by its parts: its lemmas first, all of them
/// ([`crate::cert::prove_in`]): one not proved leaves it undecided. Then
/// the premises' check and every part's, at once, each exact first, read
/// as the merged query's answers are: vacuous when the premises are
/// `unsat`; else refuted by the first part in order that is refuted, with
/// its counterexample; else proved when the premises are `sat` and every
/// part is proved; else undecided. Every part is decided, also those after
/// the first refuted one. The verdict's rlimit is the most one check
/// spent; the second value is each check's verdict, the premises' first
/// (none when a lemma is not proved), whose query text is kept only where
/// it is not proved. An error when `cert` does not split.
pub fn prove_by_parts_in(
    z3: &Z3,
    cache: &Cache,
    cert: &Certificate,
    rlimit: u64,
) -> Result<(Verdict, Vec<Verdict>), String> {
    prove_by_cases_in(z3, cache, cert, &[], rlimit)
}

/// [`prove_by_parts_in`], each part by the cases of `terms`
/// ([`Parts::by_cases`]); an error when `cert` does not split or a term is
/// not one term.
pub fn prove_by_cases_in(
    z3: &Z3,
    cache: &Cache,
    cert: &Certificate,
    terms: &[String],
    rlimit: u64,
) -> Result<(Verdict, Vec<Verdict>), String> {
    let parts = Parts::by_cases(cert, terms)
        .ok_or_else(|| format!("{}: not a claim by parts", cert.name))?;
    let (time, spent) = match crate::cert::lemmas(z3, cache, cert, rlimit)? {
        Ok(spent) => spent,
        Err(not_proved) => return Ok((not_proved, Vec::new())),
    };
    // the lemmas are decided: each part runs without them
    let checks: Vec<usize> = (0..=parts.claims.len()).collect();
    let got = crate::cert_par::each(&checks, |&i| {
        let c = match i {
            0 => parts.premises(),
            _ => parts.bare(i - 1),
        };
        // a proved check keeps no query text: the kernel's 938 would hold
        // about 437 MB (#456)
        prove_first(z3, cache, &c, rlimit, First::Exact).map(|mut v| {
            if v.outcome == Outcome::Proved {
                v.query = String::new();
            }
            v
        })
    });
    let mut vs = Vec::new();
    for v in got {
        vs.push(v?);
    }
    let secs = time + vs.iter().map(|v| v.secs).sum::<f64>();
    let most = vs.iter().map(|v| v.rlimit).fold(spent, u64::max);
    let verdict = |v: &Verdict, outcome: Outcome| Verdict {
        outcome,
        secs,
        rlimit: most,
        query: v.query.clone(),
        abstracted: v.abstracted,
    };
    let out = match vs[0].outcome {
        Outcome::Proved => {
            let claims = &vs[1..];
            if let Some(v) = claims
                .iter()
                .find(|v| matches!(v.outcome, Outcome::Refuted(_)))
            {
                verdict(v, v.outcome.clone())
            } else if let Some((j, v)) = claims
                .iter()
                .enumerate()
                .find(|(_, v)| v.outcome != Outcome::Proved)
            {
                verdict(
                    v,
                    Outcome::Unknown(format!("{}: {:?}", which(j, terms), v.outcome)),
                )
            } else {
                Verdict {
                    outcome: Outcome::Proved,
                    secs,
                    rlimit: most,
                    query: cert.query.clone(),
                    abstracted: claims.iter().any(|v| v.abstracted),
                }
            }
        }
        Outcome::Vacuous => verdict(&vs[0], Outcome::Vacuous),
        ref other => verdict(&vs[0], Outcome::Unknown(format!("premises: {other:?}"))),
    };
    Ok((out, vs))
}

/// The name of check `j` of the parts in the cases of `terms`
/// ([`Parts::by_cases`]: each part's `2^k` cases in order): `part p`, and
/// with terms `part p case a`, where term `i` holds in case `a` when bit
/// `i` of `a` is 1.
fn which(j: usize, terms: &[String]) -> String {
    match terms.len() {
        0 => format!("part {j}"),
        k => format!("part {} case {}", j >> k, j & ((1 << k) - 1)),
    }
}

#[cfg(test)]
mod tests {
    use super::which;

    /// An undecided check is named by its part and its case (#500
    /// review): check `j` of `2^k` cases per part is part `j >> k`, case
    /// `j mod 2^k`; with no terms, part `j`.
    #[test]
    fn a_check_is_named_by_its_part_and_case() {
        let two = ["g3".to_string(), "g473".to_string()];
        assert_eq!(which(5, &two), "part 1 case 1");
        assert_eq!(which(14, &two), "part 3 case 2");
        assert_eq!(which(5, &two[..1]), "part 2 case 1");
        assert_eq!(which(5, &[]), "part 5");
    }
}
