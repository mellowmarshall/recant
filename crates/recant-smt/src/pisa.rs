//! The QF_BV encoding of PISA-T v0.1 runs (`spec/isa`), for the code the
//! backend emits from loop-free R-MIR. It shares no code with `recant-emu`
//! or `recant-backend`: the program words are decoded with the encoding
//! read from `spec/isa/isa.bend` ([`crate::pisa_decode`]), and each
//! instruction's meaning is read from the spec ([`crate::pisa_step`]).
//!
//! **Runs as paths.** A run is a set of paths, each a machine under a guard
//! (the condition on the start under which the run takes it). The PC and
//! BR of a path are known numbers; the registers and data words are
//! constants or terms. A branch on a term splits a path in two; a path
//! that stops ([`Why`]) is kept with its guard and the machine before the
//! stopping step. Two paths at the same PC with the same BR and the same
//! calls in progress are joined into one, their words merged with `ite`
//! on the first one's guard: so an `if` costs two paths up to its join,
//! not a doubling of the rest of the run.
//!
//! **Order.** The path whose next instruction is earliest runs first, so
//! the arms of a branch reach their join before either goes on. Earliest is
//! the order of the call sites in progress, then the PC (the highest PC
//! first, backward). A `SWAPBR` that jumps to the site of the innermost
//! call in progress returns from it; any other jumping `SWAPBR` is a call
//! from its own index (`spec/isa/README.md`, R-CALL). This order only
//! decides which paths meet; the encoding is exact whichever way they do.
//!
//! **The data memory** (the stack, and the frame of a backend that
//! spills) is a map from constant addresses to words, every address not in
//! it holding 0 (the start machine's map holds the frame's variable words).
//! It is exact, not a bound: the backend's stack pointer r30 starts at 0
//! and changes only by `ADDI` immediates, and the address register of its
//! spill moves, r29, is 0 at the start of each statement and changes only
//! by `XORI` immediates in a statement that spills, so every address is a
//! constant, checked against the memory size (`TMem`) as the spec
//! does; a run that would read or write a data address depending on the
//! start store is refused. The park flags
//! are 0 and stay 0 (no modelled instruction changes them), and the 32
//! registers all exist, so `TReg` and `TPark` cannot happen.
//!
//! **Bounded.** A run that takes more than [`MAX_STEPS`] instruction steps
//! over all its paths, or holds more than [`MAX_PATHS`] paths at once, is
//! refused: loop-free code ends well within both.

use crate::pisa_decode::{Decoded, decode};
use crate::pisa_step::{Effect, exec};
use crate::pisa_word::{Cond, Val, Words};
use crate::smtlib::{and, or};
use recant_mir::ir::Dir;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt;

/// The most instruction steps of one encoded run, over all its paths.
pub const MAX_STEPS: usize = 2_000_000;
/// The most paths of one run at once.
pub const MAX_PATHS: usize = 256;

/// A machine image: the program words and the data memory's size (its
/// words start at 0).
#[derive(Clone, Copy, Debug)]
pub struct Image<'a> {
    /// The program words.
    pub prog: &'a [u32],
    /// The data memory's size in words.
    pub mem: usize,
}

/// The machine of one path: PC and BR known, registers and data words as
/// [`Val`]s, and the call sites in progress (for the order only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mach {
    /// The PC.
    pub pc: u32,
    /// BR.
    pub br: u32,
    /// r0..r31 (r0 reads 0 whatever it holds).
    pub regs: Vec<Val>,
    /// The data words that may differ from the start's (the rest are 0).
    pub mem: BTreeMap<u32, Val>,
    /// The call sites in progress, outermost first.
    pub calls: Vec<u32>,
}

impl Mach {
    /// A machine at `pc` with BR 0, these 32 registers, and data memory 0.
    pub fn new(pc: u32, regs: Vec<Val>) -> Mach {
        Mach {
            pc,
            br: 0,
            regs,
            mem: BTreeMap::new(),
            calls: Vec::new(),
        }
    }

    /// The word in register `r` (r0 reads 0).
    pub fn reg(&self, r: u32) -> Val {
        match r {
            0 => Val::C(0),
            _ => self.regs[r as usize].clone(),
        }
    }

    /// The data word at `a`.
    pub fn word(&self, a: u32) -> Val {
        self.mem.get(&a).cloned().unwrap_or(Val::C(0))
    }

    /// The index of the next instruction (forward the PC, backward
    /// PC − Δ(BR)).
    pub fn next(&self, dir: Dir) -> u32 {
        let delta = if self.br == 0 { 1 } else { self.br };
        match dir {
            Dir::Forward => self.pc,
            Dir::Backward => self.pc.wrapping_sub(delta),
        }
    }
}

