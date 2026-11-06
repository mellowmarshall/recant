//! Certificates. A certificate is an SMT-LIB2 query with two
//! `(check-sat)`s: the premises alone, which must be `sat` (or the claim
//! would hold vacuously), then, after a `(reset)`, the premises with the
//! negated claim, whose `unsat` proves the claim. [`prove`] runs it (its
//! abstract form first, `crate::smtlib`), each query once with one short
//! limit, and keeps every answer in the cache ([`crate::cert_cache`]),
//! whose audit run checks the kept proofs again. Certificates are made at
//! test time, from the real programs and the IR rustc emits then; none is
//! committed.
//!
//! - [`invert`]: for every store `x`, if the forward run from `x` ends,
//!   the inverse run ([`recant_mir::invert`]) from its end ends with `x`;
//!   and if the inverse run from `x` ends, the forward run from its end
//!   ends with `x`.
//! - [`lift`]: the lifted program, run forward from the lifter's start
//!   store (the inputs zero-extended, every other variable 0), ends with
//!   its inputs unchanged and every ancilla 0, and, unless the LLVM result
//!   is poison, with that result in `out`; on every input that meets the
//!   LLVM preconditions ([`crate::llvm_bv`]). For a function whose loops
//!   the lifter unrolled, `f` is the checker's unrolling of it by the
//!   lifter's statement ([`crate::llvm_unroll::by`]), and the claim adds
//!   that no run goes past it.

use crate::cert_cache::Cache;
use crate::llvm_bv::LlvmError;
use crate::llvm_ir::Func;
use crate::llvm_walk;
use crate::model::{Response, Val, responses};
use crate::rmir::{self, EncodeError, Target};
use crate::smtlib::{Script, Sort, abstract_products, and, app, eq, lit, not, zext};
use crate::solver::{self, Z3};
use recant_mir::ir::Dir;
use recant_mir::wf::Checked;
use std::fmt;

/// What a certificate claims.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Claim {
    /// The inverse undoes the forward run, and the reverse.
    Invert,
    /// The lifted program equals its LLVM function.
    Lift,
    /// The compiled PISA-T program equals its R-MIR function
    /// ([`crate::backend_cert::backend`]).
    Backend,
    /// The compiled program run backward gives back its start
    /// ([`crate::backend_cert::backend_back`]).
    BackendBack,
    /// [`Claim::Invert`] by simulation, loops and recursion included
    /// ([`crate::sim_invert::invert`]).
    InvertSim,
    /// [`Claim::Backend`] by simulation, loops and recursion included
    /// ([`crate::sim_backend::backend`]).
    BackendSim,
    /// [`Claim::BackendBack`] by simulation, loops and recursion included
    /// ([`crate::sim_backend::backend_back`]).
    BackendBackSim,
    /// [`Claim::Lift`] by simulation, loops included
    /// ([`crate::sim_lift::lift`]).
    LiftSim,
    /// The R-MIR lowering of a loop-free procedure equals its core.bend
    /// terms ([`crate::lower_cert::lower`]).
    Lower,
    /// [`Claim::Lower`] by simulation, loops and recursion included
    /// ([`crate::sim_lower::lower_sim`]).
    LowerSim,
    /// A rewritten block equals the block it replaces
    /// ([`crate::rewrite_cert::rewrite`]).
    Rewrite,
    /// A rewrite rule of the e-graph is an identity under its conditions
    /// ([`crate::rule_cert::rule`]).
    Rule,
    /// A lowering rule of the backend does what its R-MIR meaning says
    /// ([`crate::backend_rules::lemma`]).
    BackendRule,
    /// A placed control-flow template of the backend takes each of its
    /// paths ([`crate::backend_rules::flow_lemma`]).
    BackendFlow,
    /// A real instance of a lifter rule gives the LLVM reading's bits
    /// ([`crate::lift_rules::lemma`], in place
    /// [`crate::lift_rules::update_lemma`]), or a control template does
    /// what it says ([`crate::lift_marks`]).
    LiftRule,
    /// [`Claim::Lift`] by the structural check
    /// ([`crate::lift_struct::certificate`]): proved when its lemmas are.
    LiftStruct,
    /// The LLVM function, unrolled as the lifter states, never goes past
    /// its last unrolled iteration ([`crate::lift_marks::bound`]).
    LiftBound,
}

