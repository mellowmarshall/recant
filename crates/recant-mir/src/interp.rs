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

use crate::eval::{apply, eval};
use crate::ids::IdMap;
use crate::invert::{self, Oriented};
use crate::ir::{Dir, Expr, Label, Link, Proc, Region, Value};
use crate::wf::{Checked, ProcInfo};
use std::fmt;

mod before;
mod bounded;
mod store;

pub use before::Before;
pub use bounded::run_bounded;
pub use store::{Cell, State};

/// Why a run stopped (core.bend `Stop`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// A failed run-time check (R-CHK).
    Check,
    /// A failed `if` exit assertion or loop entry assertion.
    Assert,
    /// No fuel, or no iteration budget for a loop that must return to its
    /// top.
    Fuel,
    /// A memory address at or past `msize` (R-MEM).
    Mem,
    /// A read or write of a parked value, or a park or wake with the wrong
    /// flag (R-PARK).
    Parked,
    /// A `parkz` or `wakez` of a nonzero word (R-PARK).
    Null,
    /// The inverse of a `burn` (R-HORIZON).
    Horizon,
}

impl Stop {
    /// core.bend's name for the reason.
    pub fn name(self) -> &'static str {
        match self {
            Stop::Check => "SCheck",
            Stop::Assert => "SAssert",
            Stop::Fuel => "SFuel",
            Stop::Mem => "SMem",
            Stop::Parked => "SParked",
            Stop::Null => "SNull",
            Stop::Horizon => "SHorizon",
        }
    }
}

impl fmt::Display for Stop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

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
    run_with(c, dir, fuel, (budget, u64::MAX), start, seen, &mut None)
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
        start,
        |_| {},
        &mut Some(&mut b),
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
    start: State,
    mut seen: impl FnMut(Seen<'_>),
    snap: &mut Option<&mut Before>,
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
    let mut mem = start.mem;
    let main =
        Act::start(&c.module.main, &c.main, dir, fuel, budget.0, start.vars).map_err(at_start)?;
    let mut stack = vec![main];
    // the steps run, charged once (recant-meter, scripts/ship/tiers.md)
    let mut steps = (0u64, budget.1);
    let r = loop {
        let depth = stack.len().saturating_sub(1);
        let Some(act) = stack.last_mut() else {
            break Err(at_start(Stop::Check));
        };
        let under = act.uncalled;
        let mut here = match depth {
            0 => snap.as_deref_mut(),
            _ => None,
        };
        let step = match act.step(c, &mut mem, &mut steps, &mut here, &mut |s: Seen<'_>| {
            seen(Seen { depth, ..s })
        }) {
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
                stack.pop();
                match stack.last_mut() {
                    Some(caller) => {
                        let results = std::mem::take(&mut caller.waiting);
                        if let Err(e) = caller.put_all(&results, ws) {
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
                            mem: std::mem::take(&mut mem),
                        });
                    }
                }
            }
        }
    };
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
    env: IdMap<Value, Cell>,
    /// The loops the run is in, innermost last.
    loops: Vec<Frame>,
    /// The block the run is in, and the next instruction in run order.
    block: usize,
    pc: usize,
    /// The values a pending call's results go to.
    waiting: Vec<Value>,
    /// It runs under an inverted call ([`Seen::uncalled`]).
    uncalled: bool,
    /// Its procedure ([`Seen::proc`]).
    proc: Option<usize>,
}

impl<'c, 'm> Act<'c, 'm> {
    /// Start `p` with fuel `fuel` (none: `SFuel` at once), entering its
    /// first block in direction `dir`.
    fn start(
        p: &'m Proc,
        info: &'c ProcInfo,
        dir: Dir,
        fuel: u32,
        budget: u32,
        args: Vec<Cell>,
    ) -> Result<Self, Stop> {
        if fuel == 0 {
            return Err(Stop::Fuel);
        }
        let block = match dir {
            Dir::Forward => info.begin,
            Dir::Backward => info.end,
        };
        let mut a = Act {
            p,
            info,
            dir,
            fuel,
            budget,
            env: IdMap::default(),
            loops: Vec::new(),
            block,
            pc: 0,
            waiting: Vec::new(),
            uncalled: false,
            proc: None,
        };
        a.enter(None, args)?;
        Ok(a)
    }

    /// The fuel of the code the run is at.
    fn here(&self) -> u32 {
        self.fuel.saturating_sub(self.loops.len() as u32)
    }

