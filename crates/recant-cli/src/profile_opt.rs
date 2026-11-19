//! `--lift F --opt` (`profile`, `analyze`; issue #344): the lifted
//! program optimized under the lifter's entry contract, and proved equal
//! to the lifted function by the `lift` certificate. This doc is the one
//! statement of what the pair means.
//!
//! **The optimization.** `recant_opt::pipeline::optimize_under` with the
//! lifter's entry contract (`Lifted::contract`): the e-graph pass over update
//! operands, then the linear-region pass, whose rewrites are right on the
//! starts the contract allows (each input below `2^width`, every other
//! variable 0). Plain `--opt` (`crate::certify`) proves each rewrite from
//! every entry and is not used here.
//!
//! **The proof.** A contract rewrite cannot be proved from every entry,
//! so the whole optimized program is proved at once by the `lift`
//! certificate (`recant_smt::cert_lift::lift`, from the lifter's start
//! store): the forward run of the optimized program ends as the lifter
//! states for the LLVM function `F` (copy contract: the inputs unchanged,
//! every ancilla 0 and the result in its output; consuming contract: the
//! results in place and the backward run back to the start). The verdict
//! is a [`Proof`]:
//! - with the pinned Z3 (`recant_smt::solver::Z3::from_env`), a program
//!   the certificate proves is run ([`Proof::Proved`]); one it does not
//!   prove, or cannot state (a loop lifted in place has no `lift`
//!   certificate), is refused, and the lifted program runs as it is
//!   ([`Proof::Refused`], with a line on stderr);
//! - without Z3, the optimized program runs with only the passes' sampled
//!   check ([`Proof::Unproved`], with a warning on stderr);
//! - when the passes change nothing, the lifted program runs
//!   ([`Proof::Unchanged`]).
//!
//! The outputs label every figure with [`label`].
//!
//! **The measures.** An optimized program is proved equal to the lifted
//! one as a whole, and the optimizer may rewrite code on both sides of
//! the lifter's copy, so the run has no compute and uncompute halves:
//! every data operation of an optimized run is `forward`, and u is 0 at
//! both levels (`crate::profile`, Classes). Here u = 0 does not say that
//! nothing is uncomputed: it says that the run's whole data count is the
//! cost of the function, with no split. A refused or unchanged program
//! is the lifted one and keeps the lifted measures (its halves and u).
//! The burn fraction is as for any run (`burn / (forward + uncompute + burn)`). The shipped parameter sets
//! (crates/recant-energy/params) price forward and uncompute data
//! operations alike (`data rev 1`), so with them the split never changes a
//! figure; a `--params` set that prices them apart gives an optimized run
//! all its data steps at the forward price.

use recant_lift::Lifted;
use recant_mir::ir::Module;
use recant_opt::pipeline::optimize_under;
use recant_smt::cert::{self, Outcome};
use recant_smt::cert_lift::{self, Io};
use recant_smt::solver::Z3;
use recant_smt::{llvm_ir, llvm_unroll};
use recant_syntax::render::string;

/// What became of the optimized program (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Proof {
    /// The `lift` certificate proves it; the most rlimit one solver
    /// check spent (0 for an answer kept in the certificate cache).
    Proved {
        /// The most rlimit one check spent.
        rlimit: u64,
    },
    /// No Z3: it runs with the sampled check only; why there is no Z3.
    Unproved(String),
    /// The optimization or its `lift` certificate cannot be applied
    /// (for example, Z3 does not prove it, a loop has no `lift`
    /// certificate, or the lifted function uses data memory): the
    /// lifted program runs as-is; why.
    Refused(String),
    /// The passes changed nothing: the lifted program runs.
    Unchanged,
}

impl Proof {
    /// Does the optimized program run (not the lifted one)?
    pub fn optimized(&self) -> bool {
        matches!(self, Proof::Proved { .. } | Proof::Unproved(_))
    }

    /// The verdict's name in the JSON forms.
    pub fn name(&self) -> &'static str {
        match self {
            Proof::Proved { .. } => "proved",
            Proof::Unproved(_) => "unproved",
            Proof::Refused(_) => "refused",
            Proof::Unchanged => "unchanged",
        }
    }
}

