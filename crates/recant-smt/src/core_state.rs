//! core.bend's park flags and data memory in QF_BV, for the core reading
//! (`crate::core_exec`, `crate::core_seg`): the straight-line statements
//! `SUpd`, `SExch`, `SMxor`, `SPark`, `SWake`, `SBurn` and `SUnburn` on a
//! store of words, park flags and a memory (the names: `crate::machine`).
//! Each check is core.bend's, in core.bend's order: `SCheck` cannot happen
//! (the terms are checked), then `rlive` (the written variable and every
//! variable the expression reads unparked, `SParked`), `wflag` and the park
//! checks (`SParked`), `zok` (`SNull`), then `inmem` (`SMem`). `SUnburn`
//! stops with `SHorizon` and checks no flag.
//!
//! It shares no code with recant-mir nor with the R-MIR side
//! (`crate::rmir_state`); the words are `crate::core_word`.

use crate::core_terms::{Exp, Op, Stmt};
use crate::core_word::{apply, bv32, eval, not_bool, truth};
use crate::machine::{self, Code, Event, Mem};
use crate::smtlib::{app, eq, lit, not};

/// A core store's variables: their words and park flags, and the memory.
pub(crate) struct Store<'s> {
    /// The words.
    pub(crate) words: &'s [String],
    /// The park flags.
    pub(crate) parks: &'s [String],
    /// The data memory (`None`: the store has no `StMem`).
    pub(crate) mem: Option<&'s Mem>,
}

/// What a statement does: its stop events in order, the variable it sets
/// (its index, word and flag) and the memory after it. Each term is to be
/// defined by the caller; none reads a stopped run's words.
pub(crate) struct Effect {
    /// The stop events.
    pub(crate) events: Vec<Event>,
    /// The variable set.
    pub(crate) set: Option<(usize, String, String)>,
    /// The memory's array after it, when it changes.
    pub(crate) mem: Option<String>,
}

/// The variables `e` reads.
fn reads(e: &Exp, out: &mut Vec<usize>) {
    match e {
        Exp::Lit(_) => {}
        Exp::Var(x) => out.push(*x),
        Exp::Bin(_, a, b) => {
            reads(a, out);
            reads(b, out);
        }
        Exp::Not(a) | Exp::Shl(a, _) | Exp::Shr(a, _) => reads(a, out),
    }
}

/// A `Bool`: a variable `e` reads is parked (core.bend `flive` false).
pub(crate) fn parked_read(e: &Exp, parks: &[String]) -> Option<String> {
    let mut vs = Vec::new();
    reads(e, &mut vs);
    let ps = vs
        .iter()
        .map(|x| parks.get(*x).map(|p| machine::parked(p)))
        .collect::<Option<Vec<_>>>()?;
    Some(machine::any(&ps))
}

impl Store<'_> {
    fn get(&self, x: usize) -> Option<(&String, &String)> {
        Some((self.words.get(x)?, self.parks.get(x)?))
    }

    /// core.bend `rlive(s, x, e)` false: `x` or a variable `e` reads is
    /// parked.
    fn not_rlive(&self, x: usize, e: &Exp) -> Option<String> {
        let (_, p) = self.get(x)?;
        Some(machine::any(&[
            machine::parked(p),
            parked_read(e, self.parks)?,
        ]))
    }

    /// The memory's `inmem` false (`SMem`), its array, for the address `w`:
    /// a store without memory stops at every address.
    fn inmem(&self, w: &str) -> (String, Option<&String>) {
        match self.mem {
            None => ("true".to_string(), None),
            Some(m) => {
                let out = match (bv32(w), bv32(&m.size)) {
                    (Some(addr), Some(size)) => (addr >= size).to_string(),
                    _ => app("bvuge", &[w, &m.size]),
                };
                (out, Some(&m.array))
            }
        }
    }

    /// What `c` does on this store, or `None` when `c` is not a
    /// straight-line statement of this module (or reads past the store).
    pub(crate) fn effect(&self, c: &Stmt) -> Option<Effect> {
        let parked = |cond: String| (cond, Code::Parked.lit());
        let null = |z: bool, h: &str| match z {
            true => (truth(h), Code::Null.lit()),
            false => ("false".to_string(), Code::Null.lit()),
        };
        Some(match c {
            Stmt::Upd(op, x, e) => {
                let (h, p) = self.get(*x)?;
                let v = eval(e, self.words)?;
                Effect {
                    events: vec![parked(self.not_rlive(*x, e)?)],
                    set: Some((*x, apply(*op, h, &v), p.clone())),
                    mem: None,
                }
            }
            Stmt::Exch(x, e) | Stmt::Mxor(x, e) => {
                let (h, p) = self.get(*x)?;
                let w = eval(e, self.words)?;
                let (out, array) = self.inmem(&w);
                let events = vec![parked(self.not_rlive(*x, e)?), (out, Code::Mem.lit())];
                // a store without memory stops at the bounds check: no word
                let at = match array {
                    Some(a) => app("select", &[a, &w]),
                    None => lit(32, 0),
                };
                let (word, mem) = match c {
                    Stmt::Exch(..) => (at, array.map(|a| app("store", &[a, &w, h]))),
                    _ => (apply(Op::Xor, h, &at), None),
                };
                Effect {
                    events,
                    set: Some((*x, word, p.clone())),
                    mem,
                }
            }
            Stmt::Park(z, x) => {
                let (h, p) = self.get(*x)?;
                Effect {
                    events: vec![parked(machine::parked(p)), null(*z, h)],
                    set: Some((*x, h.clone(), machine::flag(Some(*z)))),
                    mem: None,
                }
            }
            Stmt::Wake(z, x) => {
                let (h, p) = self.get(*x)?;
                // wflag: parked in the same mode
                let wrong = machine::not_flag(p, &machine::flag(Some(*z)));
                Effect {
                    events: vec![parked(wrong), null(*z, h)],
                    set: Some((*x, h.clone(), machine::live())),
                    mem: None,
                }
            }
            Stmt::Burn(x) => {
                let (_, p) = self.get(*x)?;
                Effect {
                    events: vec![parked(machine::parked(p))],
                    set: Some((*x, lit(32, 0), machine::live())),
                    mem: None,
                }
            }
            Stmt::Unburn(x) => {
                self.get(*x)?;
                Effect {
                    events: vec![("true".to_string(), Code::Horizon.lit())],
                    set: None,
                    mem: None,
                }
            }
            _ => return None,
        })
    }
}

/// The events of a check that reads `e` (an `if`'s condition or exit
/// assertion, a loop's entry assertion or exit condition): `SParked` when
/// it reads a parked variable, then `SAssert` when its truth is not
/// `want` (`None`: no assertion, a condition).
pub(crate) fn check(
    e: &Exp,
    words: &[String],
    parks: &[String],
    want: Option<&str>,
) -> Option<Vec<Event>> {
    let mut events = vec![(parked_read(e, parks)?, Code::Parked.lit())];
    if let Some(want) = want {
        let got = truth(&eval(e, words)?);
        let fail = match (got.as_str(), want) {
            ("true", "true") | ("false", "false") => "false".to_string(),
            ("true", "false") | ("false", "true") => "true".to_string(),
            (_, "true") => not_bool(&got),
            (_, "false") => got,
            ("true", _) => not_bool(want),
            ("false", _) => want.to_string(),
            _ => not(&eq(&got, want)),
        };
        events.push((fail, Code::Assert.lit()));
    }
    Some(events)
}
