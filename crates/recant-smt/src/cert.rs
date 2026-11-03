//! Certificates. A certificate is an SMT-LIB2 query whose `unsat` answer
//! proves a claim, with the answer it got: [`prove`] runs it (its abstract
//! form first, `crate::smtlib`), [`write`] keeps the query that got
//! `unsat`, and [`recheck`] runs a kept one again and requires the same
//! `unsat`. Certificates are made at test time, from the real programs and
//! the IR rustc emits then; none is committed.
//!
//! - [`invert`]: for every start store, if the forward run ends, the run
//!   of the inverse ([`recant_mir::invert`]) from its end ends with the
//!   start.
//! - [`lift`]: the lifted program, run forward from the lifter's start
//!   store (the inputs zero-extended, every other variable 0), ends with
//!   the LLVM function's result in `out`, its inputs unchanged and every
//!   ancilla 0, on every input that meets the LLVM preconditions
//!   ([`crate::llvm_bv`]).

use crate::llvm_bv;
use crate::llvm_ir::Func;
use crate::model::{Response, Val, responses};
use crate::rmir::{self, EncodeError, Target};
use crate::smtlib::{Script, Sort, abstract_products, and, eq, lit, not, zext};
use crate::solver::{self, Z3};
use recant_mir::ir::Dir;
use recant_mir::wf::Checked;
use std::path::{Path, PathBuf};

/// What a certificate claims.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Claim {
    /// The inverse undoes the forward run.
    Invert,
    /// The lifted program equals its LLVM function.
    Lift,
}

impl Claim {
    fn name(self) -> &'static str {
        match self {
            Claim::Invert => "invert",
            Claim::Lift => "lift",
        }
    }
}

/// A certificate's query, before or after it is proved.
#[derive(Clone, Debug)]
pub struct Certificate {
    /// The claim.
    pub claim: Claim,
    /// What it is about (a procedure, a function).
    pub name: String,
    /// The SMT-LIB2 query, ending with `(check-sat)`.
    pub query: String,
    /// The query without the negated claim: it must be `sat`, or the
    /// premises contradict each other and the `unsat` proves nothing.
    pub premises: String,
    /// The inputs, shown as a counterexample when the query is `sat`.
    pub inputs: Vec<String>,
}

/// The answer to a certificate's query.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// `unsat`: the claim holds.
    Proved,
    /// `sat`: the inputs of a counterexample.
    Refuted(Vec<(String, Val)>),
    /// The premises alone are `unsat`: the claim holds vacuously.
    Vacuous,
    /// Anything else (`unknown`, `timeout`, a memory limit).
    Unknown(String),
}

/// A proved, refuted or undecided certificate, with the solver's time.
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

/// The invert certificate of `target` of `c`.
pub fn invert(c: &Checked, target: Target, name: &str) -> Result<Certificate, EncodeError> {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt invert certificate: {name}\nclaim: for every start x, if the forward run from x ends, the inverse run from its end ends with x\nunsat proves it"
    ));
    let x: Vec<String> = (0..c.module().vars.len())
        .map(|i| s.declare(&format!("x{i}"), Sort::Bv(32)))
        .collect();
    let fwd = rmir::encode(&mut s, c, target, Dir::Forward, &x)?;
    let back = rmir::encode(&mut s, c, target, Dir::Backward, &fwd.store)?;
    s.assert_named("forward_ends", &fwd.ok);
    let premises = format!("{}(check-sat)\n", s.text());
    let same: Vec<String> = back.store.iter().zip(&x).map(|(a, b)| eq(a, b)).collect();
    let mut goal = vec![back.ok];
    goal.extend(same);
    s.assert_named("inverse_fails", &not(&and(&goal)));
    s.raw("(check-sat)");
    Ok(Certificate {
        claim: Claim::Invert,
        name: name.to_string(),
        query: s.text().to_string(),
        premises,
        inputs: x,
    })
}

