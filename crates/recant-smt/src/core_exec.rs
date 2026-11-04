//! A QF_BV reading of spec/core/core.bend's `exec`: the run of a core
//! term with fuel `k` and iteration budget `it` (both numbers, as `exec`
//! takes them) from a store of word terms. Each case follows `exec` and its
//! helpers (`halt`, `upsel`, `ifsel`, `exit`, `entry`, `pass`, `lb`): a
//! stopped state stays stopped; with no fuel every statement stops with
//! `SFuel`; a call and a loop's bodies run with one unit of fuel less and a
//! budget equal to that fuel; a loop with no budget left that must return
//! to its top stops with `SFuel`. A loop is run as `exec` runs it, one
//! iteration per unit of budget, so the encoding is finite for every fuel
//! and budget, and exact. `SCheck` cannot happen: the terms are checked
//! (`crate::core_terms::read`).
//!
//! It shares no code with recant-mir; the words are `crate::core_word`.

use crate::core_terms::{Core, Stmt, inv};
use crate::core_word::{apply, eval, truth};
use crate::smtlib::{Script, Sort, and, eq, ite, not};
use std::fmt;

/// The state a statement runs on and produces (core.bend `Outcome`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Out {
    /// A `Bool`: the state is `ROk` (else `RStop`).
    pub ok: String,
    /// A `Bool`: when stopped, the reason is `SAssert` (else `SFuel`).
    pub assert: String,
    /// The store's words, when `ok`.
    pub store: Vec<String>,
}

impl Out {
    /// `ROk{store}`.
    pub fn start(store: Vec<String>) -> Out {
        Out {
            ok: "true".to_string(),
            assert: "false".to_string(),
            store,
        }
    }
}

/// Why a term is not encoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExecError {
    /// An expression reads a variable the store has not, or a call names a
    /// procedure the table has not (a term [`crate::core_terms::read`]
    /// refuses).
    Unchecked(String),
    /// The run would need more than [`MAX_TERMS`] definitions.
    TooLarge,
}

impl fmt::Display for ExecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExecError::Unchecked(m) => write!(f, "an unchecked term: {m}"),
            ExecError::TooLarge => write!(f, "the run needs more than {MAX_TERMS} definitions"),
        }
    }
}

impl std::error::Error for ExecError {}

/// The most definitions one encoded run may make (fuel and budget unroll
/// calls and loops; this keeps a query within the solver's memory limit).
pub const MAX_TERMS: usize = 200_000;

/// The encoder of `exec` on a program, into a script.
pub struct Exec<'c, 's> {
    core: &'c Core,
    s: &'s mut Script,
    terms: usize,
}

impl<'c, 's> Exec<'c, 's> {
    /// An encoder of runs of `core` into `s`.
    pub fn new(core: &'c Core, s: &'s mut Script) -> Self {
        Exec { core, s, terms: 0 }
    }

    fn define(&mut self, sort: Sort, term: String) -> Result<String, ExecError> {
        if term == "true" || term == "false" {
            return Ok(term);
        }
        self.terms += 1;
        if self.terms > MAX_TERMS {
            return Err(ExecError::TooLarge);
        }
        Ok(self.s.define("c", sort, &term))
    }

    fn word(&mut self, term: String) -> Result<String, ExecError> {
        self.define(Sort::Bv(32), term)
    }

    fn bool(&mut self, term: String) -> Result<String, ExecError> {
        self.define(Sort::Bool, term)
    }

    fn eval(&self, e: &crate::core_terms::Exp, store: &[String]) -> Result<String, ExecError> {
        eval(e, store).ok_or_else(|| ExecError::Unchecked(format!("{e:?} reads past the store")))
    }

    /// `ite(g, a, b)` of two states.
    fn choose(&mut self, g: &str, a: &Out, b: &Out) -> Result<Out, ExecError> {
        let mut store = Vec::new();
        for (x, y) in a.store.iter().zip(&b.store) {
            store.push(match x == y {
                true => x.clone(),
                false => self.word(ite(g, x, y))?,
            });
        }
        Ok(Out {
            ok: self.bool(ite(g, &a.ok, &b.ok))?,
            assert: self.bool(ite(g, &a.assert, &b.assert))?,
            store,
        })
    }

    /// `st` when it is stopped, else `r` (which ran on `st`'s store).
    fn after(&mut self, st: &Out, r: Out) -> Result<Out, ExecError> {
        if st.ok == "true" {
            return Ok(r);
        }
        Ok(Out {
            ok: self.bool(and(&[st.ok.clone(), r.ok]))?,
            assert: self.bool(ite(&st.ok, &r.assert, &st.assert))?,
            store: r.store,
        })
    }

    /// A stop for `why` (`SAssert` when true, else `SFuel`).
    fn stop(&self, assert: bool, store: &[String]) -> Out {
        Out {
            ok: "false".to_string(),
            assert: assert.to_string(),
            store: store.to_vec(),
        }
    }

