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
//! - [`crate::cert_lift::lift`]: the lifted program against the LLVM
//!   function, under its contract (copy or consuming).

use crate::cert_cache::Cache;
use crate::model::Val;
use crate::rmir::{self, EncodeError, Target};
use crate::smtlib::{Script, Sort, and, app, eq, not};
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
    /// A lifted function's moves between the data memory and the store
    /// are the checker's layout and reading of its arrays
    /// ([`crate::lift_mem::wrapper`]).
    LiftMem,
    /// A candidate (optimized) wrapped module of a lifted function with
    /// data memory equals its LLVM function on the wrapped layout
    /// ([`crate::lift_mem_opt::candidate`]).
    LiftMemOpt,
    /// A pebbled module's forward run of `main` equals the original module's
    /// under the entry contract ([`crate::pebble::forward_equiv`]).
    Pebble,
    /// A procedure meets its `requires`/`ensures` contract
    /// ([`crate::spec_cert::spec`]).
    Spec,
    /// Every differential characteristic of a straight-line ARX program
    /// with a nonzero input difference has at least so many active
    /// additions, or so much weight ([`crate::differential`]).
    Differential,
    #[doc = "Emitted C99 of `recant-cgen` equals its R-MIR module forward and backward ([`crate::cgen_cert`])."]
    Cgen,
    #[doc = "A `recant-netlist` reversible gate netlist equals its R-MIR module forward and backward with clean ancillas ([`crate::netlist_cert`])."]
    Netlist,
    #[doc = "A Pass 3 `--opt-sched` scheduled module equals its pre-pass R-MIR ([`crate::sched_cert`])."]
    Sched,
    #[doc = "Law L13 bounded SPSC FIFO reversibility, Kahn confluence, spatial isolation, and commit horizon non-reversibility ([`crate::spatial_l13_cert`])."]
    SpatialL13,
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
    Refuted(Cex),
    /// The premises alone are `unsat`: the claim would hold vacuously.
    Vacuous,
    /// Anything else (`unknown`, `timeout`, a memory limit).
    Unknown(String),
}

/// A counterexample: each input's value, as the solver printed it. Read
/// as a slice of `(name, value)`. A refutation replayed from a row of the
/// certificates lock whose values were cut (`crate::cert_lock::cut`)
/// has none: reading them panics, naming the row and the writer's
/// command, so no reader takes it for a counterexample with no inputs;
/// matching `Outcome::Refuted(_)` and printing it read nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct Cex {
    values: Vec<(String, Val)>,
    cut: Option<String>,
}

impl Cex {
    /// The counterexample of `values`.
    pub fn new(values: Vec<(String, Val)>) -> Cex {
        Cex { values, cut: None }
    }

    /// A counterexample whose values the lock does not keep, and why.
    pub(crate) fn cut(why: String) -> Cex {
        Cex {
            values: Vec::new(),
            cut: Some(why),
        }
    }
}

impl std::ops::Deref for Cex {
    type Target = [(String, Val)];

    fn deref(&self) -> &[(String, Val)] {
        if let Some(why) = &self.cut {
            panic!("{why}");
        }
        &self.values
    }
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

/// The invert certificate of `target` of `c`.
pub fn invert(c: &Checked, target: Target, name: &str) -> Result<Certificate, EncodeError> {
    invert_cases(c, target, name).map(|(cert, _)| cert)
}

/// [`invert`] (the same query), and the cases its claim may be split by
/// ([`crate::cert_split::Parts::by_cases`], #500): the guard of the first
/// branch of each direction's first run that the run reaches on every
/// path ([`rmir::Run::branches`]), none for a run with no such branch. A
/// run from any store takes either arm, and a claim on a whole run that
/// Z3 does not decide may decide in each case alone.
pub fn invert_cases(
    c: &Checked,
    target: Target,
    name: &str,
) -> Result<(Certificate, Vec<String>), EncodeError> {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt invert certificate: {name}\nclaim: for every store x, if the forward run from x ends, the inverse run from its end ends with x; and the same with the two directions swapped\nthe first check-sat (both runs can end) must be sat, the second unsat"
    ));
    let x: Vec<String> = (0..c.module().vars.len())
        .map(|i| s.declare(&format!("x{i}"), Sort::Bv(32)))
        .collect();
    let mut claims = Vec::new();
    let mut ends = Vec::new();
    let mut cases = Vec::new();
    for (first, then) in [(Dir::Forward, Dir::Backward), (Dir::Backward, Dir::Forward)] {
        let one = rmir::encode(&mut s, c, target, first, &x)?;
        cases.extend(one.branches.first().cloned());
        let two = rmir::encode(&mut s, c, target, then, &one.store)?;
        let mut back = vec![two.ok];
        back.extend(two.store.iter().zip(&x).map(|(a, b)| eq(a, b)));
        claims.push(implies(&one.ok, &and(&back)));
        ends.push(one.ok);
    }
    let mut premises = s.clone();
    premises.assert_named("both_runs_can_end", &and(&ends));
    s.assert_named("inverse_fails", &not(&and(&claims)));
    let cert = Certificate {
        lemmas: Vec::new(),
        claim: Claim::Invert,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs: x,
        refine: None,
    };
    Ok((cert, cases))
}

/// The certificate that `b`'s `main` inverts `a`'s, two modules on the
/// same store (an inverse written by hand, not made by
/// [`recant_mir::invert`]): for every store `x`, if `a`'s forward run from
/// `x` ends, `b`'s forward run from its end ends with `x`; and the same
/// with `a` and `b` swapped. Its claim is [`Claim::Invert`].
pub fn compose(a: &Checked, b: &Checked, name: &str) -> Result<Certificate, EncodeError> {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt inverse certificate: {name}\nclaim: for every store x, if the first module's forward run from x ends, the second's forward run from its end ends with x; and the same with the two swapped\nthe first check-sat (both runs can end) must be sat, the second unsat"
    ));
    let x: Vec<String> = (0..a.module().vars.len())
        .map(|i| s.declare(&format!("x{i}"), Sort::Bv(32)))
        .collect();
    let (mut claims, mut ends) = (Vec::new(), Vec::new());
    for (first, then) in [(a, b), (b, a)] {
        let one = rmir::encode(&mut s, first, Target::Main, Dir::Forward, &x)?;
        let two = rmir::encode(&mut s, then, Target::Main, Dir::Forward, &one.store)?;
        let mut back = vec![two.ok];
        back.extend(two.store.iter().zip(&x).map(|(p, q)| eq(p, q)));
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
    let frame = crate::cert_lock_record::Frame::open(z3);
    let v = crate::cert_decide::prove_once(z3, cache, cert, tried, first)?;
    let (asked, own) = (frame.close(), v.outcome.clone());
    let w = crate::lift_pieces::by_halves(cert, v, |p| prove_first(z3, cache, p, rlimit, first))?;
    crate::cert_lock_record::row(z3, cert, rlimit, asked, &own, &w.outcome);
    Ok(w)
}
