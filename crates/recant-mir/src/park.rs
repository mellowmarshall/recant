//! The park-flag check (slice 1 of the charge check, #11 and #350): it
//! rules out, before any run, every `SParked` stop of a checked module.
//!
//! **The flags.** Each value has a flag at each place of its block: live,
//! parked at the peak, or parked NullZero (core.bend `StCon`,
//! `StPark{False}`, `StPark{True}`; `interp::Cell::park`). A head gives
//! its values the flags its link passed, in store order; an instruction
//! gives its result a flag from its source's; a tail passes its values'
//! flags on. The rules are core.bend's run-time checks, made static
//! (spec/core/README.md, R-PARK, R-EXCH, R-MXOR, R-BURN, design point 5):
//!
//! - an update, a swap and `<=> m[e]`, `^= m[e]` need their source, and
//!   every value their expression or address reads, live; so does `burn`,
//!   and an `if` condition or exit assertion and a loop entry assertion or
//!   exit condition need every value they read live (`parked-access`);
//! - `park x`, `parkz x` need `x` live (`park-parked`); `wake x`, `wakez x`
//!   need `x` parked in the same mode (`wake-live`, `wake-mode`);
//! - `unburn`, which only an inverted module has, needs its value live as
//!   `burn` does (it stops with `SHorizon` whatever the flag, so this is
//!   stricter than the run, and keeps a procedure's backward walk the
//!   mirror of its forward one).
//!
//! **Joins, loops, calls, ends.** The flags at a place do not depend on
//! the path to it:
//!
//! - an `if`'s two arms must leave the same flags at the join
//!   (`join-flags`);
//! - a loop's top must have the same flags on a return as on entry
//!   (`loop-flags`): the flags are a finite state with equality at the top,
//!   so the walk meets the top once from the entry and compares the back
//!   edge's flags, and needs no further iteration;
//! - each procedure has a summary for `call` and one for `uncall` (its
//!   backward walk): for each variable, the flag it needs at the start (or
//!   none, when the procedure never looks at it) and the flag it ends with
//!   (a fixed one, or the start flag of a variable it never looked at). A
//!   call checks the flags it passes against the summary of its direction
//!   (`call-flags`), so `uncall` uses the inverted summary. The summaries
//!   are a fixed point over the procedure table (recursion included),
//!   computed from the identity. The backward walks are checked too: a
//!   procedure whose inverse would stop is refused even when its forward
//!   walk is clean (procedures that uncall each other);
//! - `main` starts with every variable live and must end so (`end-parked`):
//!   a run line's store has no flags (`interp::run` gives every variable
//!   live), and a backward run starts from the end with every variable live.
//!   A procedure other than `main` may end with a parked variable; its
//!   summary carries the flag to the caller.
//!
//! A module this check accepts never stops with `SParked`, forward or
//! backward, from a store with every variable live (tests/park.rs). `SNull`
//! depends on the words and stays a run-time stop.
//!
//! The check runs on R-MIR, not on the syntax tree, because lifted
//! programs (crates/recant-lift) and optimized ones reach R-MIR without a
//! tree; a lowered program maps each fault back to its source through the
//! lowering's [`SourceMap`].

use crate::interp::Site;
use crate::ir::Dir;
use crate::lower::SourceMap;
use crate::wf::{Checked, CheckedFlow, CheckedLinks};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::fmt;

mod charge;
mod walk;

use charge::Access;
pub use charge::ChargeState;

/// A flag: `None` live, `Some(z)` parked (`z` true: NullZero), as
/// `interp::Cell::park`.
pub type Flag = Option<bool>;

/// What a procedure needs of a variable's flag at its start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// Any flag: the procedure never looks at it.
    Any,
    /// This flag.
    Is(Flag),
}

/// The flag a variable has at a procedure's end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gives {
    /// This flag.
    Is(Flag),
    /// The start flag of this variable, which the procedure never looked at.
    Keeps(usize),
}

/// A procedure's flags in one direction: what it needs at its start and
/// what it gives at its end, per variable in store order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    /// The start.
    pub needs: Vec<Need>,
    /// The end.
    pub gives: Vec<Gives>,
    access: Vec<Access>,
}

