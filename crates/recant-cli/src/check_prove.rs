//! `recant check --prove` (#973, slice 2 of #34): the contract of every
//! procedure of a clean program (`recant_syntax::contracts`), proved by
//! the `spec` certificate (`recant_smt::spec_cert`) with the pinned Z3
//! (`Z3::from_env`). Answers are those of the standard certificate cache
//! (`Cache::standard`), each a live Z3 run's the first time its query was
//! asked.
//!
//! **The run of each claim.** A loop-free subject is run with the fuel it
//! needs (`fuel: None`). When the certificate is refused that way (the
//! subject has a loop or a recursive call), it is made again for the run
//! of the first run line that ends with a store (`recant check`: the
//! program's own `// run:` lines; `recant harness`: the task's vectors), fuel F and
//! budget B, and the claim is for that run: `main`'s contract with F and B;
//! another procedure's, run as `main`, with what a call from `main` gives
//! its body (core.bend: one unit of fuel less, and a budget equal to that
//! fuel), F - 1 and F - 1. A subject that uses the data memory (a
//! procedure its `main` reaches by `call` or `uncall` exchanges or XORs
//! with it in R-MIR, or one of its clauses, or a loop spec of such a
//! procedure, reads `m[e]`, `a[e]` or `old(a[e])`) has a free memory of as
//! many words as its arrays reach, or as the first run line's memory when
//! it has no array; one that does not has none, and its query is `QF_BV`
//! (#1104: a procedure of a file that also has an array, such as
//! `loop_inductive.rc`'s `div_rem`, is not given the file's memory).
//!
//! **No silent pass.** Without the pinned Z3 there is no verdict and the
//! check fails; a claim refuted, vacuous, undecided or not made fails it.
//! A program with no contract has `contract_count: 0` and no results.

use crate::check_explain::{self, Counterexample};
use recant_ast::check::MAIN;
use recant_ast::contracts::{Contracted, Subject, Term};
use recant_ast::runs::Outcome as Want;
use recant_ast::runs::Run;
use recant_ast::span::Lines;
use recant_mir::ir::{Instr, Module};
use recant_mir::lower::lower;
use recant_smt::cert::{Outcome, prove_in};
use recant_smt::cert_cache::Cache;
use recant_smt::model::Val;
use recant_smt::solver::{self, Z3};
use recant_smt::spec_cert::spec;
use recant_smt::spec_explain::witness;
use recant_syntax::contracts;
use recant_syntax::render::string;
use std::collections::HashSet;
use std::path::Path;

/// The verdict of one contract.
#[derive(Clone, Debug, PartialEq)]
pub struct Proof {
    /// The procedure.
    pub procedure: String,
    /// `proved`, `refuted`, `vacuous`, `undecided` or `error`.
    pub outcome: &'static str,
    /// Why it is not proved: the counterexample, the solver's answer or
    /// the error; `None` when proved.
    pub detail: Option<String>,
    /// The run's fuel and budget; `None`: the fuel a loop-free run needs.
    pub fuel: Option<(u32, u32)>,
    /// The data memory's words; `None`: no data memory.
    pub memory: Option<u32>,
    /// The contract's clauses.
    pub clauses: usize,
    /// The solver's wall-clock time (0 for a kept answer).
    pub secs: f64,
    pub(crate) counterexample: Option<Counterexample>,
}

/// The verdicts of a program's contracts.
#[derive(Clone, Debug, PartialEq)]
pub struct Proofs {
    /// The solver, `z3 VERSION`; `None` when it is not there.
    pub solver: Option<String>,
    /// Why there is no solver or no contract table.
    pub error: Option<String>,
    /// The program's contracts.
    pub contract_count: usize,
    /// One per contract, in procedure order.
    pub results: Vec<Proof>,
}

impl Proofs {
    /// Is every contract proved?
    pub fn ok(&self) -> bool {
        self.error.is_none() && self.results.iter().all(|p| p.outcome == "proved")
    }

    /// As one JSON object.
    pub fn json(&self) -> String {
        self.json_explained(false)
    }

    pub(crate) fn json_explained(&self, explain: bool) -> String {
        let opt = |s: &Option<String>| s.as_deref().map_or("null".to_string(), string);
        let results: Vec<String> = self.results.iter().map(|p| p.json(explain)).collect();
        format!(
            "{{\"solver\":{},\"error\":{},\"contract_count\":{},\"results\":[{}]}}",
            opt(&self.solver),
            opt(&self.error),
            self.contract_count,
            results.join(",")
        )
    }
}

