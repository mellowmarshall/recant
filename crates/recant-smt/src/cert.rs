//! Certificates. A certificate is an SMT-LIB2 query with two
//! `(check-sat)`s: the premises alone, which must be `sat` (or the claim
//! would hold vacuously), then, after a `(reset)`, the premises with the
//! negated claim, whose `unsat` proves the claim. [`prove`] runs it (its abstract form first,
//! `crate::smtlib`), [`write`] keeps the query that got `sat` then
//! `unsat`, and [`recheck`] runs a kept one again and requires the same
//! two answers. Certificates are made at test time, from the real programs
//! and the IR rustc emits then; none is committed.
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
use std::path::{Path, PathBuf};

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
}

impl Claim {
    fn name(self) -> &'static str {
        match self {
            Claim::Invert => "invert",
            Claim::Lift => "lift",
            Claim::Backend => "backend",
            Claim::BackendBack => "backend-back",
            Claim::InvertSim => "invert-sim",
            Claim::BackendSim => "backend-sim",
            Claim::BackendBackSim => "backend-back-sim",
            Claim::LiftSim => "lift-sim",
            Claim::Lower => "lower",
            Claim::LowerSim => "lower-sim",
            Claim::Rewrite => "rewrite",
            Claim::Rule => "rule",
        }
    }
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
    /// The wall-clock time of the solver runs that decided it, in seconds.
    pub secs: f64,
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
        out += &format!("(push)\n(assert (not {c}))\n(check-sat)\n(pop)\n");
    }
    out
}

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
        claim: Claim::Invert,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs: x,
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
        "recant-smt lift certificate: {name}\nclaim: on every input meeting the pre_ preconditions, the LLVM run stays within every loop unrolling the lifter states, and the lifted program ends with the inputs unchanged, every ancilla 0 and, unless the LLVM result is poison, out = that result\nthe first check-sat (the premises) must be sat, the second unsat"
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
        implies(&not(&llvm.ret_poison), &result),
    ];
    for (i, w) in run.store.iter().enumerate().filter(|(i, _)| *i != out) {
        goal.push(eq(w, &start[i]));
    }
    s.assert_named("lift_differs", &not(&and(&goal)));
    Ok(Certificate {
        claim: Claim::Lift,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs: llvm.params,
    })
}

/// The `(check-sat)` answers to `query` (`sat`, `unsat`, `unknown`,
/// `timeout`), and the solver's time.
fn answers(z3: &Z3, query: &str) -> Result<(Vec<String>, f64), String> {
    answers_for(z3, query, solver::TIMEOUT_SECS)
}

