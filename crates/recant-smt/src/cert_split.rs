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
//! an error there is the verdict's error, never a proof. The premises are
//! held once (#552): [`split`] borrows them and the claims from the
//! certificate's query, and a part's text is formed only while its check
//! runs ([`Split::part`]), byte for byte the text each part had before.
//! Of the parts' verdicts only the one the claim's verdict is read from
//! keeps its query text.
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

/// The claims of a certificate of `each_check`'s form, one check each
/// ([`split`]). The premises are held once, in the certificate's own query
/// (#552): a part's query is formed only when [`Split::part`] is asked for
/// it, so a caller holds one part's text per check it runs, not one per
/// claim (the `lift-sim` of `suite::arith::gcd`, 22 MB with 1,082 claims,
/// was about 18 GB of copies).
pub struct Split<'c> {
    cert: &'c Certificate,
    /// The premises and `(check-sat)`, `(reset)`, the script: the head of
    /// every part.
    head: &'c str,
    /// Each claim's text, in order.
    claims: Vec<&'c str>,
}

impl Split<'_> {
    /// The number of claims, one part each.
    pub fn len(&self) -> usize {
        self.claims.len()
    }

    /// Whether there is no claim.
    pub fn is_empty(&self) -> bool {
        self.claims.is_empty()
    }

    /// Claim `i`'s certificate alone: the head and that claim negated,
    /// `(check-sat)`. Named `{cert} claim {i}` so its lock row stays
    /// distinct from the parent's (`crate::cert_lock_rules::disagreements`).
    /// No lemma: those are the claim's own.
    pub fn part(&self, i: usize) -> Certificate {
        Certificate {
            claim: self.cert.claim,
            name: format!("{} claim {i}", self.cert.name),
            query: format!(
                "{}(assert (not {}))\n(check-sat)\n",
                self.head, self.claims[i]
            ),
            inputs: self.cert.inputs.clone(),
            lemmas: Vec::new(),
            refine: None,
        }
    }
}

/// The claims of `cert` one check each, in order, or `None` when its query
/// is not of `each_check`'s form (no claim after its `(reset)`) or it has
/// lemmas (those are a claim's own, decided by [`crate::cert::prove_in`]).
pub fn split(cert: &Certificate) -> Option<Split<'_>> {
    match cert.lemmas.is_empty() {
        true => each_claim(cert),
        false => None,
    }
}

/// [`split`], the lemmas not looked at: where they are decided already
/// ([`prove_in`]).
fn each_claim(cert: &Certificate) -> Option<Split<'_>> {
    let reset = cert.query.find("(reset)\n")?;
    let at = reset + cert.query[reset..].find(CHECK_OPEN)?;
    let mut claims = Vec::new();
    for part in cert.query[at..].split(CHECK_OPEN).skip(1) {
        claims.push(part.strip_suffix(CHECK_CLOSE)?);
    }
    Some(Split {
        cert,
        head: &cert.query[..at],
        claims,
    })
}

/// The order in which the parts' answers give the claim's verdict, as
/// [`prove_in`] reads them: a vacuous part first, then a refuted one, then
/// an undecided one, each the first in order; `None` for a proved part,
/// which gives no verdict.
fn rank(o: &Outcome) -> Option<u8> {
    match o {
        Outcome::Proved => None,
        Outcome::Vacuous => Some(0),
        Outcome::Refuted(_) => Some(1),
        Outcome::Unknown(_) => Some(2),
    }
}

/// The query text of the one part a verdict may be read from: the least
/// by [`rank`], then by claim order, of the parts not proved so far.
type Kept = std::sync::Mutex<Option<(u8, usize, String)>>;

