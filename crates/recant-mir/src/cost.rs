//! The worst-case event counts of each procedure (#390, slice 1 of #24;
//! the loop rules #394, slice 2; the recursion rule #417, slice 3): inferred from the R-MIR program, with no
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
//!   **No price per fanout can hold for it** (#417). The core model
//!   prices operand reads at the PISA-T level, [I]: each register a
//!   decoded word names
//!   (`Events::id_reads`) and each read-only operand WB uncomputes
//!   (`wb_uncomputes`) pulses its row's 32 + 2 read stages
//!   (`recant_core_model::front::READ_SE`). An R-MIR fanout count does
//!   not fix that count: an update by a literal reads its own register
//!   and has no fanout, a deep expression's temporaries and a spill's
//!   exchanges read more, and a loop's tests read with no fanout. Measured
//!   on the PISA-T worst cases (crates/recant-cli/tests/cli/cost_pisa.rs):
//!   `assert_call.rc` has 0 fanouts and 81 operand reads, so no price per
//!   fanout bounds it; among the others the reads per fanout go from 2.7
//!   (the lifted `suite::bits::flp2`, 95 for 35) to 2.8·10^11
//!   (`nested_loops.rc`, its loops' tests). So
//!   the read count is PISA-T's: its worst case counts operand reads as
//!   one of its kinds (the test's `weigh`), within every core run. The
//!   recant-energy table prices only the steps `recant profile` counts (a
//!   class priced and not counted is refused: `recant_energy::priced`),
//!   and a read is no R-MIR step, so `fanouts` stays a count with no
//!   price, a sign for an agent of how much its expressions read.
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
//!   (recursion) but a self call the recursion rule bounds. So is a
//!   procedure whose worst case passes 2^64 − 1 events (`Overflow`). The
//!   reason names the place. No guessed number is ever given.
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
//!
//! **Under the entry contract** ([`under`], #440). A lifted program's
//! contract starts it from the inputs with 0 in every other variable
//! (crates/recant-lift/src/consume.rs). From there an in-place loop's
//! counter phi starts at its constant, and the lifter states the pass
//! count it reads from the IR (crates/recant-lift/src/trips.rs; recant-smt's
//! `lift_trips` certificate proves it, an opt-in Z3 test). [`under`] is
//! `main`'s worst case with each such loop at its stated count: a second
//! figure beside the general one, which holds from every store. The lock
//! keeps both (`energy.lock`'s second column); budgets and the ratchet
//! read the general one. A backward run under the contract starts at a
//! forward run's end and is that run reversed, so the forward plan
//! bounds it too.
//!
//! **The recursion rule** (`crate::cost::recur`). A *self call* of `p` is
//! a `call p` in `p` (in a run either way it runs `p` the same way as its
//! caller); a longer cycle of calls stays [`Unbounded::Recursion`]. In
//! the run's direction, `p`'s self calls are bounded when (each condition
//! that fails is the [`Refused`] of [`Unbounded::SelfCall`], with the
//! direction, and whether the other direction is bounded):
//! - `p` makes no `uncall p` ([`Refused::Uncall`]);
//! - a *guard*, a block whose jump is `k == L` (`L` a literal), is on
//!   every path to a self call, which passes it by its false label (cut
//!   that label's jumps and no self call is reached: [`Refused::Guard`]);
//! - `k`'s offset from its word at `p`'s start is the same on every path
//!   to each self call (`d`, the step: the same at every self call),
//!   changed only by literals as for a counter, and `d` is odd
//!   ([`Refused::Step`]). Its offset at the guard's jump (`o`) is then
//!   known too: every path to a self call passes the guard, so a word not
//!   known there is not known at the self call;
//! - and no run of one activation makes two self calls (the plan's most
//!   self calls on a path is at most 1: [`Refused::Tree`]).
//!
//! Then the activation at depth `j` sees `k0 + j·d + o` at its guard, and
//! an odd step meets `L` within 2^32 activations; the activation that
//! meets it makes no self call. So a run is one chain of at most `A =
//! 2^32 / gcd(d, 2^32)` = 2^32 activations, all but the last through a
//! self call, and its worst case is `(A − 1) · T + H` (#424): `T` the
//! most events of one activation that passes a self call (counted as one
//! `control`), `H` the most of an activation that makes none (#430; or,
//! for a run that stops in its deepest activation, `(A − 1) · T_to +
//! H_avoid`: [`worst_dir`] has the argument). So a base case that runs
//! once counts once: `base_heavy` (crates/recant-cli/tests/cost/
//! base_heavy.rc) is `2 · (2^32 − 1) + 4` updates, not `4 · 2^32`. **A
//! value fact across the self call** (#430, `crate::cost::chains`): a
//! store variable that no statement of `p` touches keeps its word through
//! the whole run, so a fork whose condition reads only such variables
//! goes the same way in every activation and on every pass. The worst
//! case is the most of the form over the ways those forks go, each with
//! the paths that go that way: `arm_heavy` is its true worst case, `2 ·
//! (2^32 − 1)` (`b` is never touched, and with `b != 0` the chain has one
//! activation). A variable written and undone in one block is touched
//! (arm_written.rc: the inner activation sees the other word). A tree (a
//! path of one activation with two self calls) stays refused
//! ([`Refused::Tree`]): the rule's facts (a counter, a guard, the plan's
//! paths) let every activation take that
//! path, and from `k = 2^32 − 1` the guard stops the nesting only at
//! depth 2^32 − 1, so a bound from them is 2^(2^32) − 1 activations, each
//! at least one `control`: past 2^64 − 1 (rec_twice.rc makes 2^(j + 1) −
//! 1 from `k = j`). Its blame (`crate::cost::blame`) follows the
//! same run: each statement's figure is its events times its passes in
//! it (a loop's statements as the loop's run counts them), so the figures
//! of the statements on its two paths (`T`'s and `H`'s) add up to the
//! worst case; a statement off both keeps one pass's events and is not in
//! that sum. A budget is refused exactly when the worst case is over it.
//! The rule holds for every start store, and in each direction alone:
//! `fib` (spec/lang/examples/fibonacci.rc) is bounded forward (`n` one
//! less at each self call, past `n == 0`), but its backward run's guard
//! is `x1 == x2`, no counter, and from `(x1, x2) = (1, 3)` the pairs its
//! nested uncalls see are never equal (not mod 8, so not mod 2^32): no
//! bound backward, so `fib` stays unbounded, refused backward for its
//! guard. `rec_in_loop`'s `r` steps
//! `d` by one past `d == 0` either way, but its loop's counter `k` is
//! written by the self call in it, so no loop rule bounds the loop, and
//! the self call is on every pass of the loop (up to 2^32 in one
//! activation: a tree to the plan). Its runs are small: an activation
//! that returns leaves `k` as it came (its loop asserts `k == 0` on entry,
//! ends at `k == n`, and `k -= n` gives 0), so with `d = 1` the inner
//! calls all take the base case, and with `d ≥ 2` the first inner call
//! enters its loop with `k = 1` and stops (`SAssert`). So a run has at
//! most two levels; the heaviest is `d = 1, n = 0`: 2^32 passes, each 4
//! updates and a leaf activation. But no fact of one variable carries
//! this: the inner entry does not see `k ≥ 1` on every pass (with `n = 0`
//! pass 2^32 calls `r` with `k = 0`, the counter wrapped), and only
//! `d − 1 == 0` makes that call safe. The bound needs a fact of two
//! variables across the self call (`d` as it came, and `k` on the first
//! pass), proven by induction over the activations that return: a
//! summary of `r`, not a counter and a guard (#424).