/// The lift certificate: lifted `main` of `c`, whose first `inputs.len()`
/// variables are the inputs (of these widths) and the next one the output,
/// against the LLVM function `f`.
pub fn lift(f: &Func, c: &Checked, inputs: &[u32], name: &str) -> Result<Certificate, String> {
    let widths: Vec<u32> = f.params.iter().map(|p| p.width).collect();
    if widths != inputs {
        return Err(format!(
            "{name}: the LLVM parameters have widths {widths:?}, the lifted inputs {inputs:?}"
        ));
    }
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift certificate: {name}\nclaim: on every input meeting the pre_ preconditions, the lifted program ends with out = the LLVM result, the inputs unchanged and every ancilla 0\nunsat proves it"
    ));
    let llvm = llvm_bv::encode(&mut s, f, "p")?;
    let vars = c.module().vars.len();
    let out = inputs.len();
    let mut start: Vec<String> = llvm
        .params
        .iter()
        .zip(inputs)
        .map(|(p, w)| zext(32 - w, p))
        .collect();
    start.resize(vars, lit(32, 0));
    let run =
        rmir::encode(&mut s, c, Target::Main, Dir::Forward, &start).map_err(|e| e.to_string())?;
    for (n, t) in &llvm.pre {
        s.assert_named(n, t);
    }
    let premises = format!("{}(check-sat)\n", s.text());
    let mut goal = vec![
        run.ok,
        eq(&run.store[out], &zext(32 - f.ret_width, &llvm.ret)),
    ];
    for (i, w) in run.store.iter().enumerate().filter(|(i, _)| *i != out) {
        goal.push(eq(w, &start[i]));
    }
    s.assert_named("lift_differs", &not(&and(&goal)));
    s.raw("(check-sat)");
    Ok(Certificate {
        claim: Claim::Lift,
        name: name.to_string(),
        query: s.text().to_string(),
        premises,
        inputs: llvm.params,
    })
}

/// The first `(check-sat)` answer to `query`, and the solver's time.
fn status(z3: &Z3, query: &str) -> Result<(String, f64), String> {
    let ans = z3.run(query)?;
    match responses(&ans.stdout)?.first() {
        Some(Response::Status(s)) => Ok((s.clone(), ans.secs)),
        other => Err(format!("no check-sat answer: {other:?}")),
    }
}

/// Decide `cert`: its premises must be satisfiable; then its abstract form when it has products (an
/// `unsat` there proves the claim), then the exact query; on `sat`, run
/// the exact query again for the counterexample.
pub fn prove(z3: &Z3, cert: &Certificate) -> Result<Verdict, String> {
    let (premises, mut secs) = status(z3, &cert.premises)?;
    match premises.as_str() {
        "sat" => {}
        "unsat" => {
            return Ok(Verdict {
                outcome: Outcome::Vacuous,
                secs,
                query: cert.premises.clone(),
                abstracted: false,
            });
        }
        _ => return Err(format!("{}: the premises are {premises}", cert.name)),
    }
    if let Some(q) = abstract_products(&cert.query) {
        let (st, t) = status(z3, &q)?;
        secs += t;
        if st == "unsat" {
            return Ok(Verdict {
                outcome: Outcome::Proved,
                secs,
                query: q,
                abstracted: true,
            });
        }
    }
    let (st, t) = status(z3, &cert.query)?;
    secs += t;
    let outcome = match st.as_str() {
        "unsat" => Outcome::Proved,
        "sat" => {
            let get = format!("{}(get-value ({}))\n", cert.query, cert.inputs.join(" "));
            let model = z3.run(&get)?;
            match responses(&model.stdout)?.get(1) {
                Some(Response::Values(v)) => Outcome::Refuted(v.clone()),
                other => return Err(format!("no counterexample: {other:?}")),
            }
        }
        _ => Outcome::Unknown(st),
    };
    Ok(Verdict {
        outcome,
        secs,
        query: cert.query.clone(),
        abstracted: false,
    })
}

/// The line a kept certificate ends with: the answer it got.
fn answer_line() -> String {
    format!("; answer of z3 {}: unsat", solver::version())
}

/// Keep a proved certificate in `dir` as `<claim>-<name>.smt2`: the query
/// that got `unsat` and that answer; gives the path.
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

/// Run a kept certificate again: it must state the answer `unsat`, and the
/// solver must give it again; gives the solver's time.
pub fn recheck(z3: &Z3, path: &Path) -> Result<f64, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if text.lines().last() != Some(answer_line().as_str()) {
        return Err(format!("{}: no recorded unsat answer", path.display()));
    }
    let ans = z3.run(&text)?;
    match responses(&ans.stdout)?.as_slice() {
        [Response::Status(s)] if s == "unsat" => Ok(ans.secs),
        other => Err(format!("{}: the solver now says {other:?}", path.display())),
    }
}
