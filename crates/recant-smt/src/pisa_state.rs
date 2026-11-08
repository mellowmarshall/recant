//! PISA-T's park flags and the program's data memory in the encoding
//! (#332): the operand check of every instruction (`opchk`, `bopchk`),
//! the park instructions and `BURN` forward and backward (`fwd`, `bwd`),
//! and an access to the program's memory at an address that is a term, all
//! read from `spec/isa/isa.bend`.
//!
//! - **Park flags.** One per register, a 2-bit word with the names of
//!   [`crate::machine`]: 0 live, 1 parked at the peak (`PARK`), 2 parked
//!   NullZero (`PARKZ`). The spec's flag is a 32-bit word whose values but 0,
//!   1 and 2 fail every check; a 2-bit flag of 3 fails every check too, so
//!   the 2-bit flags are the spec's flags of values 0 to 3. A machine whose
//!   flags are all the live literal makes no terms: every check folds.
//! - **The program's memory** ([`Data`]): the words 0 .. `size` (the
//!   backend's `msize`) are an SMT array, so an address may be a term (the
//!   bounds guard's access). Every word at or past `size` is the constant
//!   map of [`crate::pisa`] (the frame, the stack). An access at a term
//!   address `a` is the array's word when `a <ᵤ size`, `TMem` when `a` is
//!   past the physical memory, and [`crate::pisa::Why::Unmodelled`] between
//!   the two: a frame or stack word at an address the encoding does not
//!   know. No claim allows that stop, so a certificate is refuted wherever
//!   a run can reach it (the guard `a ≤ msize` reaches it at `a = msize`).

use crate::machine;
use crate::pisa::{Mach, PisaError, Why};
use crate::pisa_decode::Decoded;
use crate::pisa_step::{Effect, Outcomes};
use crate::pisa_word::{Cond, Val, Words};
use crate::smtlib::{Sort, and, app, eq, ite, lit, not};
use recant_mir::ir::Dir;

/// The program's data memory: the array of its words 0 .. `size`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Data {
    /// The array term (`(Array (_ BitVec 32) (_ BitVec 32))`).
    pub array: String,
    /// The number of words it holds (`msize`).
    pub size: u32,
}

/// The 32 live flags of a machine that parks nothing.
pub fn live() -> Vec<String> {
    vec![machine::live(); 32]
}

/// A machine flag `Bool` as a [`Cond`] (literals folded).
fn cond(t: String) -> Cond {
    match t.as_str() {
        "true" => Cond::K(true),
        "false" => Cond::K(false),
        _ => Cond::S(t),
    }
}

/// The registers instruction `i` names (the spec's `operands`).
pub(crate) fn operands(i: &Decoded) -> Result<Vec<u32>, PisaError> {
    let names: &[&str] = match i.name {
        "IAdd" | "ISub" | "IXor" => &["d", "s"],
        "INeg" | "IAddi" | "IXori" | "IRotl" | "IRotr" | "ISwapbr" => &["d"],
        "IPark" | "IWake" | "IParkz" | "IWakez" | "IBurn" | "IIn" => &["d"],
        "IAndx" | "IOrx" | "IMac" | "ISltux" => &["d", "a", "b"],
        "ISllx" | "ISrlx" | "IExch" | "IMxor" => &["d", "a"],
        "ISwap" => &["a", "b"],
        "ICswap" => &["c", "a", "b"],
        "IBnz" | "ICbnz" | "IBgtz" | "ICbgtz" | "IOut" => &["s"],
        _ => &[],
    };
    names
        .iter()
        .map(|n| i.field(n).map_err(PisaError::Spec))
        .collect()
}

/// The operand check of `i` in direction `dir` (`opchk`, `bopchk`): the
/// condition that a register it names is parked, so the step stops with
/// `TPark`. `WAKE` and `WAKEZ` (backward, `PARK` and `PARKZ`) name a
/// parked register and are not checked here.
pub(crate) fn parked_operand(m: &Mach, i: &Decoded, dir: Dir) -> Result<Cond, PisaError> {
    let wakes = match dir {
        Dir::Forward => matches!(i.name, "IWake" | "IWakez"),
        Dir::Backward => matches!(i.name, "IPark" | "IParkz"),
    };
    if wakes {
        return Ok(Cond::K(false));
    }
    let ps: Vec<String> = operands(i)?
        .into_iter()
        .map(|r| machine::parked(&m.park[r as usize]))
        .collect();
    Ok(cond(machine::any(&ps)))
}

/// `a ∧ b`, folded.
fn conj(a: &Cond, b: &Cond) -> Cond {
    match (a, b) {
        (Cond::K(false), _) | (_, Cond::K(false)) => Cond::K(false),
        (Cond::K(true), k) | (k, Cond::K(true)) => k.clone(),
        (Cond::S(x), Cond::S(y)) => Cond::S(and(&[x.clone(), y.clone()])),
    }
}

/// `outcomes` under the condition `c` too (each outcome's condition and
/// `c`; an outcome under a false condition is left out).
pub(crate) fn under(c: &Cond, outcomes: Outcomes) -> Outcomes {
    outcomes
        .into_iter()
        .map(|(k, e)| (conj(c, &k), e))
        .filter(|(k, _)| *k != Cond::K(false))
        .collect()
}

