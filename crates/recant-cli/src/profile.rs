//! `recant profile` (issue #256, for #142's estimates): what one real run
//! of a program does, counted by class at two levels, R-MIR statements and
//! PISA-T instructions, with the uncomputation overhead u, the burn
//! fraction and the backend's ancillas and spills. This doc is the one
//! place the measures are defined; the JSON form is in
//! [`crate::profile_json`].
//!
//! **Two runs, counted by the engines themselves.** The program runs once
//! forward on the R-MIR interpreter (`recant_mir::interp::run_seen`) and
//! once forward, compiled, on the emulator (`Compiled::run_seen` over
//! `recant_emu::step::run_seen`). Each engine shows every step it takes to
//! an observer; the profile only sorts the steps into classes and never
//! steps a program itself. A level's `steps` is the engine's own count,
//! charged to recant-meter (`Unit::Interp`, `Unit::Emu`) and read with
//! `recant_meter::measure`; when the classes do not add up to it, the
//! profile fails as a profile bug (exit 8). The emulator's count includes
//! the step that stops it (`HALT`).
//!
//! **Classes.** Every step is in exactly one:
//! - `forward`: a data operation of the computation. R-MIR: an update or a
//!   swap. PISA-T: an arithmetic, logic or register-exchange instruction.
//! - `uncompute`: a data operation that runs in inverted code (below).
//! - `burn`: R-MIR `burn` and `unburn` (`FlagOp::Burn`, `FlagOp::Unburn`);
//!   PISA-T `BURN`.
//! - `park`: R-MIR `park`, `parkz`, `wake`, `wakez` (`FlagOp::Park`,
//!   `FlagOp::Wake`); PISA-T `PARK`, `WAKE`, `PARKZ`, `WAKEZ`.
//! - `memory`: R-MIR `<=> m[e]` and `^= m[e]` (`Instr::Mem`); PISA-T
//!   `EXCH` and `MXOR` (data-memory accesses, spill moves and the saved
//!   links of calls), `IN_EXCH` and `OUT_COMMIT`, and a write to the
//!   spill address register of a spilled layout (`Layout::addr`),
//!   condition code included: the spill moves are memory wherever they
//!   are.
//! - `control`: R-MIR: a `call` or `uncall`, and each block end (`end`,
//!   `jump`, and the conditional jumps `if` and `loop`). PISA-T: a branch,
//!   a come-from, `SWAPBR` and `HALT`; a write to the stack pointer or the
//!   link register (call linkage, `regs::stack`, `regs::link`); and the
//!   code of a condition, its temporaries included (the backend's head and
//!   tail pieces, `At::Head` and `At::Tail`), except its memory steps.
//!
//! **u, the uncomputation overhead,** is uncompute / forward at each level
//! (none when the run has no forward operation). A data operation is
//! uncompute when it runs
//! - in native code, under an inverted call: its activation, or one that
//!   called it, runs backward in the forward run. That is an `uncall` and
//!   everything the inverse code calls, in either direction. The language
//!   writes inverted code only as `uncall` (spec/lang/README.md,
//!   Inverses), so nothing else counts.
//!   At PISA-T the same rule reads the call stack of the run at the
//!   targets' entry and exit labels (`Target::entry`, `Target::exit`): a
//!   step is uncompute while a `pI_inv` target is on it.
//! - in lifted code (`--lift`), after the copies of the lifter's embedding
//!   (crates/recant-lift/src/embed.rs: the compute half C, the copies
//!   `out_j ^= r_j`, the uncompute half inv(C)): the steps of inv(C). The
//!   last copy is the one update of the last output variable
//!   ([`copy_of`]); at PISA-T it is that statement's code
//!   (`Target::step`). The copies are forward. A program lifted under the
//!   consuming contract (crates/recant-lift/src/consume.rs) is C alone:
//!   no step is uncompute. A lifted program optimized under `--opt`
//!   (`crate::profile_opt`) has no halves: every data step is forward
//!   and u is 0 (that module states why, and what u = 0 means there).
//!
//! **The limit of u.** The rule is structural: it reads where a step runs
//! (inverted code, or past the copy), not whether the run computed the
//! same code forward before. A program that writes its computation as an
//! `uncall` (`procedure main` with only `uncall enc`) counts that
//! computation as uncompute: forward 0, u none (`-`). For such a program
//! u is not the overhead of uncomputation; read the per-operation counts.
//!
//! **The u of #142's model** (E_prog ≈ N·(1 + u)·E_rev + N_burn·E_burn)
//! is the R-MIR u, over data operations ([`MODEL_LEVEL`]). The PISA-T u
//! also counts what the backend adds to a statement, such as the `NEG`
//! pair around an inverted `MAC` (#142, comment 6620056161). Memory and
//! control steps are outside u and outside E_rev at both levels. The
//! output shows both levels and names the model's.
//!
//! So an in-place kernel (`chacha_quarter_round.rc`) has u = 0. The
//! compute-copy-uncompute kernel `dot_product.rc` has, at R-MIR, 4 forward
//! updates (3 `+=` and the copy) and 3 uncompute: u = 0.75; at PISA-T,
//! 3 `MAC` and 1 `XOR` forward and 3 `MAC` and 6 `NEG` uncompute (an
//! inverted `MAC` is `NEG; MAC; NEG`): u = 2.25, and 1 in `MAC` terms
//! (the per-operation counts).
//!
//! **Burn fraction** is burn / (forward + uncompute + burn) at each level.
//! Both R-MIR (`FlagOp::Burn`/`Unburn`) and PISA-T (`BURN`) are counted,
//! so 0 means the run executed no erasure steps.
//!
//! **Stopped runs** (issue #259). A level whose run does not reach its end
//! is stopped, for one [`Stopped`] reason. Its counts are of the steps it
//! ran, and it has no u and no burn fraction: a part of a run is not a
//! measurement of the program. The levels stop separately: the emulator
//! has no fuel, so a loop that stops at R-MIR can finish at PISA-T. A run
//! that ends `unclean` reached its end (a compiler bug, exit 8). With a
//! stopped level the exit is not 0 (`crate::exit::EXITS`). The JSON
//! schema is stated once, in `crate::profile_json`.
//!
//! **Ancillas and spills,** from the backend's layout (`regs::Layout`)
//! and the emulator run: the variables in the frame, the temporary slots
//! of the frame, and the ancilla registers, the most temporary registers
//! the run named at once (the temporaries are a stack from
//! `Layout::first_temp`; in a spilled layout the pool also holds loaded
//! variables). A lifted program also has its store ancillas
//! (`recant_lift::Stats::ancillas`: all are live at the copy, so this is
//! their peak).
//!
//! **Lifted programs** (`--lift FUNC`): FILE is LLVM IR text
//! (`rustc --emit=llvm-ir`) and FUNC a function in it, lifted by
//! `recant_lift::lift`, the lifter's entry. For a scalar function,
//! `--store` gives the function's arguments, one word each
//! (`Lifted::store` cuts each to its width and adds the zero output and
//! ancillas). For a function that touches arrays (`Lifted::memory`),
//! the wrapped module (`recant_lift::wrap::Wrapped`) runs with its data
//! memory (`msize` words, constant global tables populated from
//! `Memory::tables`); `--store` gives the integer arguments, or the
//! integer arguments followed by the non-table parameter array words. With `--opt`, the
//! lifted program is optimized under the lifter's entry contract and
//! proved by the `lift` certificate (`crate::profile_opt` states the
//! pair); every output names the verdict after the function
//! ([`heading`]).