pub mod blame;
pub mod bound;
mod chains;
pub mod graph;
mod joint;
pub mod plan;
pub mod recur;

use crate::interp::Site;
use crate::invert::Oriented;
use crate::ir::{Dir, FlagOp, Instr, Module, Proc};
pub use blame::{over, statements};
pub use bound::writes;
pub use joint::Joint;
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

    /// Each class `n` times (saturating).
    pub fn times(self, n: u64) -> Events {
        Events(self.0.map(|x| x.saturating_mul(n)))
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
    /// The self call at `site` (the first) is one the recursion rule does
    /// not bound: in direction `dir`, for `why` (`other`: the other
    /// direction is bounded).
    SelfCall {
        /// The first self call.
        site: Site,
        /// The direction the rule refuses.
        dir: Dir,
        /// The condition that fails.
        why: Refused,
        /// The other direction is bounded.
        other: bool,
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
            | Unbounded::SelfCall { site, .. }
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
            Unbounded::SelfCall {
                dir, why, other, ..
            } => {
                let run = match dir {
                    Dir::Forward => "forward",
                    Dir::Backward => "backward (an uncall)",
                };
                let bounded = match (other, dir) {
                    (true, Dir::Backward) => "bounded forward; ",
                    (true, Dir::Forward) => "bounded backward; ",
                    (false, _) => "",
                };
                format!(
                    "its self call is unbounded: {bounded}{run}, {}",
                    why.words()
                )
            }
            Unbounded::Callee { callee, .. } => {
                format!("it calls `{}`, which has no worst case", name(*callee))
            }
        }
    }
}