impl Proof {
    fn json(&self, explain: bool) -> String {
        let fuel = self
            .fuel
            .map_or("null".to_string(), |(f, b)| format!("[{f},{b}]"));
        let memory = self.memory.map_or("null".to_string(), |n| n.to_string());
        let detail = self.detail.as_deref().map_or("null".to_string(), string);
        let explanation = if explain {
            let cex = self
                .counterexample
                .as_ref()
                .map_or_else(|| "null".into(), Counterexample::json);
            format!(",\"counterexample\":{cex}")
        } else {
            String::new()
        };
        format!(
            "{{\"procedure\":{},\"outcome\":{},\"detail\":{detail},\"fuel\":{fuel},\"memory\":{memory},\"clauses\":{}{explanation}}}",
            string(&self.procedure),
            string(self.outcome),
            self.clauses
        )
    }

    /// One line for people.
    pub fn human(&self) -> String {
        let run = match self.fuel {
            Some((f, b)) => format!("fuel {f}, budget {b}"),
            None => "the fuel it needs".to_string(),
        };
        let mem = self.memory.map_or("no data memory".to_string(), |n| {
            format!("{n} memory words")
        });
        let why = self
            .detail
            .as_deref()
            .map_or(String::new(), |d| format!(": {d}"));
        format!(
            "{}  {} ({} clauses; {run}; {mem}; {:.3} s){why}",
            self.procedure, self.outcome, self.clauses, self.secs
        )
    }
}

/// The verdicts of the contracts of the clean program `src`, each run
/// that needs one taken from the run lines `lines`.
pub fn prove(src: &str, lines: &[Run]) -> Proofs {
    prove_in_file(None, src, lines, false)
}

/// [`prove`] for source read from `file`, resolving relative `import`s.
pub fn prove_file(file: &str, src: &str, lines: &[Run]) -> Proofs {
    prove_in_file(Some(file), src, lines, false)
}

#[doc = "Prove every contract of the already-parsed `c` without re-reading or re-parsing imports."]
pub(crate) fn prove_contracted(c: &Contracted, src: &str, lines: &[Run]) -> Proofs {
    prove_parsed(c, src, lines, false)
}

pub(crate) fn prove_contracted_explained(c: &Contracted, src: &str, lines: &[Run]) -> Proofs {
    prove_parsed(c, src, lines, true)
}

fn prove_in_file(file: Option<&str>, src: &str, lines: &[Run], explain: bool) -> Proofs {
    let parsed = match file {
        Some(f) => contracts::parse_file(Path::new(f), src),
        None => contracts::parse(src),
    };
    let c = match parsed {
        Ok(c) => c,
        Err(ds) => {
            return Proofs {
                solver: None,
                error: Some(format!("the contracts do not read: {ds:?}")),
                contract_count: 0,
                results: Vec::new(),
            };
        }
    };
    prove_parsed(&c, src, lines, explain)
}

fn prove_parsed(c: &Contracted, src: &str, lines: &[Run], explain: bool) -> Proofs {
    let mut out = Proofs {
        solver: None,
        error: None,
        contract_count: c.contracts.len(),
        results: Vec::new(),
    };
    let z3 = match Z3::from_env() {
        Ok(z3) => z3,
        Err(why) => {
            out.error = Some(format!("no Z3, so no contract is proved: {why}"));
            return out;
        }
    };
    out.solver = Some(format!("z3 {}", solver::version()));
    let cache = Cache::standard();
    let source = explain.then(|| Lines::new(src));
    for k in &c.contracts {
        out.results
            .push(one(&z3, &cache, c, k, lines, source.as_ref()));
    }
    out
}

/// The fuel and budget of the procedure `proc` on the first run line that
/// ends with a store (module documentation).
fn run_fuel(lines: &[Run], proc: &str) -> Option<(u32, u32)> {
    let r = lines.iter().find(|r| matches!(r.want, Want::Ok(_)))?;
    Some(match proc == MAIN {
        true => (r.fuel, r.budget),
        false => (r.fuel.saturating_sub(1), r.fuel.saturating_sub(1)),
    })
}

/// The procedures of `m` that `main` reaches by `call` or `uncall`, `main`
/// included, by name.
fn reached(m: &Module) -> HashSet<&str> {
    let mut seen = vec![false; m.procs.len()];
    let mut stack = vec![&m.main];
    let mut out = HashSet::from([m.main.name.as_str()]);
    while let Some(p) = stack.pop() {
        for i in p.blocks.iter().flat_map(|b| &b.body) {
            if let Instr::Call { proc, .. } = i
                && !std::mem::replace(&mut seen[*proc], true)
            {
                stack.push(&m.procs[*proc]);
                out.insert(m.procs[*proc].name.as_str());
            }
        }
    }
    out
}

/// Whether the term `t` reads the data memory.
fn reads_memory(t: &Term) -> bool {
    match t {
        Term::Mem(_) | Term::Elem(..) | Term::OldElem(..) => true,
        Term::Lit(_) | Term::Var(_) | Term::Old(_) => false,
        Term::Bin(_, a, b) => reads_memory(a) || reads_memory(b),
        Term::Not(a) | Term::Shift(_, a, _) => reads_memory(a),
    }
}

