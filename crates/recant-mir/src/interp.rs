//! The R-MIR interpreter: runs a checked module forward or backward on
//! 32-bit words with exactly core.bend's `exec` semantics, fuel, iteration
//! budget and stops included. A backward run meets each block's tail as its
//! head and runs the inverted instructions in reverse order
//! ([`crate::invert`]), so it is the forward run of the inverse program.
//!
//! **Fuel and budget** (core.bend `exec`). A procedure runs with fuel `k`;
//! with `k` = 0 it stops with `SFuel` at once. Inside it, code nested in `d`
//! loops runs with fuel `k - d`: a loop's body and return part run with one
//! unit less than the loop. A call made with fuel `f` runs the callee with
//! fuel and budget `f - 1`. A loop entered with fuel `f` gets the budget of
//! its context: `main`'s budget for a loop of `main` outside every loop,
//! otherwise `f` (core.bend gives a callee's body and a loop's bodies a
//! budget equal to their fuel). Each loop entry gets a fresh frame with that
//! budget.
//!
//! **Order of stops** (core.bend evaluates in this order, and a stopped
//! state stays stopped):
//! - a loop's top: its assertion (`SCheck` on a read of a value that is not
//!   live, `SAssert` unless it is true exactly on entry), then, on entry, no
//!   fuel for the body is `SFuel`;
//! - a loop's exit: when the condition is false, no budget left is `SFuel`
//!   before the return part runs; otherwise one unit of budget is spent;
//! - an `if`: the condition picks the arm; at the join the assertion must be
//!   true exactly after the true arm (`SAssert`);
//! - a call: a missing procedure is `SCheck`, then the callee's fuel.
//!
//! The run-time checks (`SCheck`: an update whose expression reads its own
//! source, a read or consumption of a value that is not live, a call of a
//! missing procedure, a store of the wrong width) cannot fail on a checked
//! module (core law L3, `no_check_stop`); they keep the interpreter total.
//!
//! **The store** ([`State`], module `store`) holds a park flag per variable
//! and the data memory. Each statement checks as core.bend does, in its
//! order: `SCheck` first, then a read or write of a parked value
//! (`SParked`, also for `if` conditions and assertions and loop
//! assertions and conditions), then the instruction's own stops (`store`).
//!
//! Calls do not nest Rust calls: the activations are an explicit stack, so
//! any fuel runs without exhausting the thread's stack.

use self::env::Env;
use self::store::Effects;
use crate::invert::{self, Oriented};
use crate::ir::{Dir, Label, Link, Proc, Region, Values};
use crate::wf::{Checked, ProcInfo};

mod activation;
mod before;
mod bounded;
mod env;
mod stop;
mod store;
mod trace;
mod trace_state;
mod words;

pub use trace::{
    TraceDelta, TraceEvent, TraceFrame, TraceReport, TraceSite, run_traced, run_traced_bounded,
    run_traced_io,
};

pub use before::Before;
pub(crate) use bounded::run_with_accesses;
pub use bounded::{run_bounded, run_bounded_io};
pub use stop::Stop;
pub use store::{Cell, State, Streams};

static NO_VALUES: Values = Values::new();

/// Run `main` of `c` in direction `dir` (backward runs the inverse program,
/// core.bend `exec(ps, fuel, inv(main), budget, True, ROk{store})`) on the
/// flat word list `store`: the variables, all live, then the data memory
/// ([`State::flat`]). It gives the flat words of the end store; a run that
/// must start or end with a parked variable is [`run_state`]'s.
pub fn run(c: &Checked, dir: Dir, fuel: u32, budget: u32, store: &[u32]) -> Result<Vec<u32>, Stop> {
    let start = State::flat(c.module.vars.len(), store).ok_or(Stop::Check)?;
    run_seen(c, dir, fuel, budget, start, |_| {}).map(|s| s.words())
}

/// [`run`] on a whole store, park flags included.
pub fn run_state(
    c: &Checked,
    dir: Dir,
    fuel: u32,
    budget: u32,
    start: State,
) -> Result<State, Stop> {
    run_seen(c, dir, fuel, budget, start, |_| {})
}