use crate::args::{EnergyOpts, HINT, RunOpts};
use crate::exit::Exit;
use crate::profile_opt::{self, Proof};
use crate::profile_pisa;
use crate::profile_watch::Watch;
use crate::stages::{self, fail};
use recant_mir::interp::{Ran, Seen, State, Stop, run_seen};
use recant_mir::invert::Oriented;
use recant_mir::ir::{Dir, FlagOp, Instr, Link, Module, Region, Value};
use recant_syntax::ast::{Program, Spelled};
use std::collections::BTreeMap;

/// The level whose u #142's model uses (module doc), its JSON name.
pub const MODEL_LEVEL: &str = "rmir";

/// A class of step (module doc, Classes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// A data operation of the computation.
    Forward,
    /// A data operation in the inverse of code the run ran forward.
    Uncompute,
    /// `BURN`.
    Burn,
    /// A park or wake.
    Park,
    /// A data-memory access.
    Memory,
    /// Calls, branches, block ends, linkage and condition code.
    Control,
}

/// Every class with its name, in the order of a [`Level`]'s counts.
pub const CLASSES: [(Class, &str); 6] = [
    (Class::Forward, "forward"),
    (Class::Uncompute, "uncompute"),
    (Class::Burn, "burn"),
    (Class::Park, "park"),
    (Class::Memory, "memory"),
    (Class::Control, "control"),
];

