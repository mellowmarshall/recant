//! The worst-case event counts of each procedure (#390, slice 1 of #24;
//! the loop rules #394, slice 2): inferred from the R-MIR program, with no
//! annotation. This doc is the one statement of the event classes and of
//! the inference; `energy.lock` (crates/recant-cli, `recant-energy-lock`)
//! is their generated copy.
//!
//! **The event classes** ([`CLASSES`]). Each is a count of steps the
//! R-MIR interpreter already takes ([`crate::interp::run_seen`] shows each
//! one), sorted by what the step is, so no class is a new unit:
//! - `data`: an update or a swap (`Instr::Update`, `Instr::Swap`): a data
//!   operation of `recant profile`'s `forward` and `uncompute` classes.
//! - `erased_bits`: 32 for each `burn` (`FlagOp::Burn`, and its inverse
//!   `FlagOp::Unburn`, which stops with `SHorizon`): a burn clears one
//!   32-bit word irreversibly (core.bend R-BURN; the store's words are
//!   `u32`).
//! - `fanouts`: each value an update's operand or a memory address reads
//!   (`Expr::each_value` over `Instr::Update`'s `e` and `Instr::Mem`'s
//!   `addr`): the read drives the value's word to one more consumer and
//!   consumes nothing (`Expr`). A condition's reads are not counted.
//!   **It has no price yet** (#417). The recant-energy table prices the
//!   steps `recant profile` counts, and a read is no step (a class priced
//!   and not counted is refused: `recant_energy::priced`). The core model
//!   prices operand reads at the PISA-T level, [I]: each operand read or
//!   uncompute pulses its register row's 32 + 2 read stages
//!   (`recant_core_model::front::READ_SE`). An R-MIR read is not one PISA-T
//!   operand read (a deep expression's temporaries and a spill's exchanges
//!   read more), so the price belongs to a PISA-T count of operand reads,
//!   which the PISA-T worst case (`recant_backend::worst`) does not make
//!   yet.
//! - `parks`: each `park`, `parkz`, `wake` or `wakez` (`FlagOp::Park`,
//!   `FlagOp::Wake`), the price table's `park` class.
//! - `memory`: each `EXCH` or `MXOR` (`Instr::Mem`), the price table's
//!   `memory` class.
//! - `control`: each `call` or `uncall`, and each block end (`end`, a
//!   jump, the conditional jumps of `if` and loops): `recant profile`'s
//!   R-MIR `control` class.
//!
//! So `data + erased_bits / 32 + parks + memory + control` is the number
//! of steps the interpreter counts (`recant_meter::Unit::Interp`). An
//! input or output horizon (PISA-T `IN_EXCH`, `OUT_COMMIT`) has no R-MIR
//! statement, so it is no class here.
//!
//! **The worst case** of a procedure is, for each class on its own, the
//! most events any run of it takes, from any store, its callees included:
//! forward or backward (an instruction's inverse has the events of the
//! instruction, and a block runs one end either way). The inference
//! ([`infer`]) plans each procedure's blocks twice ([`Plan`]): forward,
//! from the block that begins it, and backward, from the block that ends
//! it over the reversed links (a backward run can pass blocks a literal
//! cuts off forward, and stop only at the literal). For each class the
//! worst case is the larger of the two:
//! - A conditional jump whose condition is a literal goes one way only,
//!   and a conditional entry whose assertion is a literal admits one way
//!   only (control from the other stops with `SAssert`). So the lifter's
//!   iteration marks `from k == 0 do k += 1 loop skip until 1` run their
//!   body once, and so do their inverses in the uncompute half, `from 1
//!   do k -= 1 loop skip until k == 0` (`crate::cost::graph`). The
//!   worst case covers stopped runs too: a run that stops takes a prefix
//!   of a path.
//! - Each loop (a strongly connected set of blocks with one top, nested
//!   loops inside it) is one node: a whole run of it takes at most `n − 1`
//!   iterations, each the longest path from its top round to a return,
//!   and then a last pass (the longest path from the top to a block that
//!   leaves the loop; for an entry guard, or round once more), where `n`
//!   is the least bound the loop rules prove. The rest is acyclic, and the
//!   worst case of each class is its longest path (each block counted
//!   with its statements and its end). A call adds one `control` and its
//!   callee's worst case.
//! - A loop no rule bounds (or one with two tops) is a loop with no
//!   proven bound: the procedure is [`Unbounded`], and so is every
//!   procedure that calls it, and every procedure in a cycle of calls
//!   (recursion). So is a procedure whose worst case passes 2^64 − 1
//!   events (`Overflow`). The reason names the place. No guessed number
//!   is ever given.
//!
//! **The loop rules** (`crate::cost::bound`). A *counter* of a loop is a
//! store variable `k` that each pass of each block of the loop changes
//! only by adding literals (`k += c`, `k -= c`; no other write: no swap,
//! memory access or burn of `k`, no call whose callee writes `k`, and no
//! link or call that passes another value in `k`'s slot), the same sum
//! `d` on every path from the top,
//! so each iteration adds `d` (mod 2^32). A pass of the top then sees
//! `k0`, `k0 + d`, `k0 + 2d`, … The rules, in the run's own direction:
//! - **Entry guard.** The top's entry asserts `k == e` (`e` a literal or a
//!   variable the loop never writes), every entry from outside comes by
//!   its true label and every return by its false one. Each return needs
//!   `k != k0`, and `k0 + i·d == k0` first at `i = 2^32 / gcd(d, 2^32)`:
//!   at most that many passes of the top (`d == 0`: one). So `from k == 0
//!   do k += 1; …` passes its top at most 2^32 times.
//! - **Exit guard.** A block on every iteration (every path from the top
//!   to a return passes it) jumps out of the loop when `k == e` is true
//!   (`e` as above), and `d` is odd. An odd step meets every word within
//!   2^32 iterations, so it meets `e`: at most 2^32 passes of the top,
//!   from any `k0`. (An even step need not meet it: no bound.)
//! - **Both literal.** An entry guard `k == L0` and an exit guard `k ==
//!   L1` on the same counter with an odd `d`: at pass `i` the exit sees
//!   `L0 + o + i·d` (`o` the counter's offset at the exit's jump), so the
//!   loop leaves at the first `i` with `L0 + o + i·d == L1`: at most `i +
//!   1` passes. `from k == 0 do k += 1; … until k == 5` passes its top 5
//!   times.
//!
//! These are the only rules, and each holds for every start store, so a
//! lifted function's loops are bounded over every store too: the
//! lifter's in-place loops (crates/recant-lift/src/inplace.rs) by their
//! iteration counter `k` (an entry guard forward, an exit guard backward),
//! at 2^32 passes. The lifter's unrolled loops (crates/recant-lift/src/unroll.rs)
//! are acyclic apart from the iteration marks.