impl Summary {
    /// The summary of a procedure that looks at no flag.
    fn identity(n: usize) -> Summary {
        Summary {
            needs: vec![Need::Any; n],
            gives: (0..n).map(Gives::Keeps).collect(),
            access: vec![Access::Idle; n],
        }
    }
}

/// The summaries of the procedure table, for `call` and for `uncall`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sums {
    /// `call`: each procedure walked forward.
    pub call: Vec<Summary>,
    /// `uncall`: each procedure walked backward.
    pub uncall: Vec<Summary>,
}

impl Sums {
    /// The summary of `proc` run in direction `dir`.
    pub fn of(&self, dir: Dir, proc: usize) -> &Summary {
        match dir {
            Dir::Forward => &self.call[proc],
            Dir::Backward => &self.uncall[proc],
        }
    }
}

/// Per-instruction park flags of one block in store order: entry at index 0
/// and post-instruction flags for `body[k]` at index `k + 1`.
pub type BlockFlags = Vec<Vec<Flag>>;

/// Forward park-flag trace of a checked module's `main`, produced by
/// [`trace_main`].
///
/// `blocks[b]` is `Some(states)` when block `b` of `main` is reachable from
/// `begin`, with `states.len() == main.blocks[b].body.len() + 1`: `states[0]`
/// is the store's park flags on block entry and `states[k + 1]` is the store's
/// park flags immediately after `main.blocks[b].body[k]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trace {
    /// Settled `call`/`uncall` summaries of the procedure table.
    pub sums: Sums,
    /// Per-block park-flag states of `main` in store order (`None` when unreachable).
    pub blocks: Vec<Option<BlockFlags>>,
}

/// One violation: its code, where it is and what it says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    /// The code (family `R-CHG`).
    pub code: Code,
    /// The procedure (`None`: `main`).
    pub proc: Option<usize>,
    /// The place in the procedure.
    pub site: Site,
    /// The procedure's name.
    pub name: String,
    /// The explanation.
    pub message: String,
}

impl Fault {
    /// The diagnostic of a lowered program: the span is the one `map`
    /// gives the site (the statement, the condition or assertion, or the
    /// procedure's name).
    pub fn diagnostic(&self, map: &SourceMap) -> Diagnostic {
        let span = map
            .at(self.proc, self.site)
            .map_or(Span::point(0), |s| s.span);
        Diagnostic {
            code: self.code,
            span,
            message: self.message.clone(),
            expected: Vec::new(),
        }
    }
}

/// Without a source (a lifted program) there is no line: the code, the
/// procedure, the R-MIR site and the message.
impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let at = match self.site {
            Site::Instr(b, k) => format!("block {b}, instruction {k}"),
            Site::Head(b) => format!("block {b}, head"),
            Site::Tail(b) => format!("block {b}, tail"),
        };
        let (id, name) = (self.code.id(), self.code.name());
        write!(f, "{id} {name}: {} {at}: {}", self.name, self.message)
    }
}

/// The most rounds of the summaries' fixed point beyond the table's size
/// (a call chain settles in its depth plus one; recursion in a few more).
const EXTRA_ROUNDS: usize = 8;

/// One round of the summaries' fixed point: each procedure walked forward
/// (its `call` summary) and backward (its `uncall` summary) with `sums`.
pub fn round(c: &Checked, sums: &Sums) -> Sums {
    round_with_faults(c, sums).0
}

fn round_with_faults(
    c: &impl CheckedFlow,
    sums: &Sums,
) -> (Sums, Vec<Vec<Fault>>, Vec<Vec<Fault>>) {
    let np = c.module().procs.len();
    let mut call = Vec::with_capacity(np);
    let mut uncall = Vec::with_capacity(np);
    let mut fwd_faults = Vec::with_capacity(np);
    let mut bwd_faults = Vec::with_capacity(np);
    for p in 0..np {
        let (ff, fs) = walk::proc(c, Some(p), Dir::Forward, sums);
        call.push(fs);
        fwd_faults.push(ff);
    }
    for p in 0..np {
        let (bf, bs) = walk::proc(c, Some(p), Dir::Backward, sums);
        uncall.push(bs);
        bwd_faults.push(bf);
    }
    (Sums { call, uncall }, fwd_faults, bwd_faults)
}