/// Why a level's run did not reach its end (module doc, Stopped runs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stopped {
    /// R-MIR `stop SFuel`: the fuel, or a loop's iteration budget, ran out
    /// (`--fuel`, `--budget`).
    Fuel,
    /// `stop SAssert`: an `if` exit or loop entry assertion is false (on
    /// the emulator, its `TCome`).
    Assert,
    /// R-MIR `stop SCheck`: a run-time check refused the run (R-CHK).
    Check,
    /// The emulator did not stop within `--steps`.
    Limit,
    /// The emulator trapped.
    Trap,
}

impl Stopped {
    /// The reason's name in the table and the JSON.
    pub fn name(self) -> &'static str {
        match self {
            Stopped::Fuel => "fuel",
            Stopped::Assert => "assert",
            Stopped::Check => "check",
            Stopped::Limit => "limit",
            Stopped::Trap => "trap",
        }
    }

    /// The reason of an R-MIR stop.
    pub fn of(s: Stop) -> Stopped {
        match s {
            Stop::Fuel => Stopped::Fuel,
            Stop::Assert => Stopped::Assert,
            Stop::Check => Stopped::Check,
            // the core's trap stops are PISA-T's traps (spec/core/README.md)
            Stop::Mem | Stop::Parked | Stop::Null | Stop::Horizon => Stopped::Trap,
        }
    }
}

/// The counts of one run at one level.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Level {
    /// How the run ended, as `recant run` prints it.
    pub outcome: String,
    /// Why the run did not reach its end; `None` when it did.
    pub stopped: Option<Stopped>,
    /// The engine's own step count (recant-meter).
    pub steps: u64,
    /// The steps of each class, in the order of [`CLASSES`].
    pub classes: [u64; 6],
    /// The steps of each operation (an R-MIR statement kind, a PISA-T
    /// mnemonic), by class.
    pub ops: BTreeMap<String, [u64; 6]>,
}

impl Level {
    /// Count one step of operation `op` in class `c`.
    pub fn add(&mut self, op: &str, c: Class) {
        self.classes[c as usize] += 1;
        self.ops.entry(op.to_string()).or_default()[c as usize] += 1;
    }

    /// The steps of class `c`.
    pub fn get(&self, c: Class) -> u64 {
        self.classes[c as usize]
    }

    /// The steps of every class.
    pub fn total(&self) -> u64 {
        self.classes.iter().sum()
    }

    /// Did the run reach its end?
    pub fn finished(&self) -> bool {
        self.stopped.is_none()
    }

    /// u: uncompute / forward; `None` with no forward operation, or when
    /// the run stopped.
    pub fn u(&self) -> Option<f64> {
        let f = self.get(Class::Forward);
        (f > 0 && self.finished()).then(|| self.get(Class::Uncompute) as f64 / f as f64)
    }

    /// burn / (forward + uncompute + burn), 0 with no data operation;
    /// `None` when the run stopped.
    pub fn burn_fraction(&self) -> Option<f64> {
        let b = self.get(Class::Burn);
        let all = self.get(Class::Forward) + self.get(Class::Uncompute) + b;
        let f = if all == 0 { 0.0 } else { b as f64 / all as f64 };
        self.finished().then_some(f)
    }
}

/// The backend's layout and the ancillas of the run (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ancillas {
    /// Store variables.
    pub vars: usize,
    /// Of those, in the frame (spilled).
    pub spilled_vars: usize,
    /// Temporary slots in the frame.
    pub temp_slots: u32,
    /// The most temporary registers the emulator run named at once.
    pub registers: u32,
    /// A lifted program's store ancillas.
    pub store: Option<usize>,
}

