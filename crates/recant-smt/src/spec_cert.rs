//! The `spec` certificate (#33 slices 1 to 3, issues #916, #946 and #957): a
//! procedure meets its `requires`/`ensures` contract (spec/lang/README.md,
//! Contracts), on core.bend's `exec` ([`crate::core_exec`]) of the core
//! terms of its subject ([`recant_ast::contracts::Contracted::subject`]:
//! the procedure as `main`, a parameterized one on its template, whose
//! specialized callees are run like any procedure: no callee contract is
//! assumed).
//!
//! **Claim.** For every entry state whose slots are zero, whose words
//! satisfy every `requires` clause, and whose data memory has every word a
//! `requires` clause reads, the run ends (it stops for no reason: no
//! failed assertion, no `SFuel`, no park or memory stop) and its exit
//! state has every word an `ensures` clause reads and satisfies every
//! `ensures` clause. The premises alone must be `sat`, or
//! the claim would hold vacuously; the premises with the claim negated
//! must be `unsat` ([`crate::cert::two_checks`]).
//!
//! - **Run.** With `fuel: None` the fuel a loop-free subject needs
//!   ([`Exec::need`]: one, plus one per level of calls) and no iteration
//!   budget. A subject with a loop is given its fuel and budget (the run
//!   lines' are the natural choice), and the claim is for those; or, with
//!   `fuel: None`, when each loop it reaches has an `invariant` and a
//!   `decreases` clause and it has no recursive call, it is run unbounded
//!   ([`crate::spec_induct`]): the claim is then for every fuel and budget
//!   large enough, and with it each loop's obligations (its clauses hold at
//!   entry and on every return to its head, its measure falls, its body
//!   and exit condition do not stop), each on the paths the run takes.
//! - **State.** The entry words are free (`x0`, `x1`, ..., in store
//!   order), every park flag live. With `memory: Some(n)` the data memory
//!   has exactly `n` words, each free (`mw0`, ...), and the query is
//!   `QF_ABV`, and every array of the subject (declared, or a template's
//!   array parameter) must lie in it; with `None` the store has no data
//!   memory and the query is `QF_BV`.
//! - **Clauses.** A clause's word is core.bend's `eval`
//!   ([`crate::core_word::eval`]) on its atoms: a store word of the
//!   clause's state, an entry word (`old`), or a memory word of the
//!   clause's state, whose address is in range, or an element `a[e]`,
//!   the memory word `base + e` of `a`'s region, whose index `e` is below
//!   its length (`old(a[e])`: the index and the element on the entry
//!   state). Each range is a premise for a `requires` clause and part of
//!   the claim for an `ensures` clause (so a postcondition cannot leave out
//!   a run that fails, nor read past its array into the next). A clause
//!   holds when its word is not zero (`truth`).

use crate::cert::{Certificate, Claim, two_checks};
use crate::core_exec::{self, Exec, ExecError, Out};
use crate::core_terms::{Bin, Exp, read};
use crate::core_word::{eval, truth};
use crate::machine::{self, Mem};
use crate::smtlib::{Script, Sort, and, app, eq, lit, not};
use crate::spec_explain::{Evidence, Obligation, Phase};
use crate::spec_induct;
use recant_ast::ast::{BinOp, Name, ShiftOp};
use recant_ast::contracts::{Region, Side, Subject, Term};
use std::fmt;

/// Why a `spec` certificate is not made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpecError {
    /// The subject does not lower or read, or a clause names a word or
    /// memory the subject has not.
    Shape(String),
    /// The run is not encoded.
    Exec(ExecError),
}

impl fmt::Display for SpecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SpecError::Shape(m) => f.write_str(m),
            SpecError::Exec(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for SpecError {}

impl From<ExecError> for SpecError {
    fn from(e: ExecError) -> Self {
        SpecError::Exec(e)
    }
}

/// A state a clause is read on: the store's names, its word terms and its
/// data memory.
pub(crate) struct State<'a> {
    pub(crate) names: &'a [Name],
    pub(crate) words: &'a [String],
    pub(crate) mem: Option<&'a Mem>,
    pub(crate) arrays: &'a [Region],
}

impl State<'_> {
    fn word(&self, x: &str) -> Result<String, SpecError> {
        let i = self.names.iter().position(|n| n.text == x);
        let w = i.and_then(|i| self.words.get(i));
        w.cloned().ok_or_else(|| {
            SpecError::Shape(format!("a clause reads `{x}`, which the store has not"))
        })
    }

    /// The memory word of element `i` of the array `a`, and its index in
    /// range.
    fn elem(&self, a: &str, i: &str) -> Result<(String, String), SpecError> {
        let shape = |m: String| SpecError::Shape(m);
        let r = (self.arrays.iter().find(|r| r.name == a))
            .ok_or_else(|| shape(format!("a clause reads `{a}[e]`, which is no array")))?;
        let m = (self.mem).ok_or_else(|| {
            shape(format!(
                "a clause reads `{a}[e]` in a store with no data memory"
            ))
        })?;
        let addr = app("bvadd", &[&lit(32, u64::from(r.base)), i]);
        let in_range = app("bvult", &[i, &lit(32, u64::from(r.len))]);
        Ok((app("select", &[&m.array, &addr]), in_range))
    }
}

