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
//! and changes only by `ADDI` immediates, and in a spilled layout the
//! address register of its spill moves, r29, starts at 0 and changes only
//! by `XORI` immediates, so every address is a constant, checked against the memory size (`TMem`) as the spec
//! does; a run that would read or write a data address depending on the
//! start store is refused. The park flags
//! are 0 and stay 0 (no modelled instruction changes them), and the 32
//! registers all exist, so `TReg` and `TPark` cannot happen.
//!
//! **Bounded.** A run that takes more than [`MAX_STEPS`] instruction steps
//! over all its paths, holds more than [`MAX_PATHS`] paths at once that
//! have stepped (a start not yet reached is not counted), or
//! grows the query past [`MAX_QUERY_BYTES`], is refused: loop-free code
//! ends well within all three.

use crate::pisa_decode::{Decoded, decode};
use crate::pisa_hook::{At, Ends, Hook, Replaced, Whole};
use crate::pisa_stack::Stack;
use crate::pisa_state::{self, Data};
use crate::pisa_step::{Effect, exec};
use crate::pisa_word::{Cond, Free, Val, Words};
use crate::smtlib::{MAX_QUERY_BYTES, and, or};
use recant_mir::ir::Dir;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt;

/// The most instruction steps of one encoded run, over all its paths. The
/// encoder holds a few KB per step, so this bounds its memory too: a run
/// with a loop (an unrolled loop's marks, #156) is refused here, not
/// encoded until the memory runs out.
pub const MAX_STEPS: usize = 120_000;
/// The most paths of one run at once that have stepped.
pub const MAX_PATHS: usize = 256;

/// A machine image: the program words, the data memory's size (its words
/// start at 0) and the fields whose bits are a free term ([`Free`]).
#[derive(Clone, Copy, Debug)]
pub struct Image<'a> {
    /// The program words.
    pub prog: &'a [u32],
    /// The data memory's size in words.
    pub mem: usize,
    /// The free fields.
    pub free: &'a [Free],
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
    /// The stack above a free base, when r30 is relative to it.
    pub stack: Option<Stack>,
    /// The park flag of each register ([`crate::pisa_state`]).
    pub park: Vec<String>,
    /// The program's data memory, when it has one ([`Data`]).
    pub data: Option<Data>,
}