/// A profile.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    /// The file.
    pub file: String,
    /// The lifted function, if any.
    pub lift: Option<String>,
    /// The R-MIR run.
    pub rmir: Level,
    /// The PISA-T run.
    pub pisa: Level,
    /// The layout and ancillas.
    pub ancillas: Ancillas,
    /// Under `--lift --opt`, what became of the optimized program.
    pub opt: Option<Proof>,
}

/// What the text forms name a profile by: its file, the lifted function
/// and, under `--lift --opt`, the verdict's label.
pub fn heading(p: &Profile) -> String {
    match (&p.lift, &p.opt) {
        (Some(f), Some(o)) => format!("{} (lifted {f}; {})", p.file, crate::profile_opt::label(o)),
        (Some(f), None) => format!("{} (lifted {f})", p.file),
        (None, _) => p.file.clone(),
    }
}

/// The lifted embedding's copy: the one copy statement (update, swap,
/// flag, or shadow `MXOR`, excluding wrapper `EXCH` store moves and calls)
/// of the output variable `out` in `main`, as its block, its statement and
/// the value it consumes. Each block's head passes one value per variable,
/// and an update passes its variable from the value it consumes to the one
/// it defines; a lifted program writes the output only in the copy, so any
/// other count is not a lifted embedding.
pub fn copy_of(m: &Module, out: usize) -> Result<(usize, usize, Value), String> {
    let mut found = Vec::new();
    for (k, b) in m.main.blocks.iter().enumerate() {
        let Some(mut cur) = b.head.values().get(out).copied() else {
            continue;
        };
        for (j, i) in b.body.iter().enumerate() {
            if !consumes(Oriented::of(i, Dir::Forward), cur) {
                continue;
            }
            if !matches!(
                i,
                Instr::Call { .. }
                    | Instr::Mem {
                        op: recant_mir::ir::MemOp::Exch,
                        ..
                    }
            ) {
                found.push((k, j, cur));
            }
            cur = match i {
                Instr::Update { dst, .. } | Instr::Mem { dst, .. } | Instr::Flag { dst, .. } => {
                    *dst
                }
                Instr::Swap { dst, src } => [dst.0, dst.1][usize::from(src.1 == cur)],
                Instr::Call { results, .. } => results.get(out).copied().unwrap_or(cur),
            };
        }
    }
    match found[..] {
        [one] => Ok(one),
        _ => Err(format!(
            "{} statements write the output variable; a lifted program has one, the copy",
            found.len()
        )),
    }
}

/// Does `i` consume the value `v`?
fn consumes(i: Oriented<'_>, v: Value) -> bool {
    match i {
        Oriented::Update { src, .. } | Oriented::Mem { src, .. } | Oriented::Flag { src, .. } => {
            src == v
        }
        Oriented::Swap { src, .. } => src.0 == v || src.1 == v,
        Oriented::Call { args, .. } => args.contains(&v),
    }
}

/// The R-MIR name and class of a step; `after` is past a lifted copy.
fn rmir_class(s: &Seen<'_>, after: bool) -> (&'static str, Class) {
    let data = match s.uncalled || after {
        true => Class::Uncompute,
        false => Class::Forward,
    };
    match s.ran {
        Ran::Instr(Oriented::Update { op, .. }) => (op.text(), data),
        Ran::Instr(Oriented::Swap { .. }) => ("swap", data),
        Ran::Instr(Oriented::Mem { op, .. }) => (recant_mir::print::mem_op(op), Class::Memory),
        Ran::Instr(Oriented::Flag { op, .. }) => {
            let class = match op {
                FlagOp::Burn | FlagOp::Unburn => Class::Burn,
                FlagOp::Park { .. } | FlagOp::Wake { .. } => Class::Park,
            };
            (recant_mir::print::flag_op(op), class)
        }
        Ran::Instr(Oriented::Call {
            dir: Dir::Forward, ..
        }) => ("call", Class::Control),
        Ran::Instr(Oriented::Call { .. }) => ("uncall", Class::Control),
        Ran::End(Link::Ends(_)) => ("end", Class::Control),
        Ran::End(Link::Jump(..)) => ("jump", Class::Control),
        Ran::End(Link::Fork(f)) if f.region == Region::If => ("if", Class::Control),
        Ran::End(Link::Fork(_)) => ("loop", Class::Control),
    }
}