/// The `spec` certificate of `sub`, named `name`, run with `fuel` (fuel
/// and iteration budget; `None` for a loop-free subject's need) on a data
/// memory of `memory` words (`None`: no data memory).
pub fn spec(
    sub: &Subject,
    name: &str,
    fuel: Option<(u32, u32)>,
    memory: Option<u32>,
) -> Result<Certificate, SpecError> {
    build(sub, name, fuel, memory, false).map(|(cert, _)| cert)
}

pub(crate) fn build<'a>(
    sub: &'a Subject,
    name: &str,
    fuel: Option<(u32, u32)>,
    memory: Option<u32>,
    explain: bool,
) -> Result<(Certificate, Evidence<'a>), SpecError> {
    let shape = |m: String| SpecError::Shape(format!("{name}: {m}"));
    let terms = recant_ast::lower::lower(&sub.program).map_err(|d| shape(format!("{d:?}")))?;
    let core = read(&terms).map_err(|e| shape(e.to_string()))?;
    let names = &sub.program.vars;
    if let Some(n) = memory
        && let Some(r) =
            (sub.arrays.iter()).find(|r| r.base.checked_add(r.len).is_none_or(|e| e > n))
    {
        return Err(shape(format!(
            "the array `{}` (m[{} .. {} + {}]) is not in a data memory of {n} words",
            r.name, r.base, r.base, r.len
        )));
    }
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt spec certificate: {name}\nclaim: for every entry state whose slots are zero, whose words satisfy every requires clause and whose memory has every word a requires clause reads, core.bend's exec of the procedure ends and its exit state has every word an ensures clause reads and satisfies every ensures clause\nthe first check-sat (the premises) must be sat, the second unsat"
    ));
    let x: Vec<String> = (0..core.vars)
        .map(|i| s.declare(&format!("x{i}"), Sort::Bv(32)))
        .collect();
    let store: Vec<String> = (names.iter().zip(&x))
        .map(|(n, w)| format!("{w} {}", n.text))
        .collect();
    s.comment(&format!("store: {}", store.join(", ")));
    let mut inputs = x.clone();
    let mem = memory.map(|n| {
        let mut array = format!(
            "((as const {}) {})",
            "(Array (_ BitVec 32) (_ BitVec 32))",
            lit(32, 0)
        );
        for k in 0..n {
            let w = s.declare(&format!("mw{k}"), Sort::Bv(32));
            array = app("store", &[&array, &lit(32, u64::from(k)), &w]);
            inputs.push(w);
        }
        Mem {
            array: s.define("m", Sort::Mem, &array),
            size: lit(32, u64::from(n)),
        }
    });
    let need = match fuel {
        Some(fb) => Some(fb),
        None => Exec::new(&core, &mut s).need(&core.main).map(|k| (k, 0)),
    };
    let mut start_words = x.clone();
    for &i in &sub.zero {
        if let Some(slot) = start_words.get_mut(i) {
            *slot = lit(32, 0);
        }
    }
    let start = Out::with(start_words, vec![machine::live(); x.len()], mem.clone());
    let entry = State {
        names,
        words: &x,
        mem: mem.as_ref(),
        arrays: &sub.arrays,
    };
    let (o, valid, obligations, mut witnesses) = match need {
        Some(fb) => (
            core_exec::run(&mut s, &core, fb, &core.main, start)?,
            None,
            Vec::new(),
            Vec::new(),
        ),
        None => {
            s.comment("unbounded: each loop by its invariant and decreases clauses (spec_induct); the claim is for every fuel and budget large enough, with each loop's obligations");
            let r = spec_induct::run(&mut s, &core, sub, &entry, start, explain)
                .map_err(|e| shape(e.to_string()))?;
            (r.out, Some(r.valid), r.obligations, r.witnesses)
        }
    };
    let exit = State {
        names,
        words: &o.store,
        mem: o.mem.as_ref(),
        arrays: &sub.arrays,
    };
    let mut pre: Vec<String> = sub.zero.iter().map(|&i| eq(&x[i], &lit(32, 0))).collect();
    let mut post = vec![o.ok.clone()];
    for c in &sub.clauses {
        // a requires clause's memory reads are premises; an ensures
        // clause's are part of what the run must establish
        let (at, out) = match c.side {
            Side::Requires => (&entry, &mut pre),
            Side::Ensures => (&exit, &mut post),
        };
        let (mut atoms, mut reads) = (Vec::new(), Vec::new());
        let e = exp(&c.term, at, &entry, &mut reads, &mut atoms)?;
        out.extend(reads);
        out.push(truth(&value(&e, &atoms)?));
    }
    let mut premises = s.clone();
    premises.assert_named("requires", &and(&pre));
    s.assert_named("requires", &and(&pre));
    let claim = match valid {
        None => and(&post),
        Some(v) => {
            let mut all = obligations;
            let holds = app("=>", &[&v, &and(&post)]);
            if explain {
                witnesses.push(Obligation {
                    holds: holds.clone(),
                    phase: Phase::Exit,
                    start: None,
                    end: o,
                    guard: None,
                    stability: None,
                });
            }
            all.push(holds);
            and(&all)
        }
    };
    s.assert_named("contract_fails", &not(&claim));
    let cert = Certificate {
        claim: Claim::Spec,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs,
        lemmas: Vec::new(),
        refine: None,
    };
    Ok((
        cert,
        need.map_or(Evidence::Induction(witnesses), Evidence::Replay),
    ))
}