/// A certificate's query, before it is proved.
#[derive(Clone, Debug)]
pub struct Certificate {
    /// The claim.
    pub claim: Claim,
    /// What it is about (a procedure, a function).
    pub name: String,
    /// The SMT-LIB2 query: the premises and `(check-sat)`, `(reset)`, the
    /// premises with the negated claim and `(check-sat)`.
    pub query: String,
    /// The inputs, shown as a counterexample when the claim fails.
    pub inputs: Vec<String>,
    /// The lemmas the query takes as given (the backend rules of the
    /// statements a structural `backend-sim` runs as their effect,
    /// [`crate::backend_rules`]): the claim is proved only when each of
    /// them is.
    pub lemmas: Vec<Certificate>,
    /// A piece of a bound lemma, split when undecided (`crate::lift_pieces`).
    pub refine: Option<Box<crate::lift_pieces::Refine>>,
}

/// The answer to a certificate's query.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// `sat`, then `unsat`: the claim holds.
    Proved,
    /// `sat` twice: the inputs of a counterexample.
    Refuted(Vec<(String, Val)>),
    /// The premises alone are `unsat`: the claim would hold vacuously.
    Vacuous,
    /// Anything else (`unknown`, `timeout`, a memory limit).
    Unknown(String),
}

/// A decided or undecided certificate, with the solver's time.
#[derive(Clone, Debug)]
pub struct Verdict {
    /// The outcome.
    pub outcome: Outcome,
    /// The wall-clock time of the solver runs that decided it, in seconds
    /// (0 for the answers kept in the cache).
    pub secs: f64,
    /// The most rlimit one solver check spent on it (0 for kept answers):
    /// what the budgets [`solver::ATTEMPT_RLIMIT`] and
    /// [`solver::LONG_RLIMIT`] are measured against.
    pub rlimit: u64,
    /// The query that got the outcome: the certificate's, or its abstract
    /// form ([`crate::smtlib::abstract_products`]).
    pub query: String,
    /// Whether that query is the abstract form.
    pub abstracted: bool,
}

/// Why a lift certificate is not made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiftError {
    /// The function, or its lifted program, holds a loop.
    Loop(String),
    /// Anything else: the IR is outside the reading, or the lifted
    /// program's signature is not the function's.
    Refused(String),
}

impl fmt::Display for LiftError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LiftError::Loop(m) | LiftError::Refused(m) => f.write_str(m),
        }
    }
}

/// `a ⇒ b`.
fn implies(a: &str, b: &str) -> String {
    app("=>", &[a, b])
}

/// The premises, `(check-sat)`, `(reset)`, then the whole query and
/// `(check-sat)`. The reset keeps each check a fresh, non-incremental
/// solve (Z3's incremental mode is several times slower on these).
pub(crate) fn two_checks(premises: &Script, query: &Script) -> String {
    format!(
        "{}(check-sat)\n(reset)\n{}(check-sat)\n",
        premises.text(),
        query.text()
    )
}

/// The premises, `(check-sat)`, `(reset)`, then the query's script and each
/// claim negated alone, in a `(push)`/`(pop)` with its own `(check-sat)`:
/// each must be `unsat`. For a claim made of many small ones whose
/// negations Z3 decides at once alone but not together (the `lift-sim`
/// segments).
pub(crate) fn each_check(premises: &Script, query: &Script, claims: &[String]) -> String {
    let mut out = format!("{}(check-sat)\n(reset)\n{}", premises.text(), query.text());
    for c in claims {
        out += &format!("{CHECK_OPEN}{c}{CHECK_CLOSE}");
    }
    out
}

/// The text of [`each_check`] before a claim: what
/// [`crate::cert_split::split`] reads the claims by.
pub(crate) const CHECK_OPEN: &str = "(push)\n(assert (not ";

/// The text of [`each_check`] after a claim.
pub(crate) const CHECK_CLOSE: &str = "))\n(check-sat)\n(pop)\n";

/// The answers a proved query gets: `sat` for the premises, then `unsat`
/// for each other `(check-sat)`.
fn proved_answers(query: &str) -> Vec<&'static str> {
    let n = query.matches("(check-sat)").count();
    std::iter::once("sat")
        .chain(std::iter::repeat_n("unsat", n.saturating_sub(1)))
        .collect()
}