/// The program to profile: its module, start store and lifted parts.
struct Input {
    module: Module,
    store: Vec<u32>,
    copy: Option<(usize, usize, Value)>,
    store_ancillas: Option<usize>,
    lifted: Option<Program>,
    opt: Option<Proof>,
}

/// Build an [`Input`] from an already-lifted function `l` of `src`.
fn input_lifted(
    file: &str,
    src: &str,
    func: &str,
    l: &recant_lift::Lifted,
    o: &RunOpts,
    opt: bool,
) -> Result<Input, Exit> {
    let store = lifted_store(l, func, o.store.as_deref())?;
    let (base_module, base_program) = match &l.memory {
        Some(w) => (&w.module, &w.program),
        None => (&l.module, &l.program),
    };
    stages::lifted_flags(file, func, base_module)?;
    let (module, proof) = match (opt, l.memory.is_some()) {
        (true, true) => {
            let why = "lifted programs with data memory have no --opt path yet".to_string();
            warn!("recant: --opt: {func}: {why}; running as lifted");
            (base_module.clone(), Some(Proof::Refused(why)))
        }
        (true, false) => {
            let (m, p) = profile_opt::optimized(src, func, l);
            (m, Some(p))
        }
        (false, _) => (base_module.clone(), None),
    };
    // an optimized program has no halves (crate::profile_opt) and its
    // statements name no LLVM line
    let optimized = proof.as_ref().is_some_and(Proof::optimized);
    let copy = match (l.contract, l.outputs.last().copied()) {
        (recant_lift::Contract::Copy, Some(last)) if !optimized => Some(
            copy_of(&module, last)
                .map_err(|e| fail(Exit::Internal, format!("{func}: the lifted program: {e}")))?,
        ),
        _ => None,
    };
    Ok(Input {
        module,
        store,
        copy,
        store_ancillas: Some(l.stats.ancillas),
        lifted: (!optimized).then(|| base_program.clone()),
        opt: proof,
    })
}

/// The input of `profile FILE`: the native program, or with `lift`, the
/// lifted function.
fn input(file: &str, lift: Option<&str>, o: &RunOpts, opt: bool) -> Result<Input, Exit> {
    let src = stages::read(file)?;
    let Some(func) = lift else {
        let module = stages::module(file, &src, opt)?;
        let store = stages::start(&module, o)?;
        return Ok(Input {
            module,
            store,
            copy: None,
            store_ancillas: None,
            lifted: None,
            opt: None,
        });
    };
    let l = recant_lift::lift(&src, func)
        .map_err(|e| fail(Exit::Compile, format!("{file}: {func}: {e}")))?;
    input_lifted(file, &src, func, &l, o, opt)
}

/// Decoded `--store` inputs for a lifted function: the masked integer argument
/// words and, for memory-backed functions when the caller also supplied
/// parameter array words, the masked array words in
/// `w.memory.arrays.iter().filter(|a| a.init.is_none())` order.
pub(crate) struct DecodedLiftedStore {
    /// Masked integer argument words (`l.inputs[..n_int]`).
    pub int_args: Vec<u32>,
    /// Masked parameter-array words; empty when there are no parameter arrays
    /// or when the caller omitted array words (implicit all-zero memory).
    pub param_words: Vec<u32>,
}

