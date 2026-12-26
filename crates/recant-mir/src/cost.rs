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
#![doc = "  prices operand reads at the PISA-T level `[I]`. Each register a"]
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
//! - `io`: each crossing of the I/O horizon (#3 §3.5, PISA-T `IN_EXCH`
//!   and `OUT_COMMIT`): an `in_exch`, an `in_end` or an `out_commit`, or
//!   its inverse, which stops with `SHorizon` (`FlagOp::is_io`), the price
//!   table's `io` class. It counts crossings, not words or bits: a horizon
//!   statement that takes no word is one crossing too.
//!
//! So `data + erased_bits / 32 + parks + memory + control + io` is the
//! number of steps the interpreter counts (`recant_meter::Unit::Interp`).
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
#![doc = r"- **Both literal.** An entry guard `k == L0` and an exit guard
  `k == L1` share a counter. The first exit solves `i·d = L1 − L0 − o`
  modulo 2^32 for the exit offset `o`. A solution exists exactly when
  the gap is divisible by `gcd(d, 2^32)`. Its least nonnegative value
  gives `i + 1` passes. Otherwise the entry guard still bounds returns.
- **Unsigned interval.** Every return must pass a check in the same
  interval of width `w`. A constant stride of magnitude `s > 0` with
  `w + s ≤ 2^32` gives at most `ceil(w / s)` successful checks
  and one final pass. Alternatively, when the stride's order exceeds
  `w`, at most `w` distinct words pass before the check must fail.
"]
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
//! - and either one activation makes at most one self call (`plan.worst`
//!   at most 1), or a single self call inside a loop has an inductive
//!   slot-preservation summary (`crate::cost::preserves`,
//!   `crate::cost::summary`; else [`Refused::Tree`]).
//!
#![doc = r"A chain may instead use unsigned `k < L` guards covering all self
calls at a common offset. Steps may differ between call sites when
all move in one direction. The largest magnitude must fit the gap
outside the interval. The smallest bounds progress through it, with
one last activation for a failed check or the base case.

With the odd-step equality proof and one self call per path, the activation at"]
//! depth `j` sees `k0 + j·d + o` at its guard, and an odd step meets `L`
//! within `A = 2^32 / gcd(d, 2^32)` = 2^32 activations. Across `A`
//! activations, `A − 1` outer activations visit `2^32 − 1` distinct words
//! past every valid odd-step literal guard's false label, forcing
//! activation `A` onto each guard's true label (`(A − 1) · T + H_guard`
//! and `(A − 1) · T_to + H_avoid,guard`), while a deepest activation that
//! takes a guard's false label has depth at most `A − 1` (`(A − 2) · T +
//! H` and `(A − 2) · T_to + H_avoid`, #424, #430, #476; [`worst_dir`] has
//! the argument, and `crate::cost::loop_runs` splits loops holding a self
//! call per activation). So a base case that runs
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
//! guard. `rec_in_loop`'s `r` (#476, `crate::cost::preserves`,
//! `crate::cost::summary`) steps `d` by one past `d == 0` either way,
//! and an inductive summary across forward and backward runs proves that
//! every returning activation restores `d` and `k` (`from k == 0 … until
//! k == n; k -= n`). Forward, `d = 1` runs up to 2^32 leaf calls, while
//! `d ≥ 2` calls `r` on pass 1 with `k = 1` and stops at `from k == 0`.
//! Backward (`uncall r`), when `n == 0` and `k == 0`, pass 1 chains down
//! `d_0, …, 2, 1, 0` (`d = 1` completes 2^32 leaf calls and restores
//! `k = 0`), cannot exit `d = 2` on pass 1 (`k = 2^32 − 1 != 0`), and
//! stops immediately on pass 2's inner entry (`2^32 − 1 != n`).

pub mod blame;
pub mod bound;
mod chains;
pub mod graph;
mod joint;
mod loop_runs;
pub mod plan;
mod preserves;
pub mod recur;
mod solve;
mod summary;
mod window;

use crate::interp::Site;
use crate::invert::Oriented;
use crate::ir::{Dir, FlagOp, Module, Proc};
pub use blame::{over, statements};
pub use bound::{proc_writes, writes};
pub use joint::Joint;
pub use plan::{Plan, Step};
pub use solve::{infer, statement, under, worst_dir, worst_in, worst_over, worst_self};
pub(crate) use solve::{infer_by, own_events, worst_dimensions};

/// Bits per R-MIR machine word (checked at compile time against `recant_energy::WORD_BITS`).
pub const WORD_BITS: u64 = 32;

/// The event classes (module doc), in the order of [`Events`].
pub const CLASSES: [&str; 7] = [
    "data",
    "erased_bits",
    "fanouts",
    "parks",
    "memory",
    "control",
    "io",
];

/// The number of event classes: the length of [`CLASSES`] and of [`Events`].
pub const CLASS_COUNT: usize = CLASSES.len();

const DATA: usize = 0;
const ERASED_BITS: usize = 1;
const FANOUTS: usize = 2;
const PARKS: usize = 3;
const MEMORY: usize = 4;
const CONTROL: usize = 5;
const IO: usize = 6;

/// The index of `class` in [`CLASSES`].
pub fn class(name: &str) -> Option<usize> {
    CLASSES.iter().position(|c| *c == name)
}

/// Events by class, in the order of [`CLASSES`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Events(pub [u64; CLASS_COUNT]);

impl Events {
    /// One event of class `k`.
    pub(crate) fn one(k: usize, n: u64) -> Events {
        let mut e = Events::default();
        e.0[k] = n;
        e
    }

    /// One block end.
    pub fn end() -> Events {
        Events::one(CONTROL, 1)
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
        (0..CLASS_COUNT).all(|k| self.0[k] <= o.0[k])
    }

    /// The interpreter steps these events are (module doc).
    pub fn steps(self) -> u64 {
        let [data, bits, _, parks, memory, control, io] = self.0;
        [data, bits / WORD_BITS, parks, memory, control, io]
            .into_iter()
            .fold(0, u64::saturating_add)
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
            Oriented::Update { e, .. } => Events::one(DATA, 1).plus(Events::one(FANOUTS, reads(e))),
            Oriented::Swap { .. } => Events::one(DATA, 1),
            Oriented::Mem { addr, .. } => {
                Events::one(MEMORY, 1).plus(Events::one(FANOUTS, reads(addr)))
            }
            Oriented::Flag {
                op: FlagOp::Burn | FlagOp::Unburn,
                ..
            } => Events::one(ERASED_BITS, WORD_BITS),
            Oriented::Flag { op, .. } if op.is_io() => Events::one(IO, 1),
            Oriented::Flag { .. } => Events::one(PARKS, 1),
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
    #[doc = "No supported guard covers every path to a self call."]
    Guard,
    #[doc = "The counter steps do not establish progress under the covering guards."]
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
                "no common odd step past an equality or monotone strides within a guarded window"
            }
            Refused::Tree => "one activation can make two self calls (a tree, not a chain)",
        }
    }
}

/// A procedure's worst case, or why it has none.
pub type Worst<T = Events> = Result<T, Unbounded>;

/// The worst case of every procedure of a module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Costs<T = Events> {
    /// `main`'s.
    pub main: Worst<T>,
    /// Each procedure's, in table order.
    pub procs: Vec<Worst<T>>,
}

impl<T> Costs<T> {
    /// The worst case of `p`.
    pub fn of(&self, p: ProcId) -> &Worst<T> {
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