/// The invert certificate of `target` of `c`.
pub fn invert(c: &Checked, target: Target, name: &str) -> Result<Certificate, EncodeError> {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt invert certificate: {name}\nclaim: for every store x, if the forward run from x ends, the inverse run from its end ends with x; and the same with the two directions swapped\nthe first check-sat (both runs can end) must be sat, the second unsat"
    ));
    let x: Vec<String> = (0..c.module().vars.len())
        .map(|i| s.declare(&format!("x{i}"), Sort::Bv(32)))
        .collect();
    let mut claims = Vec::new();
    let mut ends = Vec::new();
    for (first, then) in [(Dir::Forward, Dir::Backward), (Dir::Backward, Dir::Forward)] {
        let one = rmir::encode(&mut s, c, target, first, &x)?;
        let two = rmir::encode(&mut s, c, target, then, &one.store)?;
        let mut back = vec![two.ok];
        back.extend(two.store.iter().zip(&x).map(|(a, b)| eq(a, b)));
        claims.push(implies(&one.ok, &and(&back)));
        ends.push(one.ok);
    }
    let mut premises = s.clone();
    premises.assert_named("both_runs_can_end", &and(&ends));
    s.assert_named("inverse_fails", &not(&and(&claims)));
    Ok(Certificate {
        lemmas: Vec::new(),
        claim: Claim::Invert,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs: x,
        refine: None,
    })
}

/// The lift certificate: lifted `main` of `c`, whose first `inputs.len()`
/// variables are the inputs (of these widths) and whose variable `out` is
/// the output (of width `out_width`), against the LLVM function `f`.
pub fn lift(
    f: &Func,
    c: &Checked,
    inputs: &[u32],
    (out, out_width): (usize, u32),
    name: &str,
) -> Result<Certificate, LiftError> {
    let widths: Vec<u32> = f.params.iter().map(|p| p.width).collect();
    if widths != inputs || f.ret_width != out_width {
        return Err(LiftError::Refused(format!(
            "{name}: the LLVM signature has widths {widths:?} -> {}, the lifted program {inputs:?} -> {out_width}",
            f.ret_width
        )));
    }
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift certificate: {name}\nclaim: on every input meeting the pre_ preconditions, the LLVM run stays within every loop unrolling the lifter states and takes no guarded panic, and the lifted program ends with the inputs unchanged, every ancilla 0 and, unless the LLVM result is poison, out = that result\nthe first check-sat (the premises) must be sat, the second unsat"
    ));
    let llvm = llvm_walk::encode(&mut s, f, "p").map_err(|e| match e {
        LlvmError::Loop(m) => LiftError::Loop(m),
        LlvmError::Unreachable(m) | LlvmError::Refused(m) => LiftError::Refused(m),
    })?;
    let vars = c.module().vars.len();
    if out < inputs.len() || out >= vars {
        return Err(LiftError::Refused(format!(
            "{name}: output variable {out} is not after the {} inputs among {vars} variables",
            inputs.len()
        )));
    }
    let mut start: Vec<String> = llvm
        .params
        .iter()
        .zip(inputs)
        .map(|(p, w)| zext(32 - w, p))
        .collect();
    start.resize(vars, lit(32, 0));
    let run = rmir::encode(&mut s, c, Target::Main, Dir::Forward, &start).map_err(|e| match e {
        EncodeError::Loop { .. } => LiftError::Loop(e.to_string()),
        _ => LiftError::Refused(e.to_string()),
    })?;
    for (n, t) in &llvm.pre {
        s.assert_named(n, t);
    }
    let premises = s.clone();
    let result = eq(&run.store[out], &zext(32 - f.ret_width, &llvm.ret));
    // a run past a stated unrolling has no LLVM result here: it fails
    let mut goal = vec![
        run.ok,
        not(&llvm.beyond),
        not(&llvm.panic),
        implies(&not(&llvm.ret_poison), &result),
    ];
    for (i, w) in run.store.iter().enumerate().filter(|(i, _)| *i != out) {
        goal.push(eq(w, &start[i]));
    }
    s.assert_named("lift_differs", &not(&and(&goal)));
    Ok(Certificate {
        lemmas: Vec::new(),
        claim: Claim::Lift,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs: llvm.params,
        refine: None,
    })
}

/// How [`prove_in`] gets a query's `(check-sat)` answers and the solver's
/// time.
type Answers<'a> = dyn Fn(&str) -> Result<(Vec<String>, f64, u64), String> + 'a;

/// The premises part of a query: up to its `(reset)`.
fn premises(query: &str) -> &str {
    query.split("(reset)\n").next().unwrap_or(query)
}

/// Decide `cert` with the standard cache ([`Cache::standard`]) and the
/// attempt's resource limit [`solver::ATTEMPT_RLIMIT`]: [`prove_in`].
pub fn prove(z3: &Z3, cert: &Certificate) -> Result<Verdict, String> {
    prove_in(z3, &Cache::standard(), cert, solver::ATTEMPT_RLIMIT)
}