/// Decode and mask `--store` inputs for lifted function `func`.
///
/// Single source of truth shared by [`lifted_store`] and
/// [`crate::profile_cmos`]: scalar-only functions take `l.inputs.len()` words;
/// memory-backed functions take `n_int` integer words (omitted parameter array
/// words default to zero) or `n_int + n_param` words.
pub(crate) fn decode_lifted_store(
    l: &recant_lift::Lifted,
    func: &str,
    given: Option<&[u32]>,
) -> Result<DecodedLiftedStore, Exit> {
    let Some(w) = &l.memory else {
        let raw = given.map_or_else(|| vec![0; l.inputs.len()], <[u32]>::to_vec);
        if raw.len() != l.inputs.len() {
            return Err(fail(
                Exit::Usage,
                format!(
                    "--store has {} words; {func} takes {} arguments {HINT}",
                    raw.len(),
                    l.inputs.len()
                ),
            ));
        }
        let int_args = raw
            .iter()
            .zip(&l.inputs)
            .map(|(a, width)| a & recant_lift::ops::mask(*width))
            .collect();
        return Ok(DecodedLiftedStore {
            int_args,
            param_words: Vec::new(),
        });
    };
    let n_int = l.inputs.len() - w.inputs.len();
    let n_param: usize = w
        .memory
        .arrays
        .iter()
        .filter(|a| a.init.is_none())
        .map(|a| a.len() as usize)
        .sum();
    let (raw_int, arr_words) = match given {
        None => (vec![0; n_int], None),
        Some(s) if s.len() == n_int => (s.to_vec(), None),
        Some(s) if s.len() == n_int + n_param => (s[..n_int].to_vec(), Some(&s[n_int..])),
        Some(s) => {
            let expected = if n_param == 0 {
                format!("{n_int} arguments")
            } else {
                format!(
                    "{n_int} integer arguments (or {} with {n_param} array words)",
                    n_int + n_param
                )
            };
            return Err(fail(
                Exit::Usage,
                format!(
                    "--store has {} words; {func} takes {expected} {HINT}",
                    s.len()
                ),
            ));
        }
    };
    let int_args = raw_int
        .iter()
        .zip(&l.inputs[..n_int])
        .map(|(a, width)| a & recant_lift::ops::mask(*width))
        .collect();
    let mut param_words = Vec::new();
    if let Some(ws) = arr_words {
        param_words.reserve(n_param);
        let mut cursor = 0usize;
        for a in w.memory.arrays.iter().filter(|a| a.init.is_none()) {
            let mask = recant_lift::ops::mask(a.width);
            for _ in 0..a.len() {
                param_words.push(ws[cursor] & mask);
                cursor += 1;
            }
        }
    }
    Ok(DecodedLiftedStore {
        int_args,
        param_words,
    })
}

/// Number of non-memory return words of lifted function `l`.
pub(crate) fn lifted_return_words(l: &recant_lift::Lifted) -> usize {
    let mem_outputs = l.memory.as_ref().map_or(0, |w| w.outputs.len());
    l.out_widths.len().saturating_sub(mem_outputs)
}

/// Build the initial flat store (variables, plus data memory for wrapped
/// functions) for lifted function `func`.
fn lifted_store(
    l: &recant_lift::Lifted,
    func: &str,
    given: Option<&[u32]>,
) -> Result<Vec<u32>, Exit> {
    let decoded = decode_lifted_store(l, func, given)?;
    let Some(w) = &l.memory else {
        return Ok(l.store(&decoded.int_args));
    };
    let mut store = w.store(l, &decoded.int_args);
    let mut mem = vec![0u32; w.msize() as usize];
    if !decoded.param_words.is_empty() {
        let mut cursor = 0usize;
        for a in w.memory.arrays.iter().filter(|a| a.init.is_none()) {
            for k in 0..a.len() {
                mem[(a.base + k) as usize] = decoded.param_words[cursor];
                cursor += 1;
            }
        }
    }
    for (base, ws) in w.memory.tables() {
        mem[base as usize..][..ws.len()].copy_from_slice(ws);
    }
    store.extend(mem);
    Ok(store)
}

/// A level whose classes do not add up to its engine's count is a bug.
fn added(name: &str, l: Level) -> Result<Level, Exit> {
    match l.total() == l.steps {
        true => Ok(l),
        false => Err(fail(
            Exit::Internal,
            format!(
                "{name}: the classes add up to {}, the engine ran {} steps (a profile bug)",
                l.total(),
                l.steps
            ),
        )),
    }
}

/// Profile `file` (or its lifted function `lift`) as `o` says; the exit
/// is the R-MIR run's, else the emulator's.
pub fn profile(
    file: &str,
    lift: Option<&str>,
    o: &RunOpts,
    opt: bool,
) -> Result<(Profile, Exit), Exit> {
    watched(file, lift, o, opt, &mut ())
}