pub mod bound;
pub mod graph;
pub mod plan;

use crate::interp::Site;
use crate::invert::Oriented;
use crate::ir::{Dir, FlagOp, Instr, Module, Proc};
pub use bound::writes;
pub use plan::{Plan, Step};

/// The event classes (module doc), in the order of [`Events`].
pub const CLASSES: [&str; 6] = [
    "data",
    "erased_bits",
    "fanouts",
    "parks",
    "memory",
    "control",
];

/// The bits one `burn` erases: one word.
pub const WORD_BITS: u64 = 32;

/// The index of `class` in [`CLASSES`].
pub fn class(name: &str) -> Option<usize> {
    CLASSES.iter().position(|c| *c == name)
}

/// Events by class, in the order of [`CLASSES`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Events(pub [u64; 6]);

impl Events {
    /// One event of class `k`.
    pub(crate) fn one(k: usize, n: u64) -> Events {
        let mut e = Events::default();
        e.0[k] = n;
        e
    }

    /// One block end.
    pub fn end() -> Events {
        Events::one(5, 1)
    }

    /// The sum, class by class (saturating: a count never wraps).
    pub fn plus(self, o: Events) -> Events {
        Events(std::array::from_fn(|k| self.0[k].saturating_add(o.0[k])))
    }

    /// The larger count of each class.
    pub fn max(self, o: Events) -> Events {
        Events(std::array::from_fn(|k| self.0[k].max(o.0[k])))
    }