/// Why a path stopped: the spec's `type Why` (those this encoding can
/// reach).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// `HALT`.
    THalt,
    /// The PC is past the program.
    TPc,
    /// Not an instruction.
    TDecode,
    /// Operands that must differ do not.
    TAlias,
    /// A write target is r0.
    TZero,
    /// A data address past the memory.
    TMem,
    /// BR is wrong for the instruction.
    TCome,
}

impl Why {
    /// Every reason, in the order of `type Why`; [`Why::code`] is the index.
    pub const ALL: [Why; 7] = [
        Why::THalt,
        Why::TPc,
        Why::TDecode,
        Why::TAlias,
        Why::TZero,
        Why::TMem,
        Why::TCome,
    ];

    /// The spec's name (`THalt`, ...).
    pub fn name(self) -> String {
        format!("{self:?}")
    }

    /// The index in [`Why::ALL`].
    pub fn code(self) -> u32 {
        Why::ALL.iter().position(|w| *w == self).unwrap_or(0) as u32
    }
}

/// A path that stopped.
#[derive(Clone, Debug)]
pub struct Stop {
    /// Its guard, a `Bool` term.
    pub guard: String,
    /// Why it stopped.
    pub why: Why,
    /// The instruction it stopped at (`IIllegal` when the PC is past the
    /// program).
    pub instr: Decoded,
    /// The machine before the stopping step.
    pub m: Mach,
}

/// Why a run is not encoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PisaError {
    /// The run reaches something this encoding does not model.
    Unsupported {
        /// The instruction index.
        at: u32,
        /// What.
        what: String,
    },
    /// The run takes more than [`MAX_STEPS`] steps or [`MAX_PATHS`] paths.
    TooLong {
        /// What overflowed.
        what: String,
    },
    /// The spec's encoding cannot be read.
    Spec(String),
}

