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
//! **The state** (Core v0d) is the store's words, a park flag per variable
//! and the data memory (`crate::machine`), and a stopped state's reason is
//! a stop code. The park checks of an `if`'s condition and exit assertion
//! and of a loop's entry assertion and exit condition come before their
//! value is used (`gate(flive(...), SParked, ...)`); the straight-line
//! statements are `crate::core_state`'s.
//!
//! It shares no code with recant-mir; the words are `crate::core_word`.

use crate::core_state::{Store, check};
use crate::core_terms::{Core, Stmt, inv};
use crate::core_word::{eval, truth};
use crate::machine::{self, Code, Event, Mem};
use crate::smtlib::{Script, Sort, and, ite};
use std::fmt;

/// The state a statement runs on and produces (core.bend `Outcome`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Out {
    /// A `Bool`: the state is `ROk` (else `RStop`).
    pub ok: String,
    /// When stopped, the reason's code (`crate::machine::Code`).
    pub stop: String,
    /// The store's words, when `ok`.
    pub store: Vec<String>,
    /// The store's park flags, when `ok` (`crate::machine`).
    pub parks: Vec<String>,
    /// The store's data memory (`None`: the store has no `StMem`).
    pub mem: Option<Mem>,
}

impl Out {
    /// `ROk{store}`, every variable live and no data memory.
    pub fn start(store: Vec<String>) -> Out {
        let parks = vec![machine::live(); store.len()];
        Out::with(store, parks, None)
    }

    /// `ROk{store}` with these park flags and data memory.
    pub fn with(store: Vec<String>, parks: Vec<String>, mem: Option<Mem>) -> Out {
        Out {
            ok: "true".to_string(),
            stop: Code::Assert.lit(),
            store,
            parks,
            mem,
        }
    }