/// The summaries of `c`'s procedure table: the fixed point from the
/// identity, and the procedures whose summary (for `call` or `uncall`)
/// still changed in the last round (none when it settled: then one more
/// [`round`] gives the same summaries).
pub fn summaries(c: &Checked) -> (Sums, Vec<usize>) {
    let (sums, moved, _) = summaries_settled(c);
    (sums, moved)
}

type SettledFaults = (Vec<Vec<Fault>>, Vec<Vec<Fault>>);

fn summaries_settled(c: &impl CheckedFlow) -> (Sums, Vec<usize>, Option<SettledFaults>) {
    let m = c.module();
    let (n, np) = (m.vars.len(), m.procs.len());
    let mut sums = Sums {
        call: vec![Summary::identity(n); np],
        uncall: vec![Summary::identity(n); np],
    };
    let mut moved = Vec::new();
    let mut settled = None;
    for _ in 0..np + EXTRA_ROUNDS {
        let (next, fwd_faults, bwd_faults) = round_with_faults(c, &sums);
        moved = (0..np)
            .filter(|&p| next.call[p] != sums.call[p] || next.uncall[p] != sums.uncall[p])
            .collect();
        sums = next;
        if moved.is_empty() {
            settled = Some((fwd_faults, bwd_faults));
            break;
        }
    }
    (sums, moved, settled)
}

/// The faults of the backward walks (every procedure, then `main` from
/// every variable live at its end) with the settled summaries: the walks
/// the `uncall` summaries rest on.
pub fn mirror(c: &Checked) -> Vec<Fault> {
    backward(c, &summaries(c).0)
}