    /// `exec(ps, k, c, it, first, st)`.
    pub fn exec(
        &mut self,
        k: u32,
        c: &Stmt,
        it: u32,
        first: bool,
        st: &Out,
    ) -> Result<Out, ExecError> {
        let Some(j) = k.checked_sub(1) else {
            // halt: an ok state stops with SFuel, a stopped one stays
            return Ok(Out {
                ok: "false".to_string(),
                assert: self.bool(and(&[not(&st.ok), st.assert.clone()]))?,
                store: st.store.clone(),
            });
        };
        let s = &st.store;
        let r = match c {
            Stmt::Skip => return Ok(st.clone()),
            Stmt::Seq(a, b) => {
                let one = self.exec(k, a, it, true, st)?;
                return self.exec(k, b, it, true, &one);
            }
            Stmt::Upd(op, x, e) => {
                let v = self.eval(e, s)?;
                let h = s
                    .get(*x)
                    .ok_or_else(|| ExecError::Unchecked(format!("variable {x}")))?;
                let mut store = s.clone();
                store[*x] = self.word(apply(*op, h, &v))?;
                Out::start(store)
            }
            Stmt::If { c, t, f, d, .. } => {
                let cond = self.bool(truth(&self.eval(c, s)?))?;
                let rt = self.exec(k, t, it, true, &Out::start(s.clone()))?;
                let rt = self.exit(true, d, &rt)?;
                let rf = self.exec(k, f, it, true, &Out::start(s.clone()))?;
                let rf = self.exit(false, d, &rf)?;
                self.choose(&cond, &rt, &rf)?
            }
            Stmt::Call(p) | Stmt::Uncall(p) => {
                let body = self
                    .core
                    .procs
                    .get(*p)
                    .ok_or_else(|| ExecError::Unchecked(format!("procedure {p}")))?;
                let body = match c {
                    Stmt::Uncall(_) => inv(body),
                    _ => body.clone(),
                };
                self.exec(j, &body, j, true, &Out::start(s.clone()))?
            }
            Stmt::Loop {
                a, b, r, c: cond, ..
            } => {
                // entry: the assertion must have the value `first`
                let pass = self.bool(eq(&truth(&self.eval(a, s)?), &first.to_string()))?;
                let body = self.exec(j, b, j, true, &Out::start(s.clone()))?;
                // lb: after the body, the exit condition ends the loop
                let y = body.store.clone();
                let done = self.bool(truth(&self.eval(cond, &y)?))?;
                let again = match it.checked_sub(1) {
                    None => self.stop(false, &y),
                    Some(i) => {
                        let back = self.exec(j, r, j, true, &Out::start(y.clone()))?;
                        self.exec(k, c, i, false, &back)?
                    }
                };
                let lb = self.choose(&done, &Out::start(y), &again)?;
                let lb = self.choose(&body.ok, &lb, &body)?;
                self.choose(&pass, &lb, &self.stop(true, s))?
            }
        };
        self.after(st, r)
    }

    /// core.bend `exit(expect, d, r)`: after a branch, the exit assertion
    /// must have the value `expect`.
    fn exit(
        &mut self,
        expect: bool,
        d: &crate::core_terms::Exp,
        r: &Out,
    ) -> Result<Out, ExecError> {
        let holds = self.bool(eq(&truth(&self.eval(d, &r.store)?), &expect.to_string()))?;
        let kept = Out {
            ok: holds.clone(),
            assert: not(&holds),
            store: r.store.clone(),
        };
        self.choose(&r.ok, &kept, r)
    }

    /// The fuel a run of `c` needs when it has no loop and no recursion:
    /// one, plus one per level of calls (`None` for a loop or a recursive
    /// call, where the need depends on the run).
    pub fn need(&self, c: &Stmt) -> Option<u32> {
        self.depth(c, &mut Vec::new()).map(|d| d + 1)
    }

    fn depth(&self, c: &Stmt, stack: &mut Vec<usize>) -> Option<u32> {
        match c {
            Stmt::Skip | Stmt::Upd(..) => Some(0),
            Stmt::Seq(a, b) | Stmt::If { t: a, f: b, .. } => {
                Some(self.depth(a, stack)?.max(self.depth(b, stack)?))
            }
            Stmt::Call(p) | Stmt::Uncall(p) => {
                if stack.contains(p) {
                    return None;
                }
                stack.push(*p);
                let d = self.depth(self.core.procs.get(*p)?, stack);
                stack.pop();
                Some(d? + 1)
            }
            Stmt::Loop { .. } => None,
        }
    }
}

/// `exec(ps, k, c, it, True, ROk{store})` of `core`'s term `c` into `s`.
pub fn run(
    s: &mut Script,
    core: &Core,
    (k, it): (u32, u32),
    c: &Stmt,
    store: Vec<String>,
) -> Result<Out, ExecError> {
    Exec::new(core, s).exec(k, c, it, true, &Out::start(store))
}

/// A `Bool`: `o` stopped with `SAssert` (`assert`) or `SFuel`.
pub fn stopped_with(o: &Out, assert: bool) -> String {
    let why = match assert {
        true => o.assert.clone(),
        false => not(&o.assert),
    };
    and(&[not(&o.ok), why])
}

/// A `Bool`: `o` ended with the store `w`.
pub fn ended_with(o: &Out, w: &[String]) -> String {
    let mut all = vec![o.ok.clone()];
    all.extend(o.store.iter().zip(w).map(|(a, b)| eq(a, b)));
    and(&all)
}