    fn take(&mut self, v: Value) -> Result<Cell, Stop> {
        self.env.remove(&v).ok_or(Stop::Check)
    }

    fn put(&mut self, v: Value, w: Cell) -> Result<(), Stop> {
        match self.env.insert(v, w) {
            None => Ok(()),
            Some(_) => Err(Stop::Check),
        }
    }

    /// The value of `e`, which must not read `not` (core.bend's order:
    /// a read of a value that is not live, or of `not`, is `SCheck`; then
    /// a read of a parked value is `SParked`).
    fn word(&self, e: &Expr, not: Option<Value>) -> Result<u32, Stop> {
        let get = |v| (Some(v) != not).then(|| self.env.get(&v)).flatten();
        // one walk of the expression when every value it reads is live
        // and unparked (#282)
        let live = |v| get(v).filter(|c| c.park.is_none()).map(|c| c.w);
        if let Some(w) = eval(e, &live) {
            return Ok(w);
        }
        let mut why = Stop::Parked;
        e.each_value(&mut |v| {
            if get(v).is_none() {
                why = Stop::Check;
            }
        });
        Err(why)
    }

    fn truth(&self, e: &Expr) -> Result<bool, Stop> {
        Ok(self.word(e, None)? != 0)
    }

    fn take_all(&mut self, vs: &[Value]) -> Result<Vec<Cell>, Stop> {
        vs.iter().map(|v| self.take(*v)).collect()
    }

    fn put_all(&mut self, vs: &[Value], ws: Vec<Cell>) -> Result<(), Stop> {
        if vs.len() != ws.len() {
            return Err(Stop::Check);
        }
        vs.iter().zip(ws).try_for_each(|(v, w)| self.put(*v, w))
    }

    /// Enter the current block at its head by label `via` (none for the
    /// procedure's start) with the words `ws`.
    fn enter(&mut self, via: Option<Label>, ws: Vec<Cell>) -> Result<(), Stop> {
        let (head, _) = invert::oriented(&self.p.blocks[self.block], self.dir);
        self.pc = 0;
        self.put_all(head.values(), ws)?;
        let Link::Fork(f) = head else {
            return Ok(());
        };
        let first = via == Some(f.labels[0]);
        if self.truth(&f.cond)? != first {
            return Err(Stop::Assert);
        }
        if f.region != Region::Loop {
            return Ok(());
        }
        if first {
            let budget = match self.loops.is_empty() {
                true => self.budget,
                false => self.here(),
            };
            self.loops.push(Frame {
                budget,
                left: budget,
                returns: 0,
            });
            if self.here() == 0 {
                return Err(Stop::Fuel);
            }
        } else if let Some(l) = self.loops.last_mut() {
            // Each return to the top spent one unit of the loop's budget, so
            // the returns can never pass it. Past it, budget accounting is
            // broken: fail at once, never loop without bound.
            l.returns += 1;
            assert!(
                l.returns <= l.budget,
                "loop return {} passes the loop's budget {}: budget accounting is broken",
                l.returns,
                l.budget
            );
        }
        Ok(())
    }

