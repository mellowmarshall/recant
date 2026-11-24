//! The relation the lifter states at the top of each loop it emits: what
//! every store variable holds there, as the LLVM function's values. The
//! checkers of the lift read it: recant-smt's structural check
//! (`lift_loop`) checks it true at each top against its own walk, and its
//! `lift-sim` certificate (the audit's) proves that every segment of the
//! run between two loop tops keeps it.
//!
//! The walk ([`crate::walk`]) keeps, on the path it is emitting, the LLVM
//! value each variable it wrote holds (a [`Path`]): an input holds its
//! parameter, a Bennett ancilla its instruction's value, a phi's ancilla
//! the phi, a condition's ancilla the condition, a loop's state variable
//! its phi inside the loop and the loop's last value after it. Where two
//! arms of a branch meet, a variable that holds the same value on both
//! keeps it; any other variable the arms wrote holds a word that depends
//! on the arm ([`Holds::Any`]). A variable set to a constant word before
//! a loop and unchanged through it holds [`Holds::Const`]; an erased slice
//! loop's countdown holds [`Holds::Left`] (#787). The branches
//! the path took to reach a loop are its facts. At each loop, and at each
//! unrolled iteration's mark (`crate::unroll`), the walk records the path;
//! once the store is known, each record becomes a [`Header`].

use std::collections::{BTreeMap, BTreeSet};

/// What a store variable holds at a loop's top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Holds {
    /// This LLVM value (a parameter, a phi, an instruction), zero-extended
    /// to 32 bits.
    Value(String),
    /// 0: nothing on the path to the loop writes it.
    Zero,
    /// The loop's own iteration counter: 0 when the loop is entered, the
    /// number of iterations done (not 0) when it comes back.
    Count,
    /// A 32-bit constant word set before the loop and left unchanged
    /// through it (a hoisted CRC polynomial, `crate::inplace`).
    Const(u32),
    /// An erased slice loop's countdown (#787, `crate::inplace`): this
    /// LLVM value (the slice's length parameter) less the word of the
    /// loop's counter (its counter phi `%i`), `len - i`.
    Left(String),
    /// A word that is no single LLVM value here (it depends on the arm of a
    /// branch the path passed, or it is a finished loop's counter); the
    /// loop does not read it.
    Any,
}

/// The relation at the top of one loop the lifter emitted: an in-place
/// loop, or the one-iteration loop that marks the start of an unrolled
/// loop's iteration (`crate::unroll`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    /// The LLVM loop block (a block that jumps to itself), or the header
    /// of an unrolled loop.
    pub block: String,
    /// For an unrolled loop, the iteration (from 0) this top starts: the
    /// checker's copy `iteration` of `block` in its own unrolling.
    pub iteration: Option<usize>,
    /// The store index of the loop's counter: its entry assertion is
    /// `counter == 0`, and no other loop has this counter. A countdown
    /// loop's counter is its counter phi's ancilla (#787): the header
    /// states it as the phi, and no variable as `Count`.
    pub counter: usize,
    /// What each store variable holds, in store order.
    pub holds: Vec<Holds>,
    /// The branches the path to the loop took: an LLVM `i1` value, and
    /// whether it was true.
    pub facts: Vec<(String, bool)>,
}

/// What the current path of the walk holds.
#[derive(Clone, Debug, Default)]
pub(crate) struct Path {
    /// The LLVM value each variable written on the path holds.
    holds: BTreeMap<String, String>,
    /// The variables written on the path that hold no single LLVM value.
    any: BTreeSet<String>,
    /// The variables set to a constant word on the path.
    consts: BTreeMap<String, u32>,
    /// The branches taken.
    facts: Vec<(String, bool)>,
    /// The path stops the run (an unrolled loop's stop block): no run
    /// goes on from it, so a join ignores it.
    stopped: bool,
}

impl Path {
    /// Variable `var` now holds the LLVM value `value`.
    pub(crate) fn wrote(&mut self, var: &str, value: &str) {
        self.any.remove(var);
        self.consts.remove(var);
        self.holds.insert(var.to_string(), value.to_string());
    }