/// What one step of a run ran (each step the interpreter counts).
#[derive(Clone, Copy, Debug)]
pub enum Ran<'a> {
    /// An instruction, as it runs: inverted in a backward activation.
    Instr(Oriented<'a>),
    /// A block's end, as it runs: its tail in run order (`Ends`, a jump
    /// or a conditional jump).
    End(&'a Link),
}

/// One step of a run, as [`run_seen`] shows it.
#[derive(Clone, Copy, Debug)]
pub struct Seen<'a> {
    /// What the step ran.
    pub ran: Ran<'a>,
    /// The step runs under an inverted call: its activation, or one of
    /// the activations that called it, runs in the other direction from
    /// the run (an `uncall` in a forward run).
    pub uncalled: bool,
    /// The procedure the step runs in: an index of the module's table, or
    /// `None` for `main`.
    pub proc: Option<usize>,
    /// The activations under it: 0 in `main`, 1 in a procedure `main`
    /// called, and so on.
    pub depth: usize,
    /// Where in its procedure's code (as written, forward) the step is.
    pub site: Site,
}

/// A place in a procedure's code as written (forward), whichever way it
/// runs: a backward run of block `b`'s instruction `k` is still `Instr(b,
/// k)`, and its end there is the block's head.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Site {
    /// Instruction `k` of block `b`'s body.
    Instr(usize, usize),
    /// Block `b`'s head.
    Head(usize),
    /// Block `b`'s tail.
    Tail(usize),
}