/// [`profile`], showing each step of both runs to `w`.
pub fn watched(
    file: &str,
    lift: Option<&str>,
    o: &RunOpts,
    opt: bool,
    w: &mut dyn Watch,
) -> Result<(Profile, Exit), Exit> {
    let i = input(file, lift, o, opt)?;
    watched_input(file, lift, i, o, w)
}

/// [`watched`] on an already-lifted function `l` from `ir_src` (avoids re-reading
/// and re-gating the IR file when profiling many functions from one module).
pub(crate) fn watched_lifted(
    file: &str,
    ir_src: &str,
    func: &str,
    l: &recant_lift::Lifted,
    o: &RunOpts,
    opt: bool,
    w: &mut dyn Watch,
) -> Result<(Profile, Exit), Exit> {
    let i = input_lifted(file, ir_src, func, l, o, opt)?;
    watched_input(file, Some(func), i, o, w)
}

fn watched_input(
    file: &str,
    lift: Option<&str>,
    i: Input,
    o: &RunOpts,
    w: &mut dyn Watch,
) -> Result<(Profile, Exit), Exit> {
    stages::checked(&i.module, |c| {
        w.start(c.module(), i.lifted.as_ref());
        let mut rmir = Level::default();
        let mut after = false;
        let copy = i.copy.map(|(_, _, v)| v);
        let (r, work) = recant_meter::measure(|| {
            let start = State::flat(c.module().vars.len(), &i.store).ok_or(Stop::Check)?;
            run_seen(c, Dir::Forward, o.fuel, o.budget, start, |s| {
                let (op, class) = rmir_class(&s, after);
                rmir.add(op, class);
                w.rmir(&s, class);
                if let (Ran::Instr(i), Some(v)) = (s.ran, copy) {
                    after |= consumes(i, v);
                }
            })
            .map(|s| s.words())
        });
        rmir.stopped = r.as_ref().err().map(|s| Stopped::of(*s));
        let (outcome, exit) = stages::result(r);
        rmir.outcome = outcome;
        rmir.steps = work.get(recant_meter::Unit::Interp);
        let msize = (i.store.len().saturating_sub(c.module().vars.len())) as u32;
        let b = match msize {
            0 => stages::build(c)?,
            n => stages::build_mem(c, n)?,
        };
        w.compiled(c.module(), &b);
        let at = i.copy.map(|(k, j, _)| (k, j));
        let (pisa, emu_exit, registers) =
            profile_pisa::run(&b, c.module(), &i.store, o.steps, at, w);
        let layout = b.layout;
        let spilled_vars = (0..layout.vars())
            .filter(|v| matches!(layout.home(*v), recant_backend::regs::Home::Word(_)))
            .count();
        let p = Profile {
            file: file.to_string(),
            lift: lift.map(String::from),
            rmir: added("R-MIR", rmir)?,
            pisa: added("PISA-T", pisa)?,
            ancillas: Ancillas {
                vars: layout.vars(),
                spilled_vars,
                temp_slots: layout.frame() - spilled_vars as u32,
                registers,
                store: i.store_ancillas,
            },
            opt: i.opt.clone(),
        };
        // an unclean PISA-T run (a compiler bug) wins over a stopped R-MIR
        // level; otherwise R-MIR's code, then the emulator's
        let code = match (exit, emu_exit) {
            (_, Exit::Internal) => Exit::Internal,
            (Exit::Ok, e) => e,
            (e, _) => e,
        };
        Ok((p, code))
    })
}

/// `recant profile`: print the profile as a table, or as JSON; with
/// `energy`, its energy figure instead (`crate::profile_energy`).
pub fn command(
    file: &str,
    lift: Option<&str>,
    o: &RunOpts,
    opt: bool,
    json: bool,
    energy: Option<&EnergyOpts>,
) -> Result<Exit, Exit> {
    let params = energy.map(crate::profile_energy::params).transpose()?;
    let (p, exit) = profile(file, lift, o, opt)?;
    let text = match (energy.zip(params), json) {
        (Some((e, (ps, f))), true) => crate::profile_energy::json(&p, &ps, &f, e),
        (Some((e, (ps, f))), false) => crate::profile_energy::table(&p, &ps, &f, e),
        (None, true) => crate::profile_json::json(&p),
        (None, false) => crate::profile_json::table(&p),
    };
    stages::say(&text)?;
    Ok(exit)
}