    /// Variable `var` now holds the constant word `k`.
    pub(crate) fn wrote_const(&mut self, var: &str, k: u32) {
        self.holds.remove(var);
        self.any.remove(var);
        self.consts.insert(var.to_string(), k);
    }

    /// Variable `var` now holds a word that is no LLVM value.
    pub(crate) fn lost(&mut self, var: &str) {
        self.holds.remove(var);
        self.consts.remove(var);
        self.any.insert(var.to_string());
    }

    /// The path stops the run here.
    pub(crate) fn dead(&mut self) {
        self.stopped = true;
    }

    /// The path takes the branch on the LLVM value `cond` to its `taken`
    /// arm.
    pub(crate) fn took(&mut self, cond: &str, taken: bool) {
        self.facts.push((cond.to_string(), taken));
    }

    /// The path after a branch whose arms ended as `t` and `f`, from
    /// `self`, the path before it.
    pub(crate) fn join(&self, t: &Path, f: &Path) -> Path {
        // an arm that stops reaches no join: the path is the other arm's
        match (t.stopped, f.stopped) {
            (true, _) => {
                return Path {
                    facts: self.facts.clone(),
                    ..f.clone()
                };
            }
            (_, true) => {
                return Path {
                    facts: self.facts.clone(),
                    ..t.clone()
                };
            }
            _ => {}
        }
        let mut out = Path {
            holds: BTreeMap::new(),
            any: t.any.union(&f.any).cloned().collect(),
            consts: BTreeMap::new(),
            facts: self.facts.clone(),
            stopped: false,
        };
        for (var, k) in t.consts.iter().chain(&f.consts) {
            match (t.consts.get(var), f.consts.get(var)) {
                (Some(a), Some(b)) if a == b => drop(out.consts.insert(var.clone(), *k)),
                _ => drop(out.any.insert(var.clone())),
            }
        }
        for (var, value) in t.holds.iter().chain(&f.holds) {
            match (t.holds.get(var), f.holds.get(var)) {
                (Some(a), Some(b)) if a == b => drop(out.holds.insert(var.clone(), value.clone())),
                _ => drop(out.any.insert(var.clone())),
            }
        }
        out
    }
}

/// A loop top the walk emitted, before the store is known.
#[derive(Clone, Debug)]
pub(crate) struct Top {
    /// The LLVM loop block.
    pub(crate) block: String,
    /// The unrolled iteration it starts, if it is a mark (`Header`).
    pub(crate) iteration: Option<usize>,
    /// The loop's counter variable.
    pub(crate) counter: String,
    /// A countdown loop's (#787): its countdown variable and the slice's
    /// length parameter.
    pub(crate) left: Option<(String, String)>,
    /// The path at the loop's top.
    pub(crate) path: Path,
}

impl Top {
    /// The header of this top over the store `vars` (in store order).
    pub(crate) fn header(&self, vars: &[&str]) -> Header {
        // a countdown loop's counter is its phi's ancilla: no `Count`
        let holds = vars
            .iter()
            .map(|v| match &self.left {
                Some((rem, len)) if v == rem => Holds::Left(len.clone()),
                None if *v == self.counter => Holds::Count,
                _ => self.held(v),
            })
            .collect();
        Header {
            block: self.block.clone(),
            iteration: self.iteration,
            counter: vars.iter().position(|v| *v == self.counter).unwrap_or(0),
            holds,
            facts: self.path.facts.clone(),
        }
    }

    /// What the path holds in variable `v`.
    fn held(&self, v: &str) -> Holds {
        match (self.path.holds.get(v), self.path.consts.get(v)) {
            (Some(value), _) => Holds::Value(value.clone()),
            (None, Some(k)) => Holds::Const(*k),
            (None, None) if self.path.any.contains(v) => Holds::Any,
            (None, None) => Holds::Zero,
        }
    }
}