/// [`run`], showing `seen` each step it counts (each instruction and each
/// block end run), so a caller can count what the run does without a
/// second interpreter (`recant profile`, issue #256).
pub fn run_seen(
    c: &Checked,
    dir: Dir,
    fuel: u32,
    budget: u32,
    start: State,
    seen: impl FnMut(Seen<'_>),
) -> Result<State, Stop> {
    run_located(c, dir, fuel, budget, start, seen).map_err(|at| at.stop)
}

#[doc = "Run with shared I/O streams and a callback for each executed step."]
pub fn run_seen_io(
    c: &Checked,
    dir: Dir,
    (fuel, budget): (u32, u32),
    start: State,
    streams: &mut Streams,
    seen: impl FnMut(Seen<'_>),
) -> Result<State, Stop> {
    run_with(
        c,
        dir,
        fuel,
        (budget, u64::MAX),
        (start, streams),
        seen,
        (&mut None, &mut ()),
    )
    .map_err(|at| at.stop)
}

#[doc = "A stop and its location in the procedure table."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StopAt {
    #[doc = "The runtime stop code."]
    pub stop: Stop,
    #[doc = "The procedure table index, or None for main."]
    pub proc: Option<usize>,
    #[doc = "The instruction or block link that stopped."]
    pub site: Site,
}

#[doc = "Run with a step callback and report the site when execution stops."]
pub fn run_located(
    c: &Checked,
    dir: Dir,
    fuel: u32,
    budget: u32,
    start: State,
    seen: impl FnMut(Seen<'_>),
) -> Result<State, StopAt> {
    run_with(
        c,
        dir,
        fuel,
        (budget, u64::MAX),
        (start, &mut Streams::default()),
        seen,
        (&mut None, &mut ()),
    )
}

/// [`run_state`], and on a stop the store before the step of `main` it
/// stopped at, with what that step writes ([`Before`]; a stop in a callee
/// gives the store before `main`'s call): the reference of the backend's
/// memory test for what a compiled program holds at a stop (#332).
pub fn run_before_stop(
    c: &Checked,
    dir: Dir,
    fuel: u32,
    budget: u32,
    start: State,
) -> Result<State, (Stop, Box<Before>)> {
    let mut b = Before::new(c.module);
    run_with(
        c,
        dir,
        fuel,
        (budget, u64::MAX),
        (start, &mut Streams::default()),
        |_| {},
        (&mut Some(&mut b), &mut ()),
    )
    .map_err(|at| (at.stop, Box::new(b)))
}

/// [`run_seen`], keeping the store before each step of `main` in `snap`
/// when given.
fn run_with(
    c: &Checked,
    dir: Dir,
    fuel: u32,
    budget: (u32, u64),
    (start, streams): (State, &mut Streams),
    mut seen: impl FnMut(Seen<'_>),
    (snap, observer): (&mut Option<&mut Before>, &mut impl trace_state::Observer),
) -> Result<State, StopAt> {
    let at_start = |stop| StopAt {
        stop,
        proc: None,
        site: match dir {
            Dir::Forward => Site::Head(c.main.begin),
            Dir::Backward => Site::Tail(c.main.end),
        },
    };
    if start.vars.len() != c.module.vars.len() {
        return Err(at_start(Stop::Check));
    }
    let mut effects = Effects {
        mem: start.mem,
        streams,
    };
    let main = Act::start(
        &c.module.main,
        &c.main,
        dir,
        fuel,
        budget.0,
        start.vars,
        None,
    )
    .map_err(at_start)?;
    let mut stack = vec![main];
    let mut pool: Vec<Option<Env>> = (0..c.module.procs.len()).map(|_| None).collect();
    // the steps run, charged once (recant-meter, scripts/ship/tiers.md)
    let mut steps = (0u64, budget.1);
    let r = loop {
        observer.stack(&stack);
        let depth = stack.len().saturating_sub(1);
        let Some(act) = stack.last_mut() else {
            break Err(at_start(Stop::Check));
        };
        observer.depth(depth);
        let under = act.uncalled;
        let mut here = match depth {
            0 => snap.as_deref_mut(),
            _ => None,
        };
        let step = match act.step(
            c,
            &mut effects,
            &mut pool,
            &mut steps,
            (&mut here, observer),
            &mut |s: Seen<'_>| seen(Seen { depth, ..s }),
        ) {
            Ok(s) => s,
            Err((stop, site)) => {
                break Err(StopAt {
                    stop,
                    site,
                    proc: act.proc,
                });
            }
        };
        match step {
            Step::Call(mut callee) => {
                callee.uncalled = under || callee.dir != dir;
                // Each call runs its callee with one unit of fuel less, so the
                // depth can never pass the starting fuel. Past it, fuel
                // accounting is broken: fail at once, never grow without bound.
                assert!(
                    stack.len() <= fuel as usize,
                    "activation depth {} passes the starting fuel {fuel}: fuel accounting is broken",
                    stack.len() + 1
                );
                stack.push(callee)
            }
            Step::Return(ws) => {
                if let Some(done) = stack.pop()
                    && let Some(p) = done.proc
                    && done.env.is_empty()
                {
                    pool[p] = Some(done.env);
                }
                match stack.last_mut() {
                    Some(caller) => {
                        let results = std::mem::replace(&mut caller.waiting, &NO_VALUES);
                        let put = match caller.waiting_slots.take() {
                            None => {
                                caller.scratch = ws;
                                caller.put_from_scratch(results)
                            }
                            Some(slots) => caller.put_selected(results, slots, ws),
                        };
                        if let Err(e) = put {
                            break Err(StopAt {
                                stop: e,
                                proc: caller.proc,
                                site: caller.last_instr(),
                            });
                        }
                    }
                    None => {
                        break Ok(State {
                            vars: ws,
                            mem: std::mem::take(&mut effects.mem),
                        });
                    }
                }
            }
        }
    };
    if let Err(at) = &r {
        observer.stopped(&stack, *at);
    }
    recant_meter::charge(recant_meter::Unit::Interp, steps.0);
    r
}

/// What an activation asks of the run.
enum Step<'c, 'm> {
    /// Run this callee, then give its words to the caller's waiting values.
    Call(Act<'c, 'm>),
    /// The activation ended with these cells.
    Return(Vec<Cell>),
}

/// A loop the run is in.
struct Frame {
    /// The budget it was entered with.
    budget: u32,
    /// The budget left.
    left: u32,
    /// How often it returned to its top.
    returns: u32,
}

/// One activation of a procedure.
struct Act<'c, 'm> {
    p: &'m Proc,
    info: &'c ProcInfo,
    dir: Dir,
    fuel: u32,
    /// The budget for a loop outside every loop.
    budget: u32,
    /// The cells of the live values.
    env: Env,
    scratch: Vec<Cell>,
    /// The loops the run is in, innermost last.
    loops: Vec<Frame>,
    /// The block the run is in, and the next instruction in run order.
    block: usize,
    pc: usize,
    /// The values a pending call's results go to.
    waiting: &'m Values,
    waiting_slots: Option<&'c [usize]>,
    /// It runs under an inverted call ([`Seen::uncalled`]).
    uncalled: bool,
    /// Its procedure ([`Seen::proc`]).
    proc: Option<usize>,
}