/// Keep `query`, the text of part `i` whose outcome has rank `r`, when it
/// comes before the part kept so far ([`Kept`]); else drop it.
fn keep(kept: &Kept, r: u8, i: usize, query: String) {
    let mut k = kept
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if k.as_ref().is_none_or(|(kr, ki, _)| (r, i) < (*kr, *ki)) {
        *k = Some((r, i, query));
    }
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
    let parts =
        each_claim(cert).ok_or_else(|| format!("{}: not one check per claim", cert.name))?;
    // the lemmas first, all of them (`crate::cert_decide::lemmas`): one not
    // proved leaves the claim undecided; then each claim without them
    let (time, spent) = match crate::cert_decide::lemmas(z3, cache, cert, rlimit)? {
        Ok(spent) => spent,
        Err(not_proved) => {
            crate::cert_lock_record::row_parts(
                z3,
                cert,
                rlimit,
                Vec::new(),
                Vec::new(),
                &not_proved.outcome,
            );
            return Ok(not_proved);
        }
    };
    // a division chain's effect proves in the abstract form (its
    // divisions uninterpreted, `crate::rmir_div`): that form first there
    let first = match cert.query.contains(crate::rmir_div::MARK) {
        true => First::Abstract,
        false => First::Exact,
    };
    // each part's text lives while its check runs (#552); a verdict keeps
    // none, and only the part the claim's verdict may be read from keeps
    // its query text ([`keep`])
    let kept = Kept::default();
    let checks: Vec<usize> = (0..parts.len()).collect();
    let got = crate::cert_par::each(&checks, |&i| {
        prove_first(z3, cache, &parts.part(i), rlimit, first).map(|mut v| {
            let query = std::mem::take(&mut v.query);
            if let Some(r) = rank(&v.outcome) {
                keep(&kept, r, i, query);
            }
            v
        })
    });
    let mut vs = Vec::new();
    for v in got {
        vs.push(v?);
    }
    let kept = kept
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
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
    // part `j`'s verdict, with its query text: the kept one ([`keep`])
    let verdict = |j: usize, outcome: Outcome| match &kept {
        Some((_, k, query)) if *k == j => Ok(Verdict {
            outcome,
            secs,
            rlimit: spent,
            query: query.clone(),
            abstracted: vs[j].abstracted,
        }),
        _ => Err(format!("{}: claim {j}'s query is not kept", cert.name)),
    };
    let out = if let Some(j) = vs.iter().position(|v| v.outcome == Outcome::Vacuous) {
        verdict(j, Outcome::Vacuous)?
    } else if let Some(j) = vs
        .iter()
        .position(|v| matches!(v.outcome, Outcome::Refuted(_)))
    {
        verdict(j, vs[j].outcome.clone())?
    } else if let Some((j, v)) = vs
        .iter()
        .enumerate()
        .find(|(_, v)| v.outcome != Outcome::Proved)
    {
        verdict(j, Outcome::Unknown(format!("claim {j}: {:?}", v.outcome)))?
    } else {
        Verdict {
            outcome: Outcome::Proved,
            secs,
            rlimit: spent,
            query: cert.query.clone(),
            abstracted: vs.iter().any(|v| v.abstracted),
        }
    };
    let part_refs = (0..parts.len())
        .map(|i| ('r', (crate::cert_lock::cert_hash(&parts.part(i)), rlimit)))
        .collect();
    crate::cert_lock_record::row_parts(z3, cert, rlimit, Vec::new(), part_refs, &out.outcome);
    Ok(out)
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
            ["and"] => return None,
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
    prove_by_cases_first_in(z3, cache, cert, terms, rlimit, First::Exact)
}

/// [`prove_by_cases_in`], each part tried with `first` first.
pub fn prove_by_cases_first_in(
    z3: &Z3,
    cache: &Cache,
    cert: &Certificate,
    terms: &[String],
    rlimit: u64,
    first: First,
) -> Result<(Verdict, Vec<Verdict>), String> {
    let parts = Parts::by_cases(cert, terms)
        .ok_or_else(|| format!("{}: not a claim by parts", cert.name))?;
    let (time, spent) = match crate::cert_decide::lemmas(z3, cache, cert, rlimit)? {
        Ok(spent) => spent,
        Err(not_proved) => {
            crate::cert_lock_record::row_parts(
                z3,
                cert,
                rlimit,
                Vec::new(),
                Vec::new(),
                &not_proved.outcome,
            );
            return Ok((not_proved, Vec::new()));
        }
    };
    // the lemmas are decided: the premises run in the claim's frame, then
    // each part runs without lemmas
    let trim = |mut v: Verdict| {
        if v.outcome == Outcome::Proved {
            v.query = String::new();
        }
        v
    };
    let frame = crate::cert_lock_record::Frame::open(z3);
    let v0 = trim(crate::cert_decide::prove_once(
        z3,
        cache,
        &parts.premises(),
        rlimit,
        First::Exact,
    )?);
    let asked = frame.close();
    let indices: Vec<usize> = (0..parts.claims.len()).collect();
    let got = crate::cert_par::each(&indices, |&i| {
        prove_first(z3, cache, &parts.bare(i), rlimit, first).map(trim)
    });
    let mut vs = vec![v0];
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
    let part_refs = match vs[0].outcome {
        Outcome::Proved => (0..parts.claims.len())
            .map(|i| ('r', (crate::cert_lock::cert_hash(&parts.bare(i)), rlimit)))
            .collect(),
        _ => Vec::new(),
    };
    crate::cert_lock_record::row_parts(z3, cert, rlimit, asked, part_refs, &out.outcome);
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
    use super::{Kept, keep, rank, which};
    use crate::cert::Outcome;

    /// Only the part a verdict is read from keeps its query text (#552):
    /// of the parts not proved, a vacuous one first, then a refuted one,
    /// then an undecided one, each the first in claim order, whatever
    /// order the checks end in; a proved part keeps none.
    #[test]
    fn only_the_part_a_verdict_is_read_from_keeps_its_text() {
        let unknown = Outcome::Unknown("unknown".into());
        let refuted = Outcome::Refuted(crate::cert::Cex::new(Vec::new()));
        assert_eq!(rank(&Outcome::Proved), None);
        assert_eq!(rank(&Outcome::Vacuous), Some(0));
        assert_eq!((rank(&refuted), rank(&unknown)), (Some(1), Some(2)));
        let kept = Kept::default();
        let ended = [(7, &unknown), (9, &refuted), (3, &unknown), (4, &refuted)];
        let mut after = Vec::new();
        for (i, o) in ended {
            keep(&kept, rank(o).expect("not proved"), i, format!("q{i}"));
            after.push(kept.lock().expect("lock").clone().map(|(_, k, q)| (k, q)));
        }
        let want = |k: usize| Some((k, format!("q{k}")));
        assert_eq!(after, [want(7), want(9), want(9), want(4)]);
        keep(&kept, 0, 8, "q8".into());
        keep(&kept, 2, 0, "q0".into());
        assert_eq!(kept.into_inner().expect("lock"), Some((0, 8, "q8".into())));
    }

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