impl fmt::Display for PisaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PisaError::Unsupported { at, what } => write!(f, "at index {at}: {what}"),
            PisaError::TooLong { what } => write!(f, "the run is too long to encode: {what}"),
            PisaError::Spec(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for PisaError {}

/// A path: a guard and a machine.
#[derive(Clone, Debug)]
struct Path {
    guard: String,
    m: Mach,
}

/// Is `a` (call sites, then next index) earlier in the run than `b`?
fn earlier(a: &[u32], b: &[u32], dir: Dir) -> bool {
    for (x, y) in a.iter().zip(b) {
        match (x.cmp(y), dir) {
            (Ordering::Equal, _) => {}
            (o, Dir::Forward) => return o == Ordering::Less,
            (o, Dir::Backward) => return o == Ordering::Greater,
        }
    }
    a.len() < b.len()
}

fn position(m: &Mach, dir: Dir) -> Vec<u32> {
    let mut p = m.calls.clone();
    p.push(m.next(dir));
    p
}

/// Can `a` and `b` be joined: the same PC, BR and calls, and no constant
/// word that differs (the control words stay constants).
fn joinable(a: &Mach, b: &Mach) -> bool {
    let differ = |x: &Val, y: &Val| matches!((x, y), (Val::C(p), Val::C(q)) if p != q);
    a.pc == b.pc
        && a.br == b.br
        && a.calls == b.calls
        && !a.regs.iter().zip(&b.regs).any(|(x, y)| differ(x, y))
        && !a
            .mem
            .keys()
            .chain(b.mem.keys())
            .any(|k| differ(&a.word(*k), &b.word(*k)))
}

fn join(w: &mut Words, a: Path, b: Path) -> Path {
    let regs =
        a.m.regs
            .iter()
            .zip(&b.m.regs)
            .map(|(x, y)| w.merge(&a.guard, x, y))
            .collect();
    let keys: Vec<u32> = a.m.mem.keys().chain(b.m.mem.keys()).copied().collect();
    let mem = keys
        .into_iter()
        .map(|k| (k, w.merge(&a.guard, &a.m.word(k), &b.m.word(k))))
        .collect();
    let guard = w.guard(&Cond::S(or(&[a.guard, b.guard]))).term();
    Path {
        guard,
        m: Mach { regs, mem, ..a.m },
    }
}

/// Encode the run of `img` in direction `dir` from each start (a guard and
/// a machine); gives every path that stops.
pub fn run(
    w: &mut Words,
    img: Image,
    dir: Dir,
    starts: Vec<(String, Mach)>,
) -> Result<Vec<Stop>, PisaError> {
    let mut paths: Vec<Path> = Vec::new();
    let mut stops = Vec::new();
    let mut steps = 0;
    if let Some((_, m)) = starts.iter().find(|(_, m)| m.regs.len() != 32) {
        return Err(PisaError::Unsupported {
            at: m.pc,
            what: format!("a machine with {} registers, not 32", m.regs.len()),
        });
    }
    for (guard, m) in starts {
        add(w, &mut paths, Path { guard, m });
    }
    while !paths.is_empty() {
        steps += 1;
        if steps > MAX_STEPS || paths.len() > MAX_PATHS {
            return Err(PisaError::TooLong {
                what: format!("{steps} steps, {} paths at once", paths.len()),
            });
        }
        let first = (0..paths.len())
            .reduce(|i, j| {
                match earlier(
                    &position(&paths[j].m, dir),
                    &position(&paths[i].m, dir),
                    dir,
                ) {
                    true => j,
                    false => i,
                }
            })
            .unwrap_or(0);
        let p = paths.swap_remove(first);
        let at = p.m.next(dir);
        let Some(word) = img.prog.get(at as usize) else {
            stops.push(Stop {
                guard: p.guard,
                why: Why::TPc,
                instr: Decoded {
                    name: "IIllegal",
                    fields: Vec::new(),
                },
                m: p.m,
            });
            continue;
        };
        let i = decode(*word).map_err(PisaError::Spec)?;
        // the machine at the instruction; a stop gives back the PC before
        let before = p.m.pc;
        let mut here = p.m;
        here.pc = at;
        for (c, e) in exec(w, &here, &i, dir, img.mem)? {
            let guard = match c {
                Cond::K(false) => continue,
                Cond::K(true) => p.guard.clone(),
                Cond::S(t) => w.guard(&Cond::S(and(&[p.guard.clone(), t]))).term(),
            };
            match e {
                Effect::Stop(why) => stops.push(Stop {
                    guard,
                    why,
                    instr: i.clone(),
                    m: Mach {
                        pc: before,
                        ..here.clone()
                    },
                }),
                Effect::Run(mut m) => {
                    if i.name == "ISwapbr" && m.br != 0 {
                        let to = match dir {
                            Dir::Forward => at.wrapping_add(m.br),
                            Dir::Backward => at.wrapping_sub(m.br),
                        };
                        match m.calls.last() == Some(&to) {
                            true => drop(m.calls.pop()),
                            false => m.calls.push(at),
                        }
                    }
                    if dir == Dir::Forward {
                        m.pc = at.wrapping_add(if m.br == 0 { 1 } else { m.br });
                    }
                    add(w, &mut paths, Path { guard, m });
                }
            }
        }
    }
    Ok(stops)
}

/// Add `p` to the paths, joined with one it can join.
fn add(w: &mut Words, paths: &mut Vec<Path>, p: Path) {
    match paths.iter().position(|q| joinable(&q.m, &p.m)) {
        Some(k) => {
            let q = paths.swap_remove(k);
            paths.push(join(w, q, p));
        }
        None => paths.push(p),
    }
}

/// The machine of a set of stopped paths, as terms: each word is the one of
/// the path whose guard holds (they exclude each other), the last path's
/// where none does.
#[derive(Clone, Debug)]
pub struct Merged {
    /// The `Bool` that one of the paths is taken.
    pub any: String,
    /// The PC.
    pub pc: String,
    /// BR.
    pub br: String,
    /// The reason, as its [`Why::code`] in 8 bits.
    pub why: String,
    /// r0..r31.
    pub regs: Vec<String>,
    /// Every data word any path changed, by address.
    pub mem: BTreeMap<u32, String>,
}

/// Merge `stops` (at least one) into one machine.
pub fn merged(w: &mut Words, stops: &[&Stop]) -> Merged {
    let pick = |w: &mut Words, f: &dyn Fn(&Stop) -> Val| {
        let mut it = stops.iter().rev();
        let mut acc = it.next().map_or(Val::C(0), |s| f(s));
        for s in it {
            acc = w.merge(&s.guard, &f(s), &acc);
        }
        acc.term()
    };
    let byte = |v: u32| crate::smtlib::lit(8, u64::from(v));
    let mut why = stops.last().map_or(byte(0), |s| byte(s.why.code()));
    for s in stops.iter().rev().skip(1) {
        why = crate::smtlib::ite(&s.guard, &byte(s.why.code()), &why);
    }
    let regs = (0..32u32)
        .map(|r| pick(w, &|s: &Stop| s.m.reg(r)))
        .collect();
    let keys: Vec<u32> = stops.iter().flat_map(|s| s.m.mem.keys().copied()).collect();
    let mem = keys
        .into_iter()
        .map(|k| (k, pick(w, &|s: &Stop| s.m.word(k))))
        .collect();
    Merged {
        any: w
            .guard(&Cond::S(or(&stops
                .iter()
                .map(|s| s.guard.clone())
                .collect::<Vec<_>>())))
            .term(),
        pc: pick(w, &|s: &Stop| Val::C(s.m.pc)),
        br: pick(w, &|s: &Stop| Val::C(s.m.br)),
        why,
        regs,
        mem,
    }
}