/// The word of `e` on `atoms` (core.bend `eval`).
pub(crate) fn value(e: &Exp, atoms: &[String]) -> Result<String, SpecError> {
    eval(e, atoms).ok_or_else(|| SpecError::Shape(format!("{e:?} reads past its atoms")))
}

/// `t` as a core expression whose variables are `atoms`: each store,
/// entry or memory word it reads, read on `at` (`old` on `entry`); each
/// memory read's address in range into `reads`.
pub(crate) fn exp(
    t: &Term,
    at: &State,
    entry: &State,
    reads: &mut Vec<String>,
    atoms: &mut Vec<String>,
) -> Result<Exp, SpecError> {
    let mut sub = |t: &Term, atoms: &mut Vec<String>| exp(t, at, entry, reads, atoms).map(Box::new);
    let atom = |w: String, atoms: &mut Vec<String>| {
        atoms.push(w);
        Exp::Var(atoms.len() - 1)
    };
    Ok(match t {
        Term::Lit(v) => Exp::Lit(*v),
        Term::Var(x) => atom(at.word(x)?, atoms),
        Term::Old(x) => atom(entry.word(x)?, atoms),
        Term::Mem(a) => {
            let addr = value(&*sub(a, atoms)?, atoms)?;
            let m = at.mem.ok_or_else(|| {
                SpecError::Shape("a clause reads `m[e]` in a store with no data memory".to_string())
            })?;
            reads.push(app("bvult", &[&addr, &m.size]));
            atom(app("select", &[&m.array, &addr]), atoms)
        }
        Term::Elem(a, i) => {
            let i = value(&*sub(i, atoms)?, atoms)?;
            let (w, in_range) = at.elem(a, &i)?;
            reads.push(in_range);
            atom(w, atoms)
        }
        Term::OldElem(a, i) => {
            let i = value(&exp(i, entry, entry, reads, atoms)?, atoms)?;
            let (w, in_range) = entry.elem(a, &i)?;
            reads.push(in_range);
            atom(w, atoms)
        }
        Term::Bin(op, a, b) if op.is_shift() => {
            let a = value(&*sub(a, atoms)?, atoms)?;
            let b = value(&*sub(b, atoms)?, atoms)?;
            let instr = match op {
                BinOp::Shl => "bvshl",
                BinOp::Shr => "bvlshr",
                _ => "bvashr",
            };
            atom(app(instr, &[&a, &b]), atoms)
        }
        Term::Bin(op, a, b) => {
            let a = sub(a, atoms)?;
            Exp::Bin(bin(*op)?, a, sub(b, atoms)?)
        }
        Term::Not(a) => Exp::Not(sub(a, atoms)?),
        Term::Shift(ShiftOp::Left, a, k) => Exp::Shl(sub(a, atoms)?, *k),
        Term::Shift(ShiftOp::Right, a, k) => Exp::Shr(sub(a, atoms)?, *k),
    })
}

/// The core.bend constructor of a binary operator.
fn bin(op: BinOp) -> Result<Bin, SpecError> {
    Ok(match op {
        BinOp::Add => Bin::Add,
        BinOp::Sub => Bin::Sub,
        BinOp::Xor => Bin::Xor,
        BinOp::And => Bin::And,
        BinOp::Or => Bin::Or,
        BinOp::Eq => Bin::Eq,
        BinOp::Lt => Bin::Lt,
        BinOp::Mul => Bin::Mul,
        _ => {
            return Err(SpecError::Shape(
                "contract proof does not model division".into(),
            ));
        }
    })
}