/// The condition of the recursion rule (module doc) that a self call
/// fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The procedure uncalls itself (it runs the other way).
    Uncall,
    /// No guard `k == L` that every self call passes by its false label.
    Guard,
    /// Past each such guard, the counter's step at the self calls is not
    /// one odd literal.
    Step,
    /// One activation can make two self calls: a tree, not a chain.
    Tree,
}

impl Refused {
    /// The condition, in words.
    pub fn words(self) -> &'static str {
        match self {
            Refused::Uncall => "it uncalls itself, which runs it the other way",
            Refused::Guard => {
                "no guard `k == L` (L a literal) that every self call passes by its false label"
            }
            Refused::Step => {
                "the counter of each guard does not step by the same odd literal at every self call"
            }
            Refused::Tree => "one activation can make two self calls (a tree, not a chain)",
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
    let main = worst_of(&m.main, None, &writes, &|q| procs.get(q).cloned());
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
                // a self call: the recursion rule's (`worst_of`)
                _ if q == p || q >= memo.len() || memo[q].is_some() => {}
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
            let w = worst_of(&m.procs[p], Some(p), writes, &|q| {
                memo.get(q).cloned().flatten()
            });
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

/// The worst case of `p`, procedure `me` of the table (`None`: `main`),
/// given its callees' (`callee`: `None` for a missing procedure, and for
/// `p` itself, whose self calls the recursion rule bounds) and the
/// procedures' write sets.
fn worst_of(
    p: &Proc,
    me: ProcId,
    writes: &[Vec<bool>],
    callee: &dyn Fn(usize) -> Option<Worst>,
) -> Worst {
    let own: Vec<[u64; 6]> = own_events(p, callee)?.iter().map(|e| e.0).collect();
    let me = me.map(|i| (i, Dir::Forward));
    worst_self(p, me, writes, &own).map(Events)
}

/// The worst case of `p` with `own` the events of each block's pass (its
/// callees' included): the larger of its forward and backward plans', or
/// [`Unbounded`].
pub fn worst_over<const N: usize>(
    p: &Proc,
    writes: &[Vec<bool>],
    own: &[[u64; N]],
) -> Result<[u64; N], Unbounded> {
    worst_self(p, None, writes, own)
}

/// [`worst_over`] for `p` that may call itself: `me` names its self calls
/// (`(i, d)`: a call of procedure `i` in direction `d`, the same code run
/// the same way), and `own` leaves their callee out (the recursion rule
/// counts each activation once).
pub fn worst_self<const N: usize>(
    p: &Proc,
    me: Option<(usize, Dir)>,
    writes: &[Vec<bool>],
    own: &[[u64; N]],
) -> Result<[u64; N], Unbounded> {
    let fwd = worst_dir(p, me, writes, own, Dir::Forward);
    let bwd = worst_dir(p, me, writes, own, Dir::Backward);
    match (fwd, bwd) {
        (Ok(f), Ok(b)) => Ok(std::array::from_fn(|k| f[k].max(b[k]))),
        // the rule's reason says whether the other direction is bounded
        (Err(Unbounded::SelfCall { site, dir, why, .. }), other)
        | (other @ Ok(_), Err(Unbounded::SelfCall { site, dir, why, .. })) => {
            Err(Unbounded::SelfCall {
                site,
                dir,
                why,
                other: other.is_ok(),
            })
        }
        (Err(u), _) | (_, Err(u)) => Err(u),
    }
}

/// [`worst_self`] for runs in direction `dir` alone (a count of
/// `u64::MAX` is a sum that saturated: [`Unbounded::Overflow`]). With self
/// calls, the recursion rule's chain of at most `A` activations, each
/// making at most one self call, for each class the larger of `(A − 1)
/// · T + H` and `(A − 1) · T_to + H_avoid`. Over the plan's nodes (a loop
/// one node, its whole run), the callee of a self call left out:
/// - `T`: the most events of a path through a node that holds a self
///   call;
/// - `T_to`: the most of a path that ends at the first such node (counted
///   whole);
/// - `H`: the most of a path that passes no block with a self call
///   outside a loop and ends at a block with no jump (the activation's
///   end);
/// - `H_avoid`: the same, ended anywhere.
///
/// Each is the least of the full plan's and the plan of the way the
/// frozen forks go (`crate::cost::chains`), and the worst case is the
/// most over the ways: a run's frozen forks go one way in all its
/// activations.
///
/// It bounds every run in direction `dir`. A run of `k` activations
/// (`1 ≤ k ≤ A`, the chain's bound) is one chain, activation `j + 1`
/// called by activation `j`'s self call: each activation makes at most
/// one self call, so once its self call returns it makes no other. The
/// activation that meets the guard is at depth at most `A − 1` and makes
/// no self call; so an activation whose path reaches a self call's block
/// (past the guard's false label) is at depth at most `A − 2`. Three
/// cases cover every run:
/// 1. It ends: activations `1 … k − 1` each take a path through their self
///    call (at most `T`) and the last returns with no self call (at most
///    `H`): `(k − 1) · T + H`.
/// 2. It stops after the deepest activation `k` returned, in activation
///    `j < k`: the activations above `j` are inside their self calls (at
///    most `T_to ≤ T` each), `j` on a path through its self call (at most
///    `T`), `j + 1 … k − 1` took `T` and `k` took `H`: at most `(k − 1) ·
///    T + H`.
/// 3. It stops in its deepest activation `k`: the `k − 1` above are inside
///    their self calls (at most `T_to` each). If `k`'s path is in a self
///    call's block, `k ≤ A − 1` and its path is at most `T_to`, so the run
///    is at most `(A − 1) · T_to ≤ (A − 1) · T`; else its path passes no
///    such block outside a loop, at most `H_avoid`: `(A − 1) · T_to +
///    H_avoid`.
///
/// A self call inside a loop is no exception: a run of the loop that holds
/// it passes the loop's node, whose weight bounds its whole run. Each
/// figure is at most the longest path's, so the form is at most the old
/// `A · H` (#424: a base case that runs once is no longer counted `A`
/// times; #430: the last activation makes no self call).
pub fn worst_dir<const N: usize>(
    p: &Proc,
    me: Option<(usize, Dir)>,
    writes: &[Vec<bool>],
    own: &[[u64; N]],
    dir: Dir,
) -> Result<[u64; N], Unbounded> {
    let chain = match me {
        Some(me) => recur::chain(p, me, writes, dir)?,
        None => None,
    };
    let plan = Plan::new(p, dir, writes)?;
    let mut w = plan.worst(own);
    let site = chain.map(|c| c.site).or(plan.site());
    if let (Some(c), Some((i, _))) = (chain, me) {
        let calls = recur::calls_by_block(p, i);
        // two self calls in one activation make a tree, not a chain
        if plan.worst(&calls)[0] > 1 {
            return Err(Unbounded::SelfCall {
                site: c.site,
                dir,
                why: Refused::Tree,
                other: false,
            });
        }
        let chains = chains::Chains::new(p, i, writes, dir, c.activations, plan);
        let runs = chains.worst(own);
        w = std::array::from_fn(|k| runs[k].events);
    }
    match w.contains(&u64::MAX) {
        true => Err(Unbounded::Overflow {
            site: site.unwrap_or(Site::Head(0)),
        }),
        false => Ok(w),
    }
}

/// `main`'s worst case over the runs under a lifted program's entry
/// contract (#440, module doc): `caps` holds `(k, n)` for each loop whose
/// pass count the lifter states (`recant_lift::trips`), `k` the store
/// index of its counter. Each loop that tests `k` (the loop and its mirror
/// in the uncompute half) runs at most `n` passes; every other loop keeps
/// its rules' bound. `costs` gives the callees'. The forward plan alone:
/// a backward run under the contract starts at a forward run's end and
/// is that run reversed, with the same events (an instruction's inverse
/// has the instruction's events).
pub fn under(m: &Module, costs: &Costs, caps: &[(usize, u64)], joints: &[Joint]) -> Worst {
    let callee = |q: usize| costs.procs.get(q).cloned();
    let own: Vec<[u64; 6]> = own_events(&m.main, &callee)?.iter().map(|e| e.0).collect();
    let plan = Plan::capped_joint(&m.main, Dir::Forward, &writes(m), caps, joints)?;
    let e = plan.worst(&own);
    match e.contains(&u64::MAX) {
        true => Err(Unbounded::Overflow {
            site: plan.site().unwrap_or(Site::Head(0)),
        }),
        false => Ok(Events(e)),
    }
}

/// The worst case of the runs of `p` of `m` in direction `dir` alone, its
/// callees' worst cases (either way) from `costs`: at most `costs.of(p)`.
pub fn worst_in(m: &Module, costs: &Costs, p: ProcId, dir: Dir) -> Worst {
    let callee = |q: usize| match Some(q) == p {
        true => None,
        false => costs.procs.get(q).cloned(),
    };
    let own: Vec<[u64; 6]> = own_events(proc(m, p), &callee)?
        .iter()
        .map(|e| e.0)
        .collect();
    let me = p.map(|i| (i, Dir::Forward));
    worst_dir(proc(m, p), me, &writes(m), &own, dir).map(Events)
}

/// Each block's events: its statements (a call with its callee's worst
/// case) and its end; the first call of an unbounded callee is the
/// procedure's reason.
pub(crate) fn own_events(
    p: &Proc,
    callee: &dyn Fn(usize) -> Option<Worst>,
) -> Result<Vec<Events>, Unbounded> {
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
