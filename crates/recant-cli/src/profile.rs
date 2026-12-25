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
//!   links of calls). Register-immediate
//!   updates to the spill address register (`XORI r29`) are ALU
//!   instructions (`forward`/`uncompute`, or `control` inside condition
//!   code), matching `recant-core-model`.
//! - `control`: R-MIR: a `call` or `uncall`, and each block end (`end`,
//!   `jump`, and the conditional jumps `if` and `loop`). PISA-T: a branch,
//!   a come-from, `SWAPBR` and `HALT`; a write to the stack pointer or the
//!   link register (call linkage, `regs::stack`, `regs::link`); and the
//!   code of a condition, its temporaries included (the backend's head and
//!   tail pieces, `At::Head` and `At::Tail`), except its memory steps.
//! - `io`: a crossing of the I/O horizon (#3 §3.5, #483). R-MIR
//!   `in_exch` and `out_commit` (`FlagOp::is_io`); PISA-T `IN_EXCH` and
//!   `OUT_COMMIT`.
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
//!   ([`crate::profile_phase::copy_of`]); at PISA-T it is that statement's code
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
//! lifted program (the wrapped one, with data memory) is optimized under
//! its entry contract and proved by the `lift` (or `lift-mem-opt`)
//! certificate (`crate::profile_opt` states the pair); every output names
//! the verdict after the function
//! ([`heading`]).

use crate::args::{EnergyOpts, RunOpts};
use crate::exit::Exit;
use crate::opt_pebble::Opt;
use crate::profile_input::{Prepared, input_src};
use crate::profile_opt::Proof;
use crate::profile_phase::{RMIR_OP_COUNT, RMIR_OPS, consumes, rmir_class};
use crate::profile_pisa;
use crate::profile_watch::Watch;
use crate::stages::{self, fail};
use recant_mir::interp::{Ran, State, Stop, Streams, run_seen_io};
use recant_mir::ir::Dir;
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
    /// A crossing of the I/O horizon.
    Io,
}

/// Every class with its name, in the order of a [`Level`]'s counts.
pub const CLASSES: [(Class, &str); 7] = [
    (Class::Forward, "forward"),
    (Class::Uncompute, "uncompute"),
    (Class::Burn, "burn"),
    (Class::Park, "park"),
    (Class::Memory, "memory"),
    (Class::Control, "control"),
    (Class::Io, "io"),
];

/// The number of classes: the length of [`CLASSES`] and of a [`Level`]'s counts.
pub const CLASS_COUNT: usize = CLASSES.len();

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
            Stop::Mem | Stop::Parked | Stop::Null | Stop::Horizon | Stop::In => Stopped::Trap,
        }
    }
}

/// The counts of one run at one level.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Level {
    /// How the run ended, as `recant run` prints it.
    pub outcome: String,
    #[doc = "The words emitted by the run."]
    pub output: Vec<u32>,
    /// Why the run did not reach its end; `None` when it did.
    pub stopped: Option<Stopped>,
    /// The engine's own step count (recant-meter).
    pub steps: u64,
    /// The steps of each class, in the order of [`CLASSES`].
    pub classes: [u64; CLASS_COUNT],
    /// The steps of each operation (an R-MIR statement kind, a PISA-T
    /// mnemonic), by class.
    pub ops: BTreeMap<String, [u64; CLASS_COUNT]>,
}