    /// Run on to the next call or to the end of the procedure; `steps`
    /// counts each instruction and each block end run, and `seen` is
    /// shown each.
    fn step(
        &mut self,
        c: &'c Checked<'m>,
        mem: &mut [u32],
        steps: &mut (u64, u64),
        snap: &mut Option<&mut Before>,
        seen: &mut impl FnMut(Seen<'_>),
    ) -> Result<Step<'c, 'm>, (Stop, Site)> {
        loop {
            if steps.0 >= steps.1 {
                return Err((Stop::Fuel, bounded::next_site(self)));
            }
            steps.0 += 1;
            let block = &self.p.blocks[self.block];
            let k = self.pc;
            if k < block.body.len() {
                self.pc += 1;
                let k = match self.dir {
                    Dir::Forward => k,
                    Dir::Backward => block.body.len() - 1 - k,
                };
                let i = Oriented::of(&block.body[k], self.dir);
                if let Some(b) = snap.as_deref_mut() {
                    b.keep(&self.env, mem, Some(i));
                }
                seen(Seen {
                    ran: Ran::Instr(i),
                    uncalled: self.uncalled,
                    proc: self.proc,
                    depth: 0,
                    site: Site::Instr(self.block, k),
                });
                if let Some(callee) = self
                    .instr(c, mem, i)
                    .map_err(|e| (e, Site::Instr(self.block, k)))?
                {
                    return Ok(Step::Call(callee));
                }
                continue;
            }
            let (_, tail) = invert::oriented(block, self.dir);
            if let Some(b) = snap.as_deref_mut() {
                b.keep(&self.env, mem, None);
            }
            let site = match self.dir {
                Dir::Forward => Site::Tail(self.block),
                Dir::Backward => Site::Head(self.block),
            };
            let at = |err| (err, site);
            seen(Seen {
                ran: Ran::End(tail),
                uncalled: self.uncalled,
                proc: self.proc,
                depth: 0,
                site,
            });
            let label = match tail {
                Link::Ends(vs) => return self.take_all(vs).map(Step::Return).map_err(at),
                Link::Jump(l, _) => *l,
                Link::Fork(f) => {
                    let cond = self.truth(&f.cond).map_err(at)?;
                    if f.region == Region::Loop {
                        match (cond, self.loops.last_mut()) {
                            (true, _) => drop(self.loops.pop()),
                            (false, Some(Frame { left: 0, .. }) | None) => {
                                return Err(at(Stop::Fuel));
                            }
                            (false, Some(l)) => l.left -= 1,
                        }
                    }
                    f.labels[usize::from(!cond)]
                }
            };
            let ws = self.take_all(tail.values()).map_err(at)?;
            let next = match self.dir {
                Dir::Forward => self.info.heads.get(&label),
                Dir::Backward => self.info.tails.get(&label),
            };
            self.block = *next.ok_or_else(|| at(Stop::Check))?;
            let site = match self.dir {
                Dir::Forward => Site::Head(self.block),
                Dir::Backward => Site::Tail(self.block),
            };
            self.enter(Some(label), ws).map_err(|e| (e, site))?;
        }
    }

    fn last_instr(&self) -> Site {
        let body_len = self.p.blocks[self.block].body.len();
        Site::Instr(
            self.block,
            match self.dir {
                Dir::Forward => self.pc - 1,
                Dir::Backward => body_len - self.pc,
            },
        )
    }

    /// The value of `e` for an instruction that consumes `src` (core.bend
    /// `upd_ok` then `rlive`): `SCheck` when `e` reads `src` or a value
    /// that is not live, or `src` is not live; then `SParked` when `src` or
    /// a value `e` reads is parked.
    fn word_of(&self, e: &Expr, src: Value) -> Result<u32, Stop> {
        let x = self.env.get(&src).ok_or(Stop::Check)?;
        let k = self.word(e, Some(src))?;
        match x.park {
            None => Ok(k),
            Some(_) => Err(Stop::Parked),
        }
    }

    /// Run an instruction; a call gives the callee's activation.
    fn instr(
        &mut self,
        c: &'c Checked<'m>,
        mem: &mut [u32],
        i: Oriented<'_>,
    ) -> Result<Option<Act<'c, 'm>>, Stop> {
        match i {
            Oriented::Update { op, dst, src, e } => {
                // a read of the source is `SCheck`, as a read of a value
                // that is not live; the source must be live (SCheck), then
                // unparked, as every value e reads (SParked)
                let k = self.word_of(e, src)?;
                let h = self.take(src)?;
                self.put(dst, Cell::live(apply(op, h.w, k)))?;
            }
            Oriented::Swap { dst, src } => {
                // core.bend's swap is x ^= y; y ^= x; x ^= y: its first
                // update stops with SParked if either is parked
                let (a, b) = (self.take(src.0)?, self.take(src.1)?);
                if a.park.is_some() || b.park.is_some() {
                    return Err(Stop::Parked);
                }
                self.put(dst.0, b)?;
                self.put(dst.1, a)?;
            }
            Oriented::Mem { op, dst, src, addr } => {
                let a = self.word_of(addr, src)?;
                let x = self.take(src)?;
                self.put(dst, store::mem(op, x, a, mem)?)?;
            }
            Oriented::Flag { op, dst, src } => {
                let x = self.take(src)?;
                self.put(dst, store::flag(op, x)?)?;
            }
            Oriented::Call {
                dir,
                proc,
                args,
                results,
            } => {
                let (Some(p), Some(info)) = (c.module.procs.get(proc), c.procs.get(proc)) else {
                    return Err(Stop::Check);
                };
                let ws = self.take_all(args)?;
                let fuel = self.here().saturating_sub(1);
                self.waiting.clear();
                self.waiting.extend_from_slice(results);
                return Act::start(p, info, dir, fuel, fuel, ws).map(|mut a| {
                    a.proc = Some(proc);
                    Some(a)
                });
            }
        }
        Ok(None)
    }
}