    /// `ROk` of this state's store (its words, flags and memory).
    pub(crate) fn fresh(&self) -> Out {
        Out::with(self.store.clone(), self.parks.clone(), self.mem.clone())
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

    /// The script the encoder writes into.
    pub(crate) fn script(&mut self) -> &mut Script {
        self.s
    }

    pub(crate) fn word(&mut self, term: String) -> Result<String, ExecError> {
        self.define(Sort::Bv(32), term)
    }

    pub(crate) fn bool(&mut self, term: String) -> Result<String, ExecError> {
        self.define(Sort::Bool, term)
    }

    pub(crate) fn eval(
        &self,
        e: &crate::core_terms::Exp,
        store: &[String],
    ) -> Result<String, ExecError> {
        eval(e, store).ok_or_else(|| ExecError::Unchecked(format!("{e:?} reads past the store")))
    }

    /// `ite(g, a, b)` of two terms of sort `sort`, defined when they differ.
    fn pick(&mut self, sort: Sort, g: &str, a: &str, b: &str) -> Result<String, ExecError> {
        match a == b {
            true => Ok(a.to_string()),
            false => self.define(sort, ite(g, a, b)),
        }
    }

    /// `ite(g, a, b)` of two states.
    pub(crate) fn choose(&mut self, g: &str, a: &Out, b: &Out) -> Result<Out, ExecError> {
        let mut store = Vec::new();
        for (x, y) in a.store.iter().zip(&b.store) {
            store.push(self.pick(Sort::Bv(32), g, x, y)?);
        }
        let mut parks = Vec::new();
        for (x, y) in a.parks.iter().zip(&b.parks) {
            parks.push(self.pick(machine::PARK, g, x, y)?);
        }
        let mem = match (&a.mem, &b.mem) {
            (Some(x), Some(y)) => Some(Mem {
                array: self.pick(Sort::Mem, g, &x.array, &y.array)?,
                size: x.size.clone(),
            }),
            _ => a.mem.clone(),
        };
        Ok(Out {
            ok: self.bool(ite(g, &a.ok, &b.ok))?,
            stop: self.pick(machine::CODE, g, &a.stop, &b.stop)?,
            store,
            parks,
            mem,
        })
    }

    /// `st` when it is stopped, else `r` (which ran on `st`'s store).
    pub(crate) fn after(&mut self, st: &Out, r: Out) -> Result<Out, ExecError> {
        if st.ok == "true" {
            return Ok(r);
        }
        Ok(Out {
            ok: self.bool(and(&[st.ok.clone(), r.ok]))?,
            stop: self.pick(machine::CODE, &st.ok, &r.stop, &st.stop)?,
            ..r
        })
    }

    /// A stop with `code` on the state `st`.
    fn stop(&self, code: Code, st: &Out) -> Out {
        Out {
            ok: "false".to_string(),
            stop: code.lit(),
            ..st.clone()
        }
    }

    /// The state `st` after the stop events `events` (in order), when none
    /// holds `then`.
    pub(crate) fn gate(&mut self, st: &Out, events: &[Event], then: Out) -> Result<Out, ExecError> {
        let (stops, code) = machine::first(events);
        if stops == "false" {
            return Ok(then);
        }
        let stops = self.bool(stops)?;
        let stopped = Out {
            ok: "false".to_string(),
            stop: code,
            ..st.clone()
        };
        self.choose(&stops, &stopped, &then)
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
            let stop = self.pick(machine::CODE, &st.ok, &Code::Fuel.lit(), &st.stop)?;
            return Ok(Out {
                ok: "false".to_string(),
                stop,
                ..st.clone()
            });
        };
        let s = &st.store;
        let here = st.fresh();
        let r = match c {
            Stmt::Skip => return Ok(st.clone()),
            Stmt::Seq(a, b) => {
                let one = self.exec(k, a, it, true, st)?;
                return self.exec(k, b, it, true, &one);
            }
            Stmt::If { c, t, f, d, .. } => {
                let cond = self.bool(truth(&self.eval(c, s)?))?;
                let rt = self.exec(k, t, it, true, &here)?;
                let rt = self.exit(true, d, &rt)?;
                let rf = self.exec(k, f, it, true, &here)?;
                let rf = self.exit(false, d, &rf)?;
                let picked = self.choose(&cond, &rt, &rf)?;
                let events = self.check(c, &here, None)?;
                self.gate(&here, &events, picked)?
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
                self.exec(j, &body, j, true, &here)?
            }
            Stmt::Loop {
                a, b, r, c: cond, ..
            } => {
                // entry: the assertion must have the value `first`
                let body = self.exec(j, b, j, true, &here)?;
                // lb: after the body, the exit condition ends the loop
                let y = body.fresh();
                let done = self.bool(truth(&self.eval(cond, &y.store)?))?;
                let again = match it.checked_sub(1) {
                    None => self.stop(Code::Fuel, &y),
                    Some(i) => {
                        let back = self.exec(j, r, j, true, &y)?;
                        self.exec(k, c, i, false, &back)?
                    }
                };
                let lb = self.choose(&done, &y, &again)?;
                let events = self.check(cond, &y, None)?;
                let lb = self.gate(&y, &events, lb)?;
                let lb = self.choose(&body.ok, &lb, &body)?;
                let events = self.check(a, &here, Some(first))?;
                self.gate(&here, &events, lb)?
            }
            _ => {
                let store = Store {
                    words: s,
                    parks: &st.parks,
                    mem: st.mem.as_ref(),
                };
                let fx = store
                    .effect(c)
                    .ok_or_else(|| ExecError::Unchecked(format!("{c:?} on the store")))?;
                let mut next = here.clone();
                if let Some((x, w, p)) = fx.set {
                    next.store[x] = self.word(w)?;
                    next.parks[x] = match p == st.parks[x] || p == machine::live() {
                        true => p,
                        false => self.define(machine::PARK, p)?,
                    };
                }
                if let (Some(a), Some(m)) = (fx.mem, next.mem.as_mut()) {
                    m.array = self.define(Sort::Mem, a)?;
                }
                self.gate(&here, &fx.events, next)?
            }
        };
        self.after(st, r)
    }

    /// The events of a check of `e` on `st` (`crate::core_state::check`).
    pub(crate) fn check(
        &self,
        e: &crate::core_terms::Exp,
        st: &Out,
        want: Option<bool>,
    ) -> Result<Vec<Event>, ExecError> {
        let want = want.map(|b| b.to_string());
        check(e, &st.store, &st.parks, want.as_deref())
            .ok_or_else(|| ExecError::Unchecked(format!("{e:?} reads past the store")))
    }

    /// core.bend `exit(expect, d, r)`: after a branch, the exit assertion
    /// reads no parked variable and must have the value `expect`.
    pub(crate) fn exit(
        &mut self,
        expect: bool,
        d: &crate::core_terms::Exp,
        r: &Out,
    ) -> Result<Out, ExecError> {
        let events = self.check(d, r, Some(expect))?;
        let kept = self.gate(r, &events, r.fresh())?;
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
            Stmt::Skip
            | Stmt::Upd(..)
            | Stmt::Exch(..)
            | Stmt::Mxor(..)
            | Stmt::Park(..)
            | Stmt::Wake(..)
            | Stmt::Burn(..)
            | Stmt::Unburn(..) => Some(0),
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

/// `exec(ps, k, c, it, True, ROk{store})` of `core`'s term `c` into `s`,
/// from the state `start` (`Out::start` or `Out::with`).
pub fn run(
    s: &mut Script,
    core: &Core,
    (k, it): (u32, u32),
    c: &Stmt,
    start: Out,
) -> Result<Out, ExecError> {
    Exec::new(core, s).exec(k, c, it, true, &start)
}
