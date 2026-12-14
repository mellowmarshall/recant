//! R-MIR's park flags and data memory in QF_BV, for the R-MIR encodings
//! (`crate::rmir`, `crate::rmir_block`): the park flag of each live value
//! and the run's memory (the names: `crate::machine`), and what each
//! instruction does to them, read from the R-MIR documentation
//! (crates/recant-mir README, `Instr::Mem` and `Instr::Flag`), not from the
//! interpreter's code.
//!
//! A value's park flag travels with its word: links and calls pass it. An
//! instruction checks in this order: a parked operand (the consumed value,
//! or a value its expression reads) or a wrong flag is `SParked`; a
//! nonzero word under `parkz` or `wakez` is `SNull`; an address at or past
//! `msize` is `SMem`. `unburn` stops with `SHorizon` and checks no flag. A
//! condition or an assertion that reads a parked value is `SParked`, before
//! its value counts.
//!
//! **A run of words alone** (`Side::words`) has no flags nor memory: every
//! value is live, and a memory or flag instruction is
//! [`EncodeError::Unencoded`]. The certificates whose other side has no
//! memory (invert, backend, lift) encode R-MIR this way.

use crate::machine::{self, Code, Event, Mem};
use crate::rmir::EncodeError;
use crate::rmir_word::{Known, Words, step, truth};
use crate::smtlib::{Script, Sort, app, lit};
use recant_mir::ir::{Expr, FlagOp, Instr, MemOp, Value};
use std::collections::HashMap;

/// The state of a block's run besides its words.
#[derive(Clone, Debug, Default)]
pub(crate) struct Side {
    /// Flags and memory are modelled (else a run of words alone).
    pub(crate) machine: bool,
    /// The park flag of each live value that is not statically live.
    pub(crate) parks: HashMap<Value, String>,
    /// The data memory (`None`: none; an access stops with `SMem`).
    pub(crate) mem: Option<Mem>,
}

impl Side {
    /// A run of words alone.
    pub(crate) fn words() -> Side {
        Side::default()
    }

    /// A run with flags and memory: the values `vals` with flags `parks`,
    /// and the memory `mem`.
    pub(crate) fn machine(
        vals: impl IntoIterator<Item = Value>,
        parks: &[String],
        mem: Option<Mem>,
    ) -> Side {
        let mut s = Side {
            machine: true,
            parks: HashMap::new(),
            mem,
        };
        s.put(vals, parks);
        s
    }

    /// Give the values `vals` the flags `parks`.
    pub(crate) fn put(&mut self, vals: impl IntoIterator<Item = Value>, parks: &[String]) {
        for (v, p) in vals.into_iter().zip(parks) {
            self.set(v, p.clone());
        }
    }

    fn set(&mut self, v: Value, p: String) {
        match p == machine::live() {
            true => drop(self.parks.remove(&v)),
            false => drop(self.parks.insert(v, p)),
        }
    }

    /// The flag of `v`.
    pub(crate) fn park(&self, v: Value) -> String {
        self.parks.get(&v).cloned().unwrap_or_else(machine::live)
    }

    /// The flags of `vs`, which leave (a link or a call consumes them).
    pub(crate) fn take(&mut self, vs: impl IntoIterator<Item = Value>) -> Vec<String> {
        vs.into_iter()
            .map(|v| self.parks.remove(&v).unwrap_or_else(machine::live))
            .collect()
    }

    /// A `Bool`: `e` reads a parked value. A run that goes on past the
    /// read has every value `e` reads live, so from here their flags are
    /// the live literal (a later event counts only when this one is false;
    /// so a wake after a read is a certain stop, `machine::must_stop`).
    pub(crate) fn reads_parked(&mut self, e: &Expr) -> String {
        let mut vs = Vec::new();
        e.each_value(&mut |v| vs.push(v));
        let ps: Vec<String> = vs.iter().map(|v| machine::parked(&self.park(*v))).collect();
        for v in vs {
            self.set(v, machine::live());
        }
        machine::any(&ps)
    }

    /// The event of a condition or assertion that reads `e`: `SParked`.
    pub(crate) fn check(&mut self, e: &Expr) -> Event {
        (self.reads_parked(e), Code::Parked.lit())
    }

    /// True when instruction `i` can emit a non-`"false"` stop event that
    /// needs a pre-instruction snapshot in [`crate::rmir`]: a memory or
    /// flag instruction, or an update whose operand can stop with
    /// `SAssert` (a 64-bit division lane, #2087).
    pub(crate) fn needs_snap(&self, i: &Instr) -> bool {
        !self.parks.is_empty()
            || matches!(i, Instr::Mem { .. } | Instr::Flag { .. })
            || matches!(i, Instr::Update { e, .. } if e.can_assert())
    }

