//! The vocabulary of a run's state besides its words, which the R-MIR
//! encodings (`crate::rmir`, `crate::rmir_block`) and the core reading
//! (`crate::core_exec`, `crate::core_seg`) both state their claims in: a
//! stop code, a park flag per variable and the data memory (spec/core
//! README, Core v0d). Each side writes its own meaning of each instruction
//! in these terms (`crate::rmir_state` from the R-MIR documentation,
//! `crate::core_state` from core.bend); this module gives only the names.
//!
//! - **Stop code**: a 3-bit word, one value per core.bend `Stop` that a
//!   checked program can reach ([`Code`]); `SCheck` cannot happen (core law
//!   `no_check_stop`). It is read only when the run stopped.
//! - **Park flag**: a 2-bit word, PISA-T's park flag: 0 live (`StCon`), 1
//!   parked at the peak (`park`, `StPark{False}`), 2 parked NullZero
//!   (`parkz`, `StPark{True}`). A free flag may be 3, a cell parked in
//!   neither mode; both sides read "parked" as "not 0" and a mode as its
//!   own value, so they agree on it too.
//! - **Data memory**: an SMT array from 32-bit addresses to words, and its
//!   size `msize`, a 32-bit word: word `i` of core.bend's `Mem` is the
//!   array at `i`, for `i < msize`. A memory of 2^32 words or more is not
//!   modelled. Words at and past `msize` are never read nor written by a run
//!   that does not stop (both sides stop with `SMem` first), so two runs that
//!   end with equal arrays end with equal memories.

use crate::smtlib::{Sort, eq, ite, lit, not, or};

/// The sort of a stop code.
pub const CODE: Sort = Sort::Bv(3);

/// The sort of a park flag.
pub const PARK: Sort = Sort::Bv(2);

/// Why a run stopped (core.bend `Stop`, but `SCheck`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    /// `SAssert`.
    Assert,
    /// `SFuel`.
    Fuel,
    /// `SMem`.
    Mem,
    /// `SParked`.
    Parked,
    /// `SNull`.
    Null,
    /// `SHorizon`.
    Horizon,
}

impl Code {
    /// Every code, in order.
    pub const ALL: [Code; 6] = [
        Code::Assert,
        Code::Fuel,
        Code::Mem,
        Code::Parked,
        Code::Null,
        Code::Horizon,
    ];

    /// The code's 3-bit literal.
    pub fn lit(self) -> String {
        let n = Code::ALL.iter().position(|c| *c == self).unwrap_or(0);
        lit(3, n as u64 + 1)
    }

    /// core.bend's name.
    pub fn name(self) -> &'static str {
        match self {
            Code::Assert => "SAssert",
            Code::Fuel => "SFuel",
            Code::Mem => "SMem",
            Code::Parked => "SParked",
            Code::Null => "SNull",
            Code::Horizon => "SHorizon",
        }
    }

    /// The code whose literal value is `v`.
    pub fn of(v: u64) -> Option<Code> {
        Code::ALL
            .get(usize::try_from(v.checked_sub(1)?).ok()?)
            .copied()
    }
}

/// A park flag's literal: live, parked at the peak (`z` false) or parked
/// NullZero (`z` true).
pub fn flag(park: Option<bool>) -> String {
    lit(
        2,
        match park {
            None => 0,
            Some(false) => 1,
            Some(true) => 2,
        },
    )
}

/// The live flag.
pub fn live() -> String {
    flag(None)
}

/// A `Bool`: the flag `p` is parked (`false` for the live literal, so a
/// run with no park flags makes no terms).
pub fn parked(p: &str) -> String {
    match p == live() {
        true => "false".to_string(),
        false => not(&eq(p, &live())),
    }
}

/// The disjunction of `ts`, leaving out each `false` (so a run with no
/// park flags makes no terms).
pub fn any(ts: &[String]) -> String {
    or(&ts
        .iter()
        .filter(|t| *t != "false")
        .cloned()
        .collect::<Vec<_>>())
}

/// A run's data memory: the array term and the size term.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mem {
    /// The array.
    pub array: String,
    /// `msize`.
    pub size: String,
}

/// A `Bool` for a certificate's premise: the run ends (`ok`), or stops with
/// a Core v0d stop (`SMem`, `SParked`, `SNull` or `SHorizon`, code `code`),
/// which a program may make certain (`parkz b; wake b` always stops, and the
/// inverse of a burn always does). A run that can only stop with `SAssert`
/// or `SFuel` fails it.
pub fn possible(ok: &str, code: &str) -> String {
    let mut ways = vec![ok.to_string()];
    ways.extend(
        [Code::Mem, Code::Parked, Code::Null, Code::Horizon]
            .iter()
            .map(|c| eq(code, &c.lit())),
    );
    or(&ways)
}

/// A stop event: the `Bool` that the run stops at it, and the code term.
pub type Event = (String, String);

/// The run's stop from its events in run order: the `Bool` that it stops,
/// and the code of the first event that holds (a later event's condition
/// is computed on words a stopped run never reaches, so only the first one
/// counts).
pub fn first(events: &[Event]) -> (String, String) {
    let conds: Vec<String> = events.iter().map(|(c, _)| c.clone()).collect();
    let mut code = Code::Assert.lit();
    for (c, k) in events.iter().rev() {
        code = match c.as_str() {
            "true" => k.clone(),
            "false" => code,
            _ if *k == code => code,
            _ => ite(c, k, &code),
        };
    }
    (any(&conds), code)
}