/// The label of a run under `--lift --opt`: what ran and why, as the
/// text forms name it after the lifted function.
pub fn label(p: &Proof) -> String {
    let head = "--opt under the lifter's entry contract";
    match p {
        Proof::Proved { rlimit } => {
            format!("{head}: proved by the lift certificate (rlimit {rlimit}), no halves, u = 0")
        }
        Proof::Unproved(_) => {
            format!("{head}: NOT certified (no Z3), sampled check only, no halves, u = 0")
        }
        Proof::Refused(_) => format!("{head}: refused (not proved), run as lifted"),
        Proof::Unchanged => format!("{head}: no rewrite kept, run as lifted"),
    }
}

/// The JSON value of `p` (`null`: no `--opt`), as each JSON schema
/// states it: `{"proof": "proved" | "unproved" | "refused" | "unchanged",
/// "rlimit": N | null, "why": STRING | null, "label": STRING}`.
pub fn json(p: Option<&Proof>) -> String {
    let Some(p) = p else {
        return "null".to_string();
    };
    let (rlimit, why) = match p {
        Proof::Proved { rlimit } => (rlimit.to_string(), "null".to_string()),
        Proof::Unproved(w) | Proof::Refused(w) => ("null".to_string(), string(w)),
        Proof::Unchanged => ("null".to_string(), "null".to_string()),
    };
    format!(
        "{{\"proof\":{},\"rlimit\":{rlimit},\"why\":{why},\"label\":{}}}",
        string(p.name()),
        string(&label(p))
    )
}

/// Is `m` proved by the `lift` certificate for the function `func` of
/// the IR `ir`, lifted as `l` (with `m` as its module)? The most rlimit
/// spent, or why not.
pub fn proves(z3: &Z3, ir: &str, func: &str, l: &Lifted, m: &Module) -> Result<u64, String> {
    let syms: Vec<String> = llvm_ir::defines(ir)
        .into_iter()
        .filter(|s| recant_lift::parse::names(s, func))
        .collect();
    let [sym] = &syms[..] else {
        return Err(format!("{} symbols name {func}", syms.len()));
    };
    let f = llvm_ir::read(ir, sym)?;
    let f = llvm_unroll::by(&f, &l.unrolled)?;
    let c = recant_mir::wf::check(m).map_err(|e| format!("not well formed: {e:?}"))?;
    let cert = cert_lift::lift(&f, &c, &Io::of(l), func).map_err(|e| e.to_string())?;
    let v = cert::prove(z3, &cert)?;
    match v.outcome {
        Outcome::Proved => Ok(v.rlimit),
        other => Err(format!("{}: {other:?}", cert.name)),
    }
}

/// The verdict on the candidate `m` for `l` (the function `func` of
/// `ir`), as the module doc says: `z3` is the pinned solver, or why there
/// is none. A refusal and a run without Z3 say so on stderr.
pub fn verdict(z3: Result<&Z3, &str>, ir: &str, func: &str, l: &Lifted, m: &Module) -> Proof {
    if *m == l.module {
        return Proof::Unchanged;
    }
    match z3 {
        Ok(z3) => match proves(z3, ir, func, l, m) {
            Ok(rlimit) => Proof::Proved { rlimit },
            Err(why) => {
                warn!(
                    "recant: --opt: {func}: the optimized program is refused, the lift certificate does not prove it: {why}"
                );
                Proof::Refused(why)
            }
        },
        Err(why) => {
            warn!(
                "{}: {func}: the optimized program is not certified ({why}); it has the sampled check only",
                crate::certify::NO_Z3
            );
            Proof::Unproved(why.to_string())
        }
    }
}

/// The module that runs under verdict `p`: the candidate `m` when it is
/// proved or (without Z3) unproved, else `l`'s lifted module.
pub fn running(l: &Lifted, m: Module, p: &Proof) -> Module {
    match p.optimized() {
        true => m,
        false => l.module.clone(),
    }
}

/// `l` (the function `func` of `ir`) optimized under its entry contract
/// and checked as the module doc says: the module to run and the verdict.
pub fn optimized(ir: &str, func: &str, l: &Lifted) -> (Module, Proof) {
    let (m, _) = optimize_under(&l.module, &l.contract());
    let z3 = Z3::from_env();
    let p = verdict(z3.as_ref().map_err(String::as_str), ir, func, l, &m);
    (running(l, m, &p), p)
}