/// Decide `cert`: its abstract form first when it has products (`sat`
/// then `unsat` for each claim there proves the claim, once the exact
/// premises alone are `sat` too), then the exact query; when a claim
/// fails, run the exact query again up to it for the counterexample. An
/// abstract `timeout` or `unknown` falls through to the exact query. Each
/// query runs once, with the resource limit `rlimit`, its answers from `cache` or
/// kept there: when the exact form is undecided too, the claim is
/// undecided at once (fail-fast, #160). Its lemmas are decided first, all
/// of them, at once ([`crate::cert_par::each`]): the first in order that
/// is not proved leaves the claim undecided. The lemmas after it are
/// decided too (no lemma stops the others), so a claim with a lemma
/// that is not proved costs every lemma's run, not only those up to it.
pub fn prove_in(
    z3: &Z3,
    cache: &Cache,
    cert: &Certificate,
    rlimit: u64,
) -> Result<Verdict, String> {
    prove_first(z3, cache, cert, rlimit, First::Abstract)
}

/// Which form of a query [`prove_first`] tries first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum First {
    /// The abstract form, then the exact query when it does not prove
    /// ([`prove_in`]).
    Abstract,
    /// The exact query, then the abstract form only when the exact one is
    /// undecided (#196): an exact `sat` is a refutation the abstract form
    /// cannot change (every exact model is an abstract one), and an exact
    /// `unsat` proves, so the abstract try can help only there. The
    /// verdicts are [`First::Abstract`]'s; only the cost differs.
    Exact,
}

/// [`prove_in`], with the form tried first given by `first`; an undecided
/// piece of a bound lemma by its halves (`crate::lift_pieces::by_halves`).
pub fn prove_first(
    z3: &Z3,
    cache: &Cache,
    cert: &Certificate,
    rlimit: u64,
    first: First,
) -> Result<Verdict, String> {
    let tried = crate::lift_pieces::limit(cert, rlimit);
    let v = prove_once(z3, cache, cert, tried, first)?;
    crate::lift_pieces::by_halves(cert, v, |p| prove_first(z3, cache, p, rlimit, first))
}

/// [`prove_first`] on `cert`'s own query, with no split.
fn prove_once(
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
    let (mut time, mut spent) = (0.0, 0);
    // every lemma is decided, at once (#194), and its time and rlimit
    // counted; then read in order, as one by one
    let lemmas = crate::cert_par::each(&cert.lemmas, |l| prove_in(z3, cache, l, rlimit));
    for v in lemmas.iter().flatten() {
        time += v.secs;
        spent = spent.max(v.rlimit);
    }
    for (l, v) in cert.lemmas.iter().zip(lemmas) {
        let v = v?;
        if v.outcome != Outcome::Proved {
            // the claim rests on a lemma that is not proved: not proved
            return Ok(Verdict {
                outcome: Outcome::Unknown(format!("lemma {}: {:?}", l.name, v.outcome)),
                secs: time,
                rlimit: spent,
                query: l.query.clone(),
                abstracted: false,
            });
        }
    }
    let want = proved_answers(&cert.query);
    let answers = |q: &str| cache.answers(z3, q, rlimit);
    if first == First::Abstract
        && let Some(v) = abstracted(&answers, cert, &want, (&mut time, &mut spent))?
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
            match responses(&model.stdout)?.get(j + 2) {
                Some(Response::Values(v)) => Outcome::Refuted(v.clone()),
                other => return Err(format!("no counterexample: {other:?}")),
            }
        }
        // undecided: the abstract form, when it was not tried first
        _ if first == First::Exact => {
            if let Some(v) = abstracted(&answers, cert, &want, (&mut time, &mut spent))? {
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

/// The verdict of `cert`'s abstract form ([`abstract_products`]), when it
/// has products and gets the answers `want`: proved once the exact
/// premises alone are `sat` too (the abstract ones are weaker).
fn abstracted(
    answers: &Answers,
    cert: &Certificate,
    want: &[&str],
    (secs, spent): (&mut f64, &mut u64),
) -> Result<Option<Verdict>, String> {
    let Some(q) = abstract_products(&cert.query) else {
        return Ok(None);
    };
    let (got, t, r) = answers(&q)?;
    *secs += t;
    *spent = (*spent).max(r);
    if got != want {
        return Ok(None);
    }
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