    /// Run instruction `i` (not a call) of procedure `proc` on the live
    /// values `env`: its stop events, in order.
    pub(crate) fn instr(
        &mut self,
        s: &mut Script,
        known: &mut Known,
        proc: &str,
        env: &mut HashMap<Value, String>,
        i: &Instr,
    ) -> Result<Vec<Event>, EncodeError> {
        let parked = |c: String| (c, Code::Parked.lit());
        match i {
            Instr::Update { src, e, .. } => {
                let ev = machine::any(&[machine::parked(&self.park(*src)), self.reads_parked(e)]);
                let flags = &known.flags;
                let stops = Words { proc, env, flags }.stops(e)?;
                self.take([*src]);
                step(s, known, proc, env, i)?;
                let assert = (stops != "false").then(|| (stops, Code::Assert.lit()));
                return Ok([parked(ev)].into_iter().chain(assert).collect());
            }
            Instr::Swap { src, .. } => {
                let [a, b] = [src.0, src.1].map(|v| machine::parked(&self.park(v)));
                self.take([src.0, src.1]);
                step(s, known, proc, env, i)?;
                return Ok(vec![parked(machine::any(&[a, b]))]);
            }
            Instr::Mem { .. } | Instr::Flag { .. } if !self.machine => {
                return Err(EncodeError::Unencoded {
                    proc: proc.to_string(),
                    what: recant_mir::print::instr_word(i),
                });
            }
            _ => {}
        }
        let words = |env: &HashMap<Value, String>, x: &Expr| {
            let flags = HashMap::new();
            Words {
                proc,
                env,
                flags: &flags,
            }
            .expr(x)
        };
        let null = |z: bool, x: &str| match z {
            true => (truth(x), Code::Null.lit()),
            false => ("false".to_string(), Code::Null.lit()),
        };
        let (src, dst, events, word, flag) = match i {
            Instr::Mem { op, dst, src, addr } => {
                let (x, p) = (words(env, &Expr::Val(*src))?, self.park(*src));
                let ev = machine::any(&[machine::parked(&p), self.reads_parked(addr)]);
                let a = words(env, addr)?;
                let (out, at) = match &self.mem {
                    Some(m) => (app("bvuge", &[&a, &m.size]), app("select", &[&m.array, &a])),
                    None => ("true".to_string(), lit(32, 0)),
                };
                let word = match op {
                    MemOp::Exch => {
                        if let Some(m) = &mut self.mem {
                            m.array = s.define("m", Sort::Mem, &app("store", &[&m.array, &a, &x]));
                        }
                        at
                    }
                    MemOp::Xor => app("bvxor", &[&x, &at]),
                };
                let events = vec![parked(ev), (out, Code::Mem.lit())];
                (*src, *dst, events, word, machine::live())
            }
            Instr::Flag { op, dst, src } => {
                let (x, p) = (words(env, &Expr::Val(*src))?, self.park(*src));
                let (events, word, flag) = match op {
                    FlagOp::Park { z } => (
                        vec![parked(machine::parked(&p)), null(*z, &x)],
                        x,
                        machine::flag(Some(*z)),
                    ),
                    FlagOp::Wake { z } => (
                        vec![
                            parked(machine::not_flag(&p, &machine::flag(Some(*z)))),
                            null(*z, &x),
                        ],
                        x,
                        machine::live(),
                    ),
                    FlagOp::Burn => (
                        vec![parked(machine::parked(&p))],
                        lit(32, 0),
                        machine::live(),
                    ),
                    FlagOp::InExch
                    | FlagOp::InEnd
                    | FlagOp::OutCommit
                    | FlagOp::UnInExch
                    | FlagOp::UnInEnd
                    | FlagOp::UnOutCommit => {
                        return Err(EncodeError::Unencoded {
                            proc: proc.to_string(),
                            what: recant_mir::print::instr_word(i),
                        });
                    }
                    FlagOp::Unburn => (
                        vec![("true".to_string(), Code::Horizon.lit())],
                        x,
                        machine::live(),
                    ),
                };
                (*src, *dst, events, word, flag)
            }
            _ => {
                return Err(EncodeError::Malformed {
                    proc: proc.to_string(),
                    msg: "a call where an instruction belongs".to_string(),
                });
            }
        };
        let x = words(env, &Expr::Val(src))?;
        env.remove(&src);
        self.take([src]);
        let w = match word == x {
            true => word,
            false => s.define("w", Sort::Bv(32), &word),
        };
        env.insert(dst, w);
        self.set(dst, flag);
        Ok(events)
    }
}