impl Level {
    /// Count one step of operation `op` in class `c`.
    pub fn add(&mut self, op: &str, c: Class) {
        self.classes[c as usize] += 1;
        if let Some(counts) = self.ops.get_mut(op) {
            counts[c as usize] += 1;
        } else {
            let mut counts = [0; CLASS_COUNT];
            counts[c as usize] = 1;
            self.ops.insert(op.to_string(), counts);
        }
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

pub(crate) struct OpCounts<const N: usize> {
    classes: [u64; CLASS_COUNT],
    ops: [[u64; CLASS_COUNT]; N],
}

impl<const N: usize> OpCounts<N> {
    pub(crate) fn new() -> Self {
        Self {
            classes: [0; CLASS_COUNT],
            ops: [[0; CLASS_COUNT]; N],
        }
    }

    #[inline]
    pub(crate) fn add(&mut self, op: usize, c: Class) {
        let idx = c as usize;
        self.classes[idx] += 1;
        self.ops[op][idx] += 1;
    }

    pub(crate) fn finish(self, level: &mut Level, name: impl Fn(usize) -> &'static str) {
        level.classes = self.classes;
        for (id, counts) in self.ops.into_iter().enumerate() {
            if counts != [0; CLASS_COUNT] {
                level.ops.insert(name(id).to_string(), counts);
            }
        }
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
    watched_io(file, lift, o, (&[], &[]), (opt, false), &mut ())
}

/// Profile an already-lifted function `l` of `src` across multiple [`RunOpts`]
/// inputs, preparing (`prepare_lifted`, including `--opt` certification) and
/// compiling PISA-T once and reusing the compiled program across runs.
pub fn profile_lifted_runs(
    file: &str,
    src: &str,
    func: &str,
    l: &recant_lift::Lifted,
    runs: &[RunOpts],
    opt: bool,
) -> Result<Vec<(Profile, Exit)>, Exit> {
    let prepared = crate::profile_input::prepare_lifted(file, src, func, l, opt)?;
    let mut cache: CompiledCache = None;
    let mut out = Vec::with_capacity(runs.len());
    for o in runs {
        let store = crate::profile_lifted::lifted_store(l, func, o.store.as_deref())?;
        out.push(watched_input(
            file,
            Some(func),
            &prepared,
            (&store, &[]),
            &[],
            o,
            &mut (),
            &mut cache,
        )?);
    }
    Ok(out)
}

/// [`profile`], showing each step of both runs to `w`.
pub fn watched(
    file: &str,
    lift: Option<&str>,
    o: &RunOpts,
    opt: bool,
    w: &mut dyn Watch,
) -> Result<(Profile, Exit), Exit> {
    watched_io(file, lift, o, (&[], &[]), (opt, false), w)
}

/// [`watched`] with input words and `--set` start values; with `zero_burn`
/// (`--zero-burn`), a prepared module that holds a burn or unburn is refused
/// before either run ([`crate::zero_burn_gate`]).
pub(crate) fn watched_io<W: Watch + ?Sized>(
    file: &str,
    lift: Option<&str>,
    o: &RunOpts,
    start: (&[u32], &[crate::named_store::Set]),
    flags: (bool, bool),
    w: &mut W,
) -> Result<(Profile, Exit), Exit> {
    let src = stages::read(file)?;
    let flags = ((flags.0.into(), None), flags.1);
    watched_io_src((file, &src), lift, None, None, o, start, flags, w)
}

#[doc = "Run [`watched_io`] on in-memory source `src` named `file` without opening `file`."]
#[allow(clippy::too_many_arguments)]
pub(crate) fn watched_io_src<W: Watch + ?Sized>(
    (file, src): (&str, &str),
    lift: Option<&str>,
    prelifted: Option<&recant_lift::Lifted>,
    manifest: Option<Option<recant_syntax::manifest::Manifest>>,
    o: &RunOpts,
    (input_words, sets): (&[u32], &[crate::named_store::Set]),
    (opt, zero_burn): ((Opt, Option<&str>), bool),
    w: &mut W,
) -> Result<(Profile, Exit), Exit> {
    let (i, store) = input_src(file, src, lift, prelifted, manifest, o, opt, sets)?;
    if zero_burn {
        let place = lift.map_or_else(|| file.to_owned(), |f| format!("{file}: {f}"));
        crate::zero_burn_gate::refuse(&place, &i.module)?;
    }
    watched_input(file, lift, &i, (&store, input_words), &[], o, w, &mut None)
}

/// The compiled program of a run, kept for the next run of the same
/// program: its data-memory size and the program (`None`: none yet).
pub(crate) type CompiledCache = Option<(u32, recant_backend::Compiled)>;

/// Profile prepared program `i` from `store`, showing each step to `w`.
/// The PISA-T run uses `cache` when it holds the program at this run's
/// data-memory size; otherwise the run compiles it into `cache` and shows
/// `w` the new program (`Watch::compiled`). A non-empty `contract`
/// compiles PISA-T under it (`compile_mem_under`), and a `store` that
/// breaks it is an internal error; an empty one compiles plainly.
#[allow(clippy::too_many_arguments)]
pub(crate) fn watched_input<W: Watch + ?Sized>(
    file: &str,
    lift: Option<&str>,
    i: &Prepared,
    (store, input_words): (&[u32], &[u32]),
    contract: &[u32],
    o: &RunOpts,
    w: &mut W,
    cache: &mut CompiledCache,
) -> Result<(Profile, Exit), Exit> {
    stages::checked(&i.module, |c| {
        w.start(c.module(), i.lifted.as_ref());
        let mut rmir = Level::default();
        let mut counts = OpCounts::<RMIR_OP_COUNT>::new();
        let mut after = false;
        let copy = i.copy.map(|(_, _, v)| v);
        let mut streams = Streams {
            input: input_words.iter().copied().collect(),
            output: Vec::new(),
        };
        let (r, work) = recant_meter::measure(|| {
            let start = State::flat(c.module().vars.len(), store).ok_or(Stop::Check)?;
            run_seen_io(
                c,
                Dir::Forward,
                (o.fuel, o.budget),
                start,
                &mut streams,
                |s| {
                    let (op, class) = rmir_class(&s, after);
                    counts.add(op as usize, class);
                    w.rmir(&s, class);
                    if let (Ran::Instr(i), Some(v)) = (s.ran, copy) {
                        after |= consumes(i, v);
                    }
                },
            )
            .map(|s| s.words())
        });
        counts.finish(&mut rmir, |id| RMIR_OPS[id]);
        rmir.stopped = r.as_ref().err().map(|s| Stopped::of(*s));
        let (outcome, exit) = stages::result(r);
        rmir.outcome = outcome;
        rmir.output = streams.output;
        rmir.steps = work.get(recant_meter::Unit::Interp);
        let msize = (store.len().saturating_sub(c.module().vars.len())) as u32;
        if !matches!(cache, Some((n, _)) if *n == msize) {
            let b = match (contract, msize) {
                ([], 0) => stages::build(c)?,
                ([], n) => stages::build_mem(c, n)?,
                (k, n) => stages::build_under(c, n, k)?,
            };
            w.compiled(c.module(), &b);
            *cache = Some((msize, b));
        }
        let b = &cache.as_ref().expect("compiled above").1;
        b.meets(store).map_err(|e| {
            let why = format!("the start store breaks the entry contract: {e}");
            stages::fail(Exit::Internal, why)
        })?;
        let at = i.copy.map(|(k, j, _)| (k, j));
        let (pisa, emu_exit, registers) =
            profile_pisa::run_io(b, c.module(), (store, input_words), o.steps, at, w);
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
/// `energy`, its energy figure instead (`crate::profile_energy`); with
/// `zero_burn`, nothing when the program burns or unburns (exit 1).
pub fn command(
    file: &str,
    lift: Option<&str>,
    o: &RunOpts,
    start: (&[u32], &[(String, String)]),
    flags: (bool, bool, bool),
    energy: Option<&EnergyOpts>,
) -> Result<Exit, Exit> {
    let params = energy.map(crate::profile_energy::params).transpose()?;
    let src = stages::read(file)?;
    command_prepared(
        (file, &src),
        lift,
        None,
        None,
        o,
        start,
        (flags.0.into(), flags.1, flags.2),
        energy.zip(params.as_ref()),
    )
}

#[doc = "Run `recant profile` on in-memory source `src` named `file` without opening `file`."]
pub fn command_src(
    (file, src): (&str, &str),
    lift: Option<&str>,
    o: &RunOpts,
    start: (&[u32], &[(String, String)]),
    flags: (bool, bool, bool),
    energy: Option<&EnergyOpts>,
) -> Result<Exit, Exit> {
    let params = energy.map(crate::profile_energy::params).transpose()?;
    command_prepared(
        (file, src),
        lift,
        None,
        None,
        o,
        start,
        (flags.0.into(), flags.1, flags.2),
        energy.zip(params.as_ref()),
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn command_prepared(
    (file, src): (&str, &str),
    lift: Option<&str>,
    prelifted: Option<&recant_lift::Lifted>,
    manifest: Option<Option<recant_syntax::manifest::Manifest>>,
    o: &RunOpts,
    start: (&[u32], &[(String, String)]),
    (opt, json, zero_burn): (Opt, bool, bool),
    energy: Option<(&EnergyOpts, &(recant_energy::Params, String))>,
) -> Result<Exit, Exit> {
    let (p, exit) = watched_io_src(
        (file, src),
        lift,
        prelifted,
        manifest,
        o,
        start,
        (
            (opt, energy.and_then(|(e, _)| e.params.as_deref())),
            zero_burn,
        ),
        &mut (),
    )?;
    let text = match (energy, json) {
        (Some((e, (ps, f))), true) => crate::profile_energy::json(&p, ps, f, e),
        (Some((e, (ps, f))), false) => crate::profile_energy::table(&p, ps, f, e),
        (None, true) => crate::profile_json::json(&p),
        (None, false) => crate::profile_json::table(&p),
    };
    stages::say(&text)?;
    Ok(exit)
}
