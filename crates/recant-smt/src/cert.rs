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
//!   LLVM preconditions ([`crate::llvm_bv`]).

use crate::llvm_bv::{self, LlvmError};
use crate::llvm_ir::Func;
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
        "recant-smt lift certificate: {name}\nclaim: on every input meeting the pre_ preconditions, the lifted program ends with the inputs unchanged, every ancilla 0 and, unless the LLVM result is poison, out = that result\nthe first check-sat (the premises) must be sat, the second unsat"
    ));
    let llvm = llvm_bv::encode(&mut s, f, "p").map_err(|e| match e {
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
    let mut goal = vec![run.ok, implies(&not(&llvm.ret_poison), &result)];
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
    let ans = z3.run(query)?;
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
/// then `unsat` there proves the claim, once the exact premises alone are
/// `sat` too), then the exact query; when the claim fails, run the exact
/// query again for the counterexample. An abstract `timeout` or `unknown`
/// falls through to the exact query.
pub fn prove(z3: &Z3, cert: &Certificate) -> Result<Verdict, String> {
    let mut secs = 0.0;
    let verdict = |outcome, secs, query: &str, abstracted| Verdict {
        outcome,
        secs,
        query: query.to_string(),
        abstracted,
    };
    if let Some(q) = abstract_products(&cert.query) {
        let (got, t) = answers(z3, &q)?;
        secs += t;
        if got == ["sat", "unsat"] {
            // the abstract premises are weaker: the exact ones must be sat
            let (exact, t) = answers(z3, premises(&cert.query))?;
            secs += t;
            let outcome = match exact.as_slice() {
                [s] if s == "sat" => Outcome::Proved,
                [s] if s == "unsat" => Outcome::Vacuous,
                _ => Outcome::Unknown(format!("exact premises: {exact:?}")),
            };
            return Ok(verdict(outcome, secs, &q, true));
        }
    }
    let (got, t) = answers(z3, &cert.query)?;
    secs += t;
    let strs: Vec<&str> = got.iter().map(String::as_str).collect();
    let outcome = match strs.as_slice() {
        ["unsat", ..] => Outcome::Vacuous,
        ["sat", "unsat"] => Outcome::Proved,
        ["sat", "sat"] => {
            let get = format!("{}(get-value ({}))\n", cert.query, cert.inputs.join(" "));
            let model = z3.run(&get)?;
            match responses(&model.stdout)?.get(2) {
                Some(Response::Values(v)) => Outcome::Refuted(v.clone()),
                other => return Err(format!("no counterexample: {other:?}")),
            }
        }
        _ => Outcome::Unknown(strs.join(", ")),
    };
    Ok(verdict(outcome, secs, &cert.query, false))
}

/// The line a kept certificate ends with: the answers it got, from the
/// pinned binary ([`Z3::from_env`] checks it).
fn answer_line() -> String {
    format!("; answers of z3 {}: sat, unsat", solver::version())
}

/// Keep a proved certificate in `dir` as `<claim>-<name>.smt2`: the query
/// that got `sat` then `unsat`, and those answers; gives the path.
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
    let text = format!("{}{}\n", v.query, answer_line());
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// Run a kept certificate again: it must state the answers `sat, unsat`,
/// and the solver must give them again; gives the solver's time.
pub fn recheck(z3: &Z3, path: &Path) -> Result<f64, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if text.lines().last() != Some(answer_line().as_str()) {
        return Err(format!("{}: no recorded answers", path.display()));
    }
    match answers(z3, &text)? {
        (got, secs) if got == ["sat", "unsat"] => Ok(secs),
        (got, _) => Err(format!("{}: the solver now says {got:?}", path.display())),
    }
}