    /// Is every class at most `o`'s?
    pub fn within(self, o: Events) -> bool {
        (0..6).all(|k| self.0[k] <= o.0[k])
    }

    /// The interpreter steps these events are (module doc).
    pub fn steps(self) -> u64 {
        let [data, bits, _, parks, memory, control] = self.0;
        data + bits / WORD_BITS + parks + memory + control
    }

    /// The events of one instruction as it runs, its callee's apart: a
    /// call is one `control`.
    pub fn of(i: Oriented<'_>) -> Events {
        let reads = |e: &crate::ir::Expr| {
            let mut n = 0;
            e.each_value(&mut |_| n += 1);
            n
        };
        match i {
            Oriented::Update { e, .. } => Events([1, 0, reads(e), 0, 0, 0]),
            Oriented::Swap { .. } => Events::one(0, 1),
            Oriented::Mem { addr, .. } => Events([0, 0, reads(addr), 0, 1, 0]),
            Oriented::Flag {
                op: FlagOp::Burn | FlagOp::Unburn,
                ..
            } => Events::one(1, WORD_BITS),
            Oriented::Flag { .. } => Events::one(3, 1),
            Oriented::Call { .. } => Events::end(),
        }
    }
}

/// A procedure of a module: an index of its table, or `None` for `main`.
pub type ProcId = Option<usize>;

/// Why a procedure has no worst case: the place and the cause.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unbounded {
    /// A loop with no proven bound: the conditional jump at `site` (a
    /// block's tail) can go back to the loop's top.
    Loop {
        /// The jump.
        site: Site,
    },
    /// The call at `site` is in a cycle of calls (recursion).
    Recursion {
        /// The call.
        site: Site,
        /// Its callee.
        callee: usize,
    },
    /// The call at `site` calls a procedure with no worst case.
    Callee {
        /// The call.
        site: Site,
        /// Its callee.
        callee: usize,
    },
    /// Bounded, but a count passes 2^64 − 1 events: the loop at `site`.
    Overflow {
        /// The loop's jump.
        site: Site,
    },
}

impl Unbounded {
    /// The place.
    pub fn site(&self) -> Site {
        match self {
            Unbounded::Loop { site }
            | Unbounded::Overflow { site }
            | Unbounded::Recursion { site, .. }
            | Unbounded::Callee { site, .. } => *site,
        }
    }

    /// The cause, in words, naming procedures from `m`.
    pub fn reason(&self, m: &Module) -> String {
        let name = |p: usize| m.procs.get(p).map_or("?", |p| p.name.as_str());
        match self {
            Unbounded::Loop { .. } => "a loop with no proven bound".to_string(),
            Unbounded::Overflow { .. } => "its worst case passes 2^64 - 1 events".to_string(),
            Unbounded::Recursion { callee, .. } => {
                format!("`{}` is in a cycle of calls (recursion)", name(*callee))
            }
            Unbounded::Callee { callee, .. } => {
                format!("it calls `{}`, which has no worst case", name(*callee))
            }
        }
    }
}

/// A procedure's worst case, or why it has none.
pub type Worst = Result<Events, Unbounded>;

/// The worst case of every procedure of a module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Costs {
    /// `main`'s.
    pub main: Worst,
    /// Each procedure's, in table order.
    pub procs: Vec<Worst>,
}

impl Costs {
    /// The worst case of `p`.
    pub fn of(&self, p: ProcId) -> &Worst {
        match p {
            None => &self.main,
            Some(i) => &self.procs[i],
        }
    }
}

/// The procedure `p` of `m`.
pub fn proc(m: &Module, p: ProcId) -> &Proc {
    match p {
        None => &m.main,
        Some(i) => &m.procs[i],
    }
}