/// [`answers`] with the time limit `secs`.
fn answers_for(z3: &Z3, query: &str, secs: u32) -> Result<(Vec<String>, f64), String> {
    let ans = z3.run_for(query, secs)?;
    let statuses = responses(&ans.stdout)?
        .into_iter()
        .map(|r| match r {
            Response::Status(s) => Ok(s),
            other => Err(format!("not a check-sat answer: {other:?}")),
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((statuses, ans.secs))
}

/// The premises part of a query: up to its `(reset)`.
fn premises(query: &str) -> &str {
    query.split("(reset)\n").next().unwrap_or(query)
}

/// Decide `cert`: its abstract form first when it has products (`sat`
/// then `unsat` for each claim there proves the claim, once the exact
/// premises alone are `sat` too), then the exact query; when a claim
/// fails, run the exact query again up to it for the counterexample. An
/// abstract `timeout` or `unknown` falls through to the exact query. The
/// abstract form runs first with the shorter time limit
/// ([`solver::ABSTRACT_TIMEOUT_SECS`]), every other query with
/// [`solver::TIMEOUT_SECS`]; when the exact form is undecided too, the
/// abstract form runs once more with [`solver::TIMEOUT_SECS`].
pub fn prove(z3: &Z3, cert: &Certificate) -> Result<Verdict, String> {
    if cert.query.len() > crate::smtlib::MAX_QUERY_BYTES {
        // never run: undecided, not proved
        return Ok(Verdict {
            outcome: Outcome::Unknown(format!(
                "the query is {} bytes, more than MAX_QUERY_BYTES",
                cert.query.len()
            )),
            secs: 0.0,
            query: String::new(),
            abstracted: false,
        });
    }
    let want = proved_answers(&cert.query);
    let mut secs = 0.0;
    if let Some(v) = abstracted(z3, cert, &want, &mut secs, solver::ABSTRACT_TIMEOUT_SECS)? {
        return Ok(v);
    }
    let (got, t) = answers(z3, &cert.query)?;
    secs += t;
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
            let model = z3.run(&get)?;
            match responses(&model.stdout)?.get(j + 2) {
                Some(Response::Values(v)) => Outcome::Refuted(v.clone()),
                other => return Err(format!("no counterexample: {other:?}")),
            }
        }
        _ => {
            // the exact form is undecided too: the abstract form once more,
            // with the exact limit
            if let Some(v) = abstracted(z3, cert, &want, &mut secs, solver::TIMEOUT_SECS)? {
                return Ok(v);
            }
            Outcome::Unknown(strs.join(", "))
        }
    };
    Ok(Verdict {
        outcome,
        secs,
        query: cert.query.clone(),
        abstracted: false,
    })
}

/// The verdict of `cert`'s abstract form ([`abstract_products`]), when it
/// has products and gets the answers `want`: proved once the exact
/// premises alone are `sat` too (the abstract ones are weaker).
fn abstracted(
    z3: &Z3,
    cert: &Certificate,
    want: &[&str],
    secs: &mut f64,
    limit: u32,
) -> Result<Option<Verdict>, String> {
    let Some(q) = abstract_products(&cert.query) else {
        return Ok(None);
    };
    let (got, t) = answers_for(z3, &q, limit)?;
    *secs += t;
    if got != want {
        return Ok(None);
    }
    let (exact, t) = answers(z3, premises(&cert.query))?;
    *secs += t;
    let outcome = match exact.as_slice() {
        [s] if s == "sat" => Outcome::Proved,
        [s] if s == "unsat" => Outcome::Vacuous,
        _ => Outcome::Unknown(format!("exact premises: {exact:?}")),
    };
    Ok(Some(Verdict {
        outcome,
        secs: *secs,
        query: q,
        abstracted: true,
    }))
}

/// The line a kept certificate of `query` ends with: the answers it got,
/// from the pinned binary ([`Z3::from_env`] checks it).
fn answer_line(query: &str) -> String {
    format!(
        "; answers of z3 {}: {}",
        solver::version(),
        proved_answers(query).join(", ")
    )
}

/// Keep a proved certificate in `dir` as `<claim>-<name>.smt2`: the query
/// that got `sat` then `unsat` (for each claim), and those answers; gives
/// the path.
pub fn write(cert: &Certificate, v: &Verdict, dir: &Path) -> Result<PathBuf, String> {
    if v.outcome != Outcome::Proved {
        return Err(format!("{}: not proved: {:?}", cert.name, v.outcome));
    }
    let file: String = cert
        .name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let path = dir.join(format!("{}-{file}.smt2", cert.claim.name()));
    let text = format!("{}{}\n", v.query, answer_line(&v.query));
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// Run a kept certificate again: it must state the answers `sat, unsat`
/// (an `unsat` for each claim), and the solver must give them again; gives
/// the solver's time.
pub fn recheck(z3: &Z3, path: &Path) -> Result<f64, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if text.lines().last() != Some(answer_line(&text).as_str()) {
        return Err(format!("{}: no recorded answers", path.display()));
    }
    match answers(z3, &text)? {
        (got, secs) if got == proved_answers(&text) => Ok(secs),
        (got, _) => Err(format!("{}: the solver now says {got:?}", path.display())),
    }
}