/// [`mirror`] with the summaries `sums`. `main`'s walk (from every
/// variable live at its end, as `recant run --backward` starts) is kept
/// although no test has a fault that only it finds: in every generated
/// program so far, a fault there came with one in a procedure's backward
/// walk. It states the rule for `main` directly instead of resting on that.
fn backward(c: &impl CheckedFlow, sums: &Sums) -> Vec<Fault> {
    let np = c.module().procs.len();
    (0..np)
        .map(Some)
        .chain([None])
        .flat_map(|p| walk::proc(c, p, Dir::Backward, sums).0)
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MainMode {
    Check,
    Trace,
    Barriers,
}

fn check_with(c: &impl CheckedFlow, mode: MainMode) -> Result<Option<Trace>, Vec<Fault>> {
    let m = c.module();
    let (sums, moved, settled) = summaries_settled(c);
    let mut faults = Vec::new();
    let mut settled_bwd = None;
    if let Some((fwd_faults, bwd_faults)) = settled {
        for ff in fwd_faults {
            faults.extend(ff);
        }
        settled_bwd = Some(bwd_faults);
    } else {
        for (p, proc_def) in m.procs.iter().enumerate() {
            faults.extend(walk::proc(c, Some(p), Dir::Forward, &sums).0);
            if moved.contains(&p) {
                faults.push(Fault {
                    code: Code::CallFlags,
                    proc: Some(p),
                    site: Site::Head(c.proc_flow(Some(p)).begin),
                    name: proc_def.name.clone(),
                    message:
                        "the park flags of this recursive procedure do not settle: its calls of \
                              itself see other flags at each round of the summary"
                            .to_string(),
                });
            }
        }
    }
    let blocks = match mode {
        MainMode::Trace => {
            let (main_faults, blocks) = walk::main_forward(c, &sums);
            faults.extend(main_faults);
            Some(blocks)
        }
        MainMode::Barriers => {
            let (main_faults, blocks) = walk::main_barriers(c, &sums);
            faults.extend(main_faults);
            Some(blocks)
        }
        MainMode::Check => {
            faults.extend(walk::proc(c, None, Dir::Forward, &sums).0);
            None
        }
    };
    if faults.is_empty() {
        faults = match settled_bwd {
            Some(bwd_faults) => bwd_faults
                .into_iter()
                .flatten()
                .chain(walk::proc(c, None, Dir::Backward, &sums).0)
                .collect(),
            None => backward(c, &sums),
        };
        for f in &mut faults {
            let run = match f.proc {
                Some(_) => format!("the inverse of `{}`, which an `uncall` runs", f.name),
                None => format!("the backward run of `{}` (`recant run --backward`)", f.name),
            };
            f.message = format!(
                "in {run} (its statements run backward, `call` and `uncall` swapped): {}",
                f.message
            );
        }
    }
    match faults.is_empty() {
        true => Ok(blocks.map(|blocks| Trace { sums, blocks })),
        false => Err(faults),
    }
}

/// Check `c`: every procedure walked forward with the settled summaries,
/// then `main` from every variable live. When those find no fault, the
/// backward walks ([`mirror`]) too: most of their faults mirror a forward
/// one, but not all (procedures that uncall each other: one's forward
/// walk uses the other's `uncall` summary, whose walk is backward). The
/// faults are in the order the walks find them: the table's procedures,
/// then `main`.
pub fn check(c: &Checked) -> Result<(), Vec<Fault>> {
    check_with(c, MainMode::Check).map(|_| ())
}

/// Check `c` (with the same rules and faults as [`check`]) and return the
/// settled procedure summaries and forward per-instruction park flags of
/// `main` ([`Trace`]).
pub fn trace_main(c: &Checked) -> Result<Trace, Vec<Fault>> {
    check_with(c, MainMode::Trace).map(|t| t.expect("trace recorded"))
}

/// Check `c` and return the settled procedure summaries together with `main`'s
/// forward park flags at barriers only (block entry, after each flag/call, and
/// block end).
pub fn barriers_main(c: &Checked) -> Result<(Sums, Vec<Option<BlockFlags>>), Vec<Fault>> {
    check_with(c, MainMode::Barriers)
        .map(|t| t.expect("barriers recorded"))
        .map(|t| (t.sums, t.blocks))
}

/// Walk table procedure `proc` forward and backward under settled `sums`,
/// returning its `(call, uncall)` summaries when both walks find no fault.
pub fn check_proc_with_sums(
    c: &Checked,
    proc: usize,
    sums: &Sums,
) -> Result<(Summary, Summary), Vec<Fault>> {
    let (ff, call) = walk::proc(c, Some(proc), Dir::Forward, sums);
    if !ff.is_empty() {
        return Err(ff);
    }
    let (bf, uncall) = walk::proc(c, Some(proc), Dir::Backward, sums);
    if !bf.is_empty() {
        return Err(bf);
    }
    Ok((call, uncall))
}

/// Walk `main` forward (recording barriers) and backward under settled `sums`,
/// returning `main`'s barriers when both walks find no fault.
pub fn main_barriers_with_sums(
    c: &Checked,
    sums: &Sums,
) -> Result<Vec<Option<BlockFlags>>, Vec<Fault>> {
    let (ff, blocks) = walk::main_barriers(c, sums);
    if !ff.is_empty() {
        return Err(ff);
    }
    let (bf, _) = walk::proc(c, None, Dir::Backward, sums);
    if !bf.is_empty() {
        return Err(bf);
    }
    Ok(blocks)
}

/// Check `c` (links-only well-formed module) with the exact same rules and
/// fault order as [`check`].
pub fn check_links(c: &CheckedLinks) -> Result<(), Vec<Fault>> {
    check_with(c, MainMode::Check).map(|_| ())
}

/// [`check`] on a lowered program: the diagnostics, in source order.
pub fn diagnostics(c: &Checked, map: &SourceMap) -> Vec<Diagnostic> {
    faults_to_diagnostics(check(c).err().unwrap_or_default(), map)
}

/// [`check_links`] on a lowered program: the diagnostics, in source order,
/// identical to [`diagnostics`].
pub fn diagnostics_links(c: &CheckedLinks, map: &SourceMap) -> Vec<Diagnostic> {
    faults_to_diagnostics(check_links(c).err().unwrap_or_default(), map)
}

fn faults_to_diagnostics(faults: Vec<Fault>, map: &SourceMap) -> Vec<Diagnostic> {
    let mut ds: Vec<Diagnostic> = faults.iter().map(|f| f.diagnostic(map)).collect();
    ds.sort_by_key(|d| (d.span.start, d.span.end));
    recant_ast::diag::bound(ds, false)
}