/// The worst case of every procedure of `m` (module doc). `m` must be
/// well formed (`crate::wf::check`); a call of a missing procedure is
/// taken as a call of no events.
pub fn infer(m: &Module) -> Costs {
    let writes = writes(m);
    let mut memo: Vec<Option<Worst>> = vec![None; m.procs.len()];
    for i in 0..m.procs.len() {
        solve(m, i, &writes, &mut memo);
    }
    let procs: Vec<Worst> = memo
        .into_iter()
        .map(|w| w.unwrap_or(Ok(Events::default())))
        .collect();
    let main = worst_of(&m.main, &writes, &|q| procs.get(q).cloned());
    Costs { main, procs }
}

/// Solve procedure `i` and the procedures it calls, without recursion in
/// Rust: an explicit stack of procedures whose callees are not solved.
fn solve(m: &Module, i: usize, writes: &[Vec<bool>], memo: &mut [Option<Worst>]) {
    let mut stack = vec![i];
    let mut open = vec![false; memo.len()];
    while let Some(&p) = stack.last() {
        if memo[p].is_some() {
            stack.pop();
            continue;
        }
        open[p] = true;
        let mut pending = None;
        let mut cycle = None;
        for (site, q) in calls(&m.procs[p]) {
            match () {
                _ if q >= memo.len() || memo[q].is_some() => {}
                _ if open[q] => cycle = cycle.or(Some((site, q))),
                _ => pending = pending.or(Some(q)),
            }
        }
        if let Some((site, callee)) = cycle {
            memo[p] = Some(Err(Unbounded::Recursion { site, callee }));
            open[p] = false;
            stack.pop();
        } else if let Some(q) = pending {
            stack.push(q);
        } else {
            let w = worst_of(&m.procs[p], writes, &|q| memo.get(q).cloned().flatten());
            memo[p] = Some(w);
            open[p] = false;
            stack.pop();
        }
    }
}

/// The calls of `p`, with their sites.
fn calls(p: &Proc) -> impl Iterator<Item = (Site, usize)> + '_ {
    p.blocks.iter().enumerate().flat_map(|(b, blk)| {
        blk.body
            .iter()
            .enumerate()
            .filter_map(move |(k, i)| match i {
                Instr::Call { proc, .. } => Some((Site::Instr(b, k), *proc)),
                _ => None,
            })
    })
}

/// The worst case of `p`, given its callees' (`callee`: `None` for a
/// missing procedure) and the procedures' write sets.
fn worst_of(p: &Proc, writes: &[Vec<bool>], callee: &dyn Fn(usize) -> Option<Worst>) -> Worst {
    let own: Vec<[u64; 6]> = own_events(p, callee)?.iter().map(|e| e.0).collect();
    worst_over(p, writes, &own).map(Events)
}

/// The worst case of `p` with `own` the events of each block's pass (its
/// callees' included): the larger of its forward and backward plans', or
/// [`Unbounded`].
pub fn worst_over<const N: usize>(
    p: &Proc,
    writes: &[Vec<bool>],
    own: &[[u64; N]],
) -> Result<[u64; N], Unbounded> {
    let fwd = directed(p, writes, own, Dir::Forward)?;
    let bwd = directed(p, writes, own, Dir::Backward)?;
    Ok(std::array::from_fn(|k| fwd[k].max(bwd[k])))
}

/// The worst case of `p` run in direction `dir` alone (a count of
/// `u64::MAX` is a sum that saturated: [`Unbounded::Overflow`]).
fn directed<const N: usize>(
    p: &Proc,
    writes: &[Vec<bool>],
    own: &[[u64; N]],
    dir: Dir,
) -> Result<[u64; N], Unbounded> {
    let plan = Plan::new(p, dir, writes)?;
    let w = plan.worst(own);
    match w.contains(&u64::MAX) {
        true => Err(Unbounded::Overflow {
            site: plan.site().unwrap_or(Site::Head(0)),
        }),
        false => Ok(w),
    }
}