/// Whether `sub` uses the data memory (module documentation).
fn uses_memory(sub: &Subject, m: &Module) -> bool {
    let live = reached(m);
    let code = (m.procs.iter().chain([&m.main]))
        .filter(|p| live.contains(p.name.as_str()))
        .flat_map(|p| p.blocks.iter().flat_map(|b| &b.body))
        .any(|i| matches!(i, Instr::Mem { .. }));
    let specs = (sub.program.procs.iter().zip(&sub.loops))
        .filter(|(p, _)| live.contains(p.name.text.as_str()))
        .flat_map(|(_, ls)| ls.iter().flatten())
        .any(|s| s.invariants.iter().chain(&s.decreases).any(reads_memory));
    code || specs || sub.clauses.iter().any(|c| reads_memory(&c.term))
}

/// The data memory of `sub` (module documentation).
fn memory(sub: &Subject, lines: &[Run], words: usize) -> Result<Option<u32>, String> {
    let m = lower(&sub.program).map_err(|d| format!("the subject does not lower: {d:?}"))?;
    if !uses_memory(sub, &m) {
        return Ok(None);
    }
    let reach = sub
        .arrays
        .iter()
        .map(|r| r.base.saturating_add(r.len))
        .max();
    let stated = (lines.first())
        .and_then(|r| r.start.len().checked_sub(words))
        .filter(|n| *n > 0)
        .and_then(|n| u32::try_from(n).ok());
    match reach.or(stated) {
        Some(n) => Ok(Some(n)),
        None => Err(
            "the procedure uses the data memory: state its size with a `// run:` line".to_string(),
        ),
    }
}

/// The verdict of the contract `k` of `c`.
fn one(
    z3: &Z3,
    cache: &Cache,
    c: &Contracted,
    k: &recant_ast::contracts::Contract,
    lines: &[Run],
    source: Option<&Lines<'_>>,
) -> Proof {
    let mut p = Proof {
        procedure: k.proc.text.clone(),
        outcome: "error",
        detail: None,
        fuel: None,
        memory: None,
        clauses: k.clauses.len(),
        secs: 0.0,
        counterexample: None,
    };
    let sub = match c.subject(k) {
        Ok(s) => s,
        Err(e) => {
            p.detail = Some(e);
            return p;
        }
    };
    p.memory = match memory(&sub, lines, c.program.vars.len()) {
        Ok(m) => m,
        Err(e) => {
            p.detail = Some(e);
            return p;
        }
    };
    let name = &k.proc.text;
    let cert = match (spec(&sub, name, None, p.memory), run_fuel(lines, name)) {
        (Ok(cert), _) => cert,
        (Err(_), Some(fb)) => {
            p.fuel = Some(fb);
            match spec(&sub, name, Some(fb), p.memory) {
                Ok(cert) => cert,
                Err(e) => {
                    p.detail = Some(e.to_string());
                    return p;
                }
            }
        }
        (Err(e), None) => {
            p.detail = Some(format!("{e} (with a `// run:` line)"));
            return p;
        }
    };
    let v = match prove_in(z3, cache, &cert, solver::LONG_RLIMIT) {
        Ok(v) => v,
        Err(e) => {
            p.detail = Some(e);
            return p;
        }
    };
    p.secs = v.secs;
    (p.outcome, p.detail) = match v.outcome {
        Outcome::Proved => ("proved", None),
        Outcome::Refuted(cex) => {
            let detail = match source {
                Some(lines) => match witness(z3, &sub, name, p.fuel, p.memory, &cex)
                    .and_then(|w| check_explain::explain(&sub, lines, k.proc.span, w))
                {
                    Ok(example) => {
                        p.counterexample = Some(example);
                        None
                    }
                    Err(e) => Some(format!("counterexample unavailable: {e}")),
                },
                None => Some(counterexample(&sub, &cex)),
            };
            ("refuted", detail)
        }
        Outcome::Vacuous => (
            "vacuous",
            Some("no entry state meets the requires clauses".to_string()),
        ),
        Outcome::Unknown(why) => ("undecided", Some(why)),
    };
    p
}

/// A counterexample's entry words, by the store's names.
fn counterexample(sub: &Subject, cex: &[(String, Val)]) -> String {
    let names = &sub.program.vars;
    let words: Vec<String> = (cex.iter())
        .map(|(id, v)| {
            let name = (id.strip_prefix('x'))
                .and_then(|i| i.parse::<usize>().ok())
                .and_then(|i| names.get(i))
                .map_or(id.as_str(), |n| n.text.as_str());
            match v {
                Val::Bv(w) => format!("{name}={w:#x}"),
                Val::Bool(b) => format!("{name}={b}"),
            }
        })
        .collect();
    format!("counterexample: {}", words.join(", "))
}
