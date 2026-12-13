//! The store a run works on (core.bend `Store`): one [`Cell`] per variable,
//! live or parked, and the data memory (rule R-MEM), words `[0, msize)`.
//! The effects of the memory and park-flag instructions on it, each with
//! core.bend's checks in core.bend's order (`exec`'s `SExch`, `SMxor`,
//! `SPark`, `SWake`, `SBurn`, `SUnburn` cases): a value that is not live
//! is `SCheck` (the interpreter finds it before these run), then a parked
//! operand or a wrong flag `SParked`, then a nonzero NullZero word
//! `SNull`, then an address at or past `msize` `SMem`. The inverse of a
//! burn checks no flag and stops with `SHorizon` (core.bend `SUnburn`,
//! which PISA-T's backward `BURN` orders differently: spec/core/README.md).

use super::Stop;
use crate::ir::{FlagOp, MemOp};
use std::collections::VecDeque;

/// A variable's word and park flag (core.bend `StCon` or `StPark{z}`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Cell {
    /// The word (a parked cell keeps its word).
    pub w: u32,
    /// `None` when live; `Some(z)` when parked, `z` true for NullZero
    /// (PISA-T park flag 2), false for parked at the peak (flag 1).
    pub park: Option<bool>,
}

impl Cell {
    /// A live cell.
    pub fn live(w: u32) -> Cell {
        Cell { w, park: None }
    }
}

/// A whole store: the variables in store order and the data memory.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct State {
    /// The variables.
    pub vars: Vec<Cell>,
    /// The data memory: word `i` at position `i`; `msize` is its length.
    pub mem: Vec<u32>,
}

#[doc = "Input and output state shared across procedures. Output remains available if a run stops."]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Streams {
    #[doc = "Input words, oldest first."]
    pub input: VecDeque<u32>,
    #[doc = "Emitted words, oldest first."]
    pub output: Vec<u32>,
}

pub(super) struct Effects<'a> {
    pub(super) mem: Vec<u32>,
    pub(super) streams: &'a mut Streams,
}

impl State {
    /// The store of `n` live variables and a data memory read from the
    /// flat word list `words`: the first `n` words are the variables, the
    /// rest the memory (the run-line form, `recant_ast::runs`). `None`
    /// when there are fewer than `n` words.
    pub fn flat(n: usize, words: &[u32]) -> Option<State> {
        let (vars, mem) = (words.get(..n)?, words.get(n..)?);
        Some(State {
            vars: vars.iter().map(|w| Cell::live(*w)).collect(),
            mem: mem.to_vec(),
        })
    }

    /// The park flags of the variables, in order (`Cell::park`).
    pub fn parks(&self) -> Vec<Option<bool>> {
        self.vars.iter().map(|c| c.park).collect()
    }

    /// The flat word list: the variables' words, then the memory (park
    /// flags are not in it: [`State::parks`]).
    pub fn words(&self) -> Vec<u32> {
        self.vars
            .iter()
            .map(|c| c.w)
            .chain(self.mem.iter().copied())
            .collect()
    }
}

/// Fail with `why` unless `ok`.
fn gate(ok: bool, why: Stop) -> Result<(), Stop> {
    ok.then_some(()).ok_or(why)
}

/// `x <=> m[a]` or `x ^= m[a]` on the cell `x` and the address `a`
/// (core.bend `mexch`, `mmxor`): the cell defined, or `SMem` past the end.
/// The caller has made core.bend's earlier checks (`upd_ok`, then `rlive`:
/// `x` and the address's reads live and unparked), so `x` is live here.
pub fn mem(op: MemOp, x: Cell, a: u32, m: &mut [u32]) -> Result<Cell, Stop> {
    let word = usize::try_from(a)
        .ok()
        .and_then(|i| m.get_mut(i))
        .ok_or(Stop::Mem)?;
    Ok(Cell::live(match op {
        MemOp::Exch => std::mem::replace(word, x.w),
        MemOp::Xor => x.w ^ *word,
    }))
}

/// [`FlagOp`] on the cell `x` (core.bend `park`, `wake`, `burn` with
/// `wflag` and `zok`): the cell defined.
pub fn flag(op: FlagOp, x: Cell, streams: &mut Streams) -> Result<Cell, Stop> {
    // core.bend zok: NullZero needs the word 0
    let zok = |z: bool| gate(!z || x.w == 0, Stop::Null);
    match op {
        FlagOp::Park { z } => {
            gate(x.park.is_none(), Stop::Parked)?;
            zok(z)?;
            Ok(Cell { park: Some(z), ..x })
        }
        FlagOp::Wake { z } => {
            gate(x.park == Some(z), Stop::Parked)?;
            zok(z)?;
            Ok(Cell::live(x.w))
        }
        FlagOp::Burn => {
            gate(x.park.is_none(), Stop::Parked)?;
            Ok(Cell::live(0))
        }
        FlagOp::InExch => {
            gate(x.park.is_none(), Stop::Parked)?;
            zok(true)?;
            Ok(Cell::live(streams.input.pop_front().ok_or(Stop::In)?))
        }
        FlagOp::InEnd => {
            gate(x.park.is_none(), Stop::Parked)?;
            Ok(Cell::live(x.w ^ u32::from(streams.input.is_empty())))
        }
        FlagOp::OutCommit => {
            gate(x.park.is_none(), Stop::Parked)?;
            streams.output.push(x.w);
            Ok(x)
        }
        FlagOp::Unburn => Err(Stop::Horizon),
        FlagOp::UnInExch | FlagOp::UnInEnd | FlagOp::UnOutCommit => {
            gate(x.park.is_none(), Stop::Parked)?;
            Err(Stop::Horizon)
        }
    }
}