/// The worst case of the runs of `p` of `m` in direction `dir` alone, its
/// callees' worst cases (either way) from `costs`: at most `costs.of(p)`.
pub fn worst_in(m: &Module, costs: &Costs, p: ProcId, dir: Dir) -> Worst {
    let callee = |q: usize| costs.procs.get(q).cloned();
    let own: Vec<[u64; 6]> = own_events(proc(m, p), &callee)?
        .iter()
        .map(|e| e.0)
        .collect();
    directed(proc(m, p), &writes(m), &own, dir).map(Events)
}

/// Each block's events: its statements (a call with its callee's worst
/// case) and its end; the first call of an unbounded callee is the
/// procedure's reason.
fn own_events(p: &Proc, callee: &dyn Fn(usize) -> Option<Worst>) -> Result<Vec<Events>, Unbounded> {
    let mut out = Vec::with_capacity(p.blocks.len());
    for (b, blk) in p.blocks.iter().enumerate() {
        let mut e = Events::end();
        for (k, i) in blk.body.iter().enumerate() {
            e = e.plus(statement(i, Site::Instr(b, k), callee)?);
        }
        out.push(e);
    }
    Ok(out)
}

/// The events of statement `i` at `site`, its callee's worst case
/// included.
pub fn statement(i: &Instr, site: Site, callee: &dyn Fn(usize) -> Option<Worst>) -> Worst {
    let own = Events::of(Oriented::of(i, Dir::Forward));
    match i {
        Instr::Call { proc, .. } => match callee(*proc) {
            Some(Ok(c)) => Ok(own.plus(c)),
            Some(Err(_)) => Err(Unbounded::Callee {
                site,
                callee: *proc,
            }),
            None => Ok(own),
        },
        _ => Ok(own),
    }
}

/// Each statement's events in `p` of `m` under `costs` (its blame): every
/// instruction, a call with its callee's worst case, and every block's
/// end (at its tail), in block order.
pub fn statements(m: &Module, costs: &Costs, p: ProcId) -> Vec<(Site, Worst)> {
    let callee = |q: usize| costs.procs.get(q).cloned();
    let mut out = Vec::new();
    for (b, blk) in proc(m, p).blocks.iter().enumerate() {
        for (k, i) in blk.body.iter().enumerate() {
            let site = Site::Instr(b, k);
            out.push((site, statement(i, site, &callee)));
        }
        out.push((Site::Tail(b), Ok(Events::end())));
    }
    out
}

/// Where procedure `p` of `m` first goes over `limit` events of class
/// `k`, on the run that takes the most of them (forward first, then
/// backward): the statement (or block end) whose events take the running
/// count past `limit`, and that count. `None` when no run goes over, or
/// when `p` has no worst case.
pub fn over(m: &Module, costs: &Costs, p: ProcId, k: usize, limit: u64) -> Option<(Site, u64)> {
    let pr = proc(m, p);
    let callee = |q: usize| costs.procs.get(q).cloned();
    let own: Vec<[u64; 6]> = own_events(pr, &callee).ok()?.iter().map(|e| e.0).collect();
    let writes = writes(m);
    for dir in [Dir::Forward, Dir::Backward] {
        let path = Plan::new(pr, dir, &writes).ok()?.heaviest(&own, k);
        let mut sum = 0u64;
        for step in path {
            let b = match step {
                Step::Block(b) => b,
                // a loop's whole run at once, at its jump
                Step::Loop { site, events } => {
                    sum = sum.saturating_add(events);
                    if sum > limit {
                        return Some((site, sum));
                    }
                    continue;
                }
            };
            let blk = &pr.blocks[b];
            let mut steps: Vec<(Site, Worst)> = blk
                .body
                .iter()
                .enumerate()
                .map(|(j, i)| (Site::Instr(b, j), statement(i, Site::Instr(b, j), &callee)))
                .collect();
            // a backward run meets the statements in reverse order and
            // ends the block at its head
            let end = match dir {
                Dir::Forward => Site::Tail(b),
                Dir::Backward => {
                    steps.reverse();
                    Site::Head(b)
                }
            };
            steps.push((end, Ok(Events::end())));
            for (site, e) in steps {
                sum = sum.saturating_add(e.ok()?.0[k]);
                if sum > limit {
                    return Some((site, sum));
                }
            }
        }
    }
    None
}