/// A chain of checks, each a condition under which the step stops with its
/// reason, in order, then `run`.
fn checks(list: Vec<(Cond, Why)>, run: Mach) -> Outcomes {
    let mut out = Vec::new();
    let mut pass = Cond::K(true);
    for (c, why) in list {
        out.extend(under(&pass, vec![(c.clone(), Effect::Stop(why))]));
        pass = conj(&pass, &c.not());
    }
    out.extend(under(&pass, vec![(Cond::K(true), Effect::Run(run))]));
    out
}

/// The outcomes of a park instruction or `BURN` (after its operand check),
/// forward or backward, or `None` for any other instruction.
pub(crate) fn step(m: &Mach, i: &Decoded, dir: Dir) -> Result<Option<Outcomes>, PisaError> {
    let flag = |z: Option<bool>| machine::flag(z);
    let set = |d: u32, f: String| {
        let mut out = m.clone();
        out.park[d as usize] = f;
        out
    };
    let (park, wake, burn) = match (i.name, dir) {
        ("IPark", Dir::Forward) | ("IWake", Dir::Backward) => (Some(false), None, false),
        ("IParkz", Dir::Forward) | ("IWakez", Dir::Backward) => (Some(true), None, false),
        ("IWake", Dir::Forward) | ("IPark", Dir::Backward) => (None, Some(false), false),
        ("IWakez", Dir::Forward) | ("IParkz", Dir::Backward) => (None, Some(true), false),
        ("IBurn", Dir::Forward) => (None, None, true),
        ("IBurn", Dir::Backward) => {
            return Ok(Some(vec![(Cond::K(true), Effect::Stop(Why::THorizon))]));
        }
        _ => return Ok(None),
    };
    let d = i.field("d").map_err(PisaError::Spec)?;
    // brz, then dst
    let mut list = vec![
        (Cond::K(m.br != 0), Why::TCome),
        (Cond::K(d == 0), Why::TZero),
    ];
    let zero = |v: &Val| match v {
        Val::C(x) => Cond::K(*x == 0),
        Val::T(t) => Cond::S(eq(t, &lit(32, 0))),
    };
    let nonzero = zero(&m.reg(d)).not();
    let run = match (park, wake, burn) {
        (Some(z), _, _) => {
            if z {
                list.push((nonzero, Why::TNull));
            }
            set(d, flag(Some(z)))
        }
        (_, Some(z), _) => {
            let want = flag(Some(z));
            list.push((
                cond(machine::not_flag(&m.park[d as usize], &want)),
                Why::TPark,
            ));
            if z {
                list.push((nonzero, Why::TNull));
            }
            set(d, machine::live())
        }
        _ => {
            let mut out = m.clone();
            out.regs[d as usize] = Val::C(0);
            out
        }
    };
    Ok(Some(checks(list, run)))
}

/// Read and write the program's memory at the term address `a` (in it):
/// the word there, and the machine with `put` written there when given.
pub(crate) fn access(w: &mut Words, m: &mut Mach, a: &Val, put: Option<&Val>) -> Val {
    let data = m
        .data
        .as_mut()
        .expect("an access to the program's memory needs it");
    let word = Val::T(w.s.define(
        "dw",
        Sort::Bv(32),
        &app("select", &[&data.array, &a.term()]),
    ));
    if let Some(v) = put {
        data.array = w.s.define(
            "dm",
            Sort::Mem,
            &app("store", &[&data.array, &a.term(), &v.term()]),
        );
    }
    word
}

/// The conditions on the address `a` of an access to the program's memory
/// `data` in a physical memory of `mem` words: in the array, past the
/// physical memory (`TMem`), between them ([`Why::Unmodelled`]).
pub(crate) fn places(a: &Val, data: &Data, mem: usize) -> [Cond; 3] {
    let lt = |n: u64| match a {
        Val::C(x) => Cond::K(u64::from(*x) < n),
        Val::T(t) => Cond::S(app("bvult", &[t, &lit(32, n)])),
    };
    let (inside, phys) = (lt(u64::from(data.size)), lt(mem as u64));
    let between = match (&inside, &phys) {
        (Cond::K(true), _) | (_, Cond::K(false)) => Cond::K(false),
        (Cond::K(false), p) => p.clone(),
        (i, Cond::K(true)) => i.not(),
        (Cond::S(i), Cond::S(p)) => Cond::S(and(&[not(i), p.clone()])),
    };
    [inside, phys.not(), between]
}

/// Two paths' flags joined on the first one's guard `g`.
pub(crate) fn merge_flags(g: &str, a: &[String], b: &[String]) -> Vec<String> {
    a.iter()
        .zip(b)
        .map(|(x, y)| match x == y {
            true => x.clone(),
            false => ite(g, x, y),
        })
        .collect()
}

/// Two paths' program memories joined on the first one's guard `g`.
pub(crate) fn merge_data(
    w: &mut Words,
    g: &str,
    a: &Option<Data>,
    b: &Option<Data>,
) -> Option<Data> {
    match (a, b) {
        (Some(x), Some(y)) if x.array != y.array => Some(Data {
            array: w.s.define("dm", Sort::Mem, &ite(g, &x.array, &y.array)),
            size: x.size,
        }),
        _ => a.clone(),
    }
}