impl Mach {
    /// A machine at `pc` with BR 0, these 32 registers, every flag live,
    /// and data memory 0.
    pub fn new(pc: u32, regs: Vec<Val>) -> Mach {
        Mach {
            pc,
            br: 0,
            regs,
            mem: BTreeMap::new(),
            calls: Vec::new(),
            stack: None,
            park: pisa_state::live(),
            data: None,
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

    /// Is the constant address `a` a word of the program's memory?
    pub fn in_data(&self, a: u32) -> bool {
        self.data.as_ref().is_some_and(|d| a < d.size)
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
    /// A register named that does not exist (never: 32 exist).
    TReg,
    /// A register named is parked, or a wake finds the wrong flag.
    TPark,
    /// `PARKZ` or `WAKEZ` of a nonzero word.
    TNull,
    /// A backward step onto a horizon (`BURN`).
    THorizon,
    /// Not the spec's: an access at a term address past the program's
    /// memory but inside the physical one (a frame or stack word the
    /// encoding does not know, [`crate::pisa_state`]), or a `SWAPBR` of a
    /// word that is a term (a jump the encoding does not follow). The `backend`
    /// claims (both directions) allow no such stop; `backend-back`, which
    /// runs back from every forward stop, can still prove from one, so it
    /// relies on `backend` to exclude it.
    Unmodelled,
}

impl Why {
    /// Every reason; [`Why::code`] is the index. The first seven are the
    /// ones the encoding had before park flags (#332), in the order of
    /// `type Why`, so their codes, and the queries that print them, stay
    /// as they were; the park and horizon reasons follow in the spec's
    /// order (`TIn` is never reached), then [`Why::Unmodelled`].
    pub const ALL: [Why; 12] = [
        Why::THalt,
        Why::TPc,
        Why::TDecode,
        Why::TAlias,
        Why::TZero,
        Why::TMem,
        Why::TCome,
        Why::TReg,
        Why::TPark,
        Why::TNull,
        Why::THorizon,
        Why::Unmodelled,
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

/// A path: a guard and a machine, and whether it has not stepped yet.
#[derive(Clone, Debug)]
struct Path {
    guard: String,
    fresh: bool,
    m: Mach,
}

/// Reverse-postorder ranks of `prog`'s static control-flow graph: in an
/// acyclic diamond whose deferred arm was emitted out-of-line (#692), both
/// arms get ranks strictly between the fork and the join, so forward
/// (smallest rank) and backward (largest rank) execution merge diamond paths
/// at the join/fork before continuing.
///
/// Decoded via `crate::pisa_decode::decode` (from `spec/isa/isa.bend`).
/// No fall-through edge is added into an `ICbra` (which always traps with
/// `TCome` when `BR == 0`), avoiding a false edge from a procedure's exit
/// `SWAPBR` into an adjacent out-of-line arm. Conditional branches push
/// `[next, jump]` onto the LIFO stack so the taken arm is explored first.
pub(crate) fn topo_ranks(prog: &[u32]) -> Vec<u32> {
    let n = prog.len();
    let decoded: Vec<Option<Decoded>> = prog.iter().map(|&w| decode(w).ok()).collect();
    let succ = |pc: usize| -> [Option<usize>; 2] {
        // Fall-through cannot legally enter an unconditional `CBRA` (`BR == 0` traps `TCome`).
        let next = (pc + 1 < n && decoded[pc + 1].as_ref().is_none_or(|d| d.name != "ICbra"))
            .then_some(pc + 1);
        let jump = |off: i32| {
            let t = pc.wrapping_add_signed(off as isize);
            (t < n).then_some(t)
        };
        let sext16 = |bits: u32| (bits as i16) as i32;
        let sext26 = |bits: u32| ((bits << 6) as i32) >> 6;
        let Some(d) = &decoded[pc] else {
            return [None, None];
        };
        match d.name {
            "IHalt" | "IIllegal" => [None, None],
            "IBra" => [d.field("off").ok().and_then(|o| jump(sext26(o))), None],
            "IBnz" | "IBgtz" => [next, d.field("off").ok().and_then(|o| jump(sext16(o)))],
            _ => [next, None],
        }
    };
    let mut state = vec![0u8; n];
    let mut post = Vec::with_capacity(n);
    let mut stack: Vec<(usize, bool)> = Vec::new();
    for root in 0..n {
        if state[root] != 0 {
            continue;
        }
        stack.push((root, false));
        while let Some((u, done)) = stack.pop() {
            if done {
                post.push(u);
                continue;
            }
            if state[u] != 0 {
                continue;
            }
            state[u] = 1;
            stack.push((u, true));
            for s in succ(u).into_iter().flatten() {
                if state[s] == 0 {
                    stack.push((s, false));
                }
            }
        }
    }
    let mut ranks = vec![0u32; n];
    for (r, &pc) in post.iter().rev().enumerate() {
        ranks[pc] = r as u32;
    }
    ranks
}

/// Is `a` (call sites, then next index, by topological rank) earlier in the
/// run than `b`?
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

fn position(m: &Mach, dir: Dir, ranks: &[u32]) -> Vec<u32> {
    let rank = |pc: u32| ranks.get(pc as usize).copied().unwrap_or(pc);
    let mut p: Vec<u32> = m.calls.iter().map(|&c| rank(c)).collect();
    p.push(rank(m.next(dir)));
    p
}

/// Can `a` and `b` be joined: the same PC, BR and calls, and no constant
/// word that differs (the control words stay constants).
fn joinable(a: &Mach, b: &Mach) -> bool {
    let differ = |x: &Val, y: &Val| matches!((x, y), (Val::C(p), Val::C(q)) if p != q);
    let words = |x: &BTreeMap<u32, Val>, y: &BTreeMap<u32, Val>| {
        let at = |m: &BTreeMap<u32, Val>, k| m.get(k).cloned().unwrap_or(Val::C(0));
        !x.keys()
            .chain(y.keys())
            .any(|k| differ(&at(x, k), &at(y, k)))
    };
    let stacks = match (&a.stack, &b.stack) {
        (None, None) => true,
        (Some(x), Some(y)) => {
            (&x.base, x.reg, x.frame) == (&y.base, y.reg, y.frame) && words(&x.words, &y.words)
        }
        _ => false,
    };
    a.pc == b.pc
        && a.br == b.br
        && a.calls == b.calls
        && stacks
        && !a.regs.iter().zip(&b.regs).any(|(x, y)| differ(x, y))
        && words(&a.mem, &b.mem)
}

/// The words of two maps merged on `g` (`a`'s where it holds).
fn merge_words(
    w: &mut Words,
    g: &str,
    a: &BTreeMap<u32, Val>,
    b: &BTreeMap<u32, Val>,
) -> BTreeMap<u32, Val> {
    let at = |m: &BTreeMap<u32, Val>, k| m.get(&k).cloned().unwrap_or(Val::C(0));
    let keys: Vec<u32> = a.keys().chain(b.keys()).copied().collect();
    keys.into_iter()
        .map(|k| (k, w.merge(g, &at(a, k), &at(b, k))))
        .collect()
}

fn join(w: &mut Words, a: Path, b: Path) -> Path {
    let regs =
        a.m.regs
            .iter()
            .zip(&b.m.regs)
            .map(|(x, y)| w.merge(&a.guard, x, y))
            .collect();
    let mem = merge_words(w, &a.guard, &a.m.mem, &b.m.mem);
    let stack = match (&a.m.stack, &b.m.stack) {
        (Some(x), Some(y)) => Some(Stack {
            words: merge_words(w, &a.guard, &x.words, &y.words),
            ..x.clone()
        }),
        _ => None,
    };
    let park = pisa_state::merge_flags(&a.guard, &a.m.park, &b.m.park);
    let data = pisa_state::merge_data(w, &a.guard, &a.m.data, &b.m.data);
    let guard = w.guard(&Cond::S(or(&[a.guard, b.guard]))).term();
    Path {
        guard,
        fresh: a.fresh && b.fresh,
        m: Mach {
            regs,
            mem,
            stack,
            park,
            data,
            ..a.m
        },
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
    Ok(run_ends(w, img, dir, starts)?.stops)
}

/// [`run`] returning the full [`Ends`] (stops and top-level branch guards).
pub(crate) fn run_ends(
    w: &mut Words,
    img: Image,
    dir: Dir,
    starts: Vec<(String, Mach)>,
) -> Result<Ends, PisaError> {
    run_hooked(w, img, dir, starts, &mut Whole)
}

/// [`run`], with `hook` asked before every step of every path.
pub fn run_hooked(
    w: &mut Words,
    img: Image,
    dir: Dir,
    starts: Vec<(String, Mach)>,
    hook: &mut dyn Hook,
) -> Result<Ends, PisaError> {
    let ranks = topo_ranks(img.prog);
    run_hooked_ranked(w, img, &ranks, dir, starts, hook)
}

/// [`run_hooked`] reusing precomputed [`topo_ranks`] for `img.prog`.
pub(crate) fn run_hooked_ranked(
    w: &mut Words,
    img: Image,
    ranks: &[u32],
    dir: Dir,
    starts: Vec<(String, Mach)>,
    hook: &mut dyn Hook,
) -> Result<Ends, PisaError> {
    let mut paths: Vec<Path> = Vec::new();
    let mut ends = Ends::default();
    let mut steps = 0;
    if let Some((_, m)) = starts.iter().find(|(_, m)| m.regs.len() != 32) {
        return Err(PisaError::Unsupported {
            at: m.pc,
            what: format!("a machine with {} registers, not 32", m.regs.len()),
        });
    }
    for (guard, m) in starts {
        let fresh = true;
        add(w, &mut paths, Path { guard, fresh, m });
    }
    while !paths.is_empty() {
        steps += 1;
        let bytes = w.s.text().len();
        // a start that has not stepped yet holds no path's work: a run
        // from many starts (a backward segment from each stop of a long
        // arm, #396) merges them as it reaches them
        let live = paths.iter().filter(|p| !p.fresh).count();
        if steps > MAX_STEPS || live > MAX_PATHS || bytes > MAX_QUERY_BYTES {
            return Err(PisaError::TooLong {
                what: format!("{steps} steps, {live} paths at once, {bytes} bytes"),
            });
        }
        let first = (0..paths.len())
            .reduce(|i, j| {
                match earlier(
                    &position(&paths[j].m, dir, ranks),
                    &position(&paths[i].m, dir, ranks),
                    dir,
                ) {
                    true => j,
                    false => i,
                }
            })
            .unwrap_or(0);
        let p = paths.swap_remove(first);
        let at = p.m.next(dir);
        // the machine at the instruction (moved, not copied: a step's
        // machine is large); `before` gives back the PC it had
        let (guard, fresh, before) = (p.guard, p.fresh, p.m.pc);
        let mut here = p.m;
        here.pc = at;
        let back = |m: Mach| Mach { pc: before, ..m };
        let (action, here) = hook.at_owned(w, &guard, here, fresh)?;
        let guard = match action {
            At::Step => guard,
            At::Cut => {
                let here = here.expect("At::Cut must return machine");
                ends.cuts.push(Stop {
                    guard,
                    why: Why::TPc,
                    instr: Decoded {
                        name: "IIllegal",
                        fields: Vec::new(),
                    },
                    m: back(here),
                });
                continue;
            }
            At::Replace(outcomes) => {
                // the case that runs by the encoding, if any (below)
                let mut words = None;
                for (c, r) in outcomes {
                    let Some(guard) = within(w, &guard, c) else {
                        continue;
                    };
                    match r {
                        Replaced::Run(m) => add(
                            w,
                            &mut paths,
                            Path {
                                guard,
                                fresh: false,
                                m,
                            },
                        ),
                        Replaced::Note(n) => ends.notes.push((guard, n)),
                        Replaced::Stop(why, m) => ends.stopped(img, dir, guard, why, m)?,
                        Replaced::Words if words.is_none() => words = Some(guard),
                        Replaced::Words => {
                            return Err(PisaError::Unsupported {
                                at,
                                what: "a replaced step with two cases by the encoding".to_string(),
                            });
                        }
                    }
                }
                match words {
                    Some(g) => g,
                    None => continue,
                }
            }
        };
        let here = here.expect("step must return machine");
        let stops = &mut ends.stops;
        let Some(word) = img.prog.get(at as usize) else {
            stops.push(Stop {
                guard,
                why: Why::TPc,
                instr: Decoded {
                    name: "IIllegal",
                    fields: Vec::new(),
                },
                m: back(here),
            });
            continue;
        };
        let i = decode(*word).map_err(PisaError::Spec)?;
        // a stop gives back the PC before
        let (outcomes, pre) = exec(w, here, &i, dir, img)?;
        let splits = guard == "true"
            && outcomes
                .iter()
                .filter(|(c, e)| matches!(c, Cond::S(_)) && matches!(e, Effect::Run(_)))
                .count()
                >= 2;
        let mut noted = false;
        for (c, e) in outcomes {
            let Some(guard) = within(w, &guard, c) else {
                continue;
            };
            match e {
                Effect::Stop(why) => stops.push(Stop {
                    guard,
                    why,
                    instr: i.clone(),
                    m: back(pre.clone().expect("a stop keeps the machine before it")),
                }),
                Effect::Run(mut m) => {
                    if splits && !noted {
                        ends.branches.push(guard.clone());
                        noted = true;
                    }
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
                    add(
                        w,
                        &mut paths,
                        Path {
                            guard,
                            fresh: false,
                            m,
                        },
                    );
                }
            }
        }
    }
    Ok(ends)
}

/// The guard of an outcome under condition `c` of a path with `guard`
/// (none when `c` is false).
fn within(w: &mut Words, guard: &str, c: Cond) -> Option<String> {
    match c {
        Cond::K(false) => None,
        Cond::K(true) => Some(guard.to_string()),
        Cond::S(t) => Some(w.guard(&Cond::S(and(&[guard.to_string(), t]))).term()),
    }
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
