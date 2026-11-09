//! A value fact across a self call (#430, slice 5 of #24; `crate::cost`,
//! module doc, The recursion rule): the plans of a recursive procedure's
//! chain in one direction. A store variable that no statement of the
//! procedure touches keeps its word through the whole run, in every
//! activation of the chain and on every pass. So a *frozen* fork, one
//! whose condition reads only such variables, goes the same way in every
//! activation of a run. The worst case is the most, over the ways the
//! frozen forks can go, of `(A − 1) · T + H` (`crate::cost::worst_dir`)
//! with each fork cut to its way.

use super::bound::{Delta, span};
use super::graph::ends;
use super::plan::{Plan, Runs};
use super::recur;
use crate::ir::{Dir, Label, Link, Proc};

/// The most frozen forks whose ways are taken apart (2^FROZEN plans); a
/// frozen fork past them goes either way in each plan, which is sound (an
/// uncut fork only adds paths). No program here has more than 6.
const FROZEN: usize = 6;

/// The store variables (slots) of `p` that no statement touches, with
/// `writes` the procedures' write sets: at each statement's start and end
/// in each block the slot keeps its word at the block's start (so no
/// write, not even one undone later in the block, no call that writes it
/// or passes another value in its slot), and each tail passes it in its
/// own slot. Then by induction over the run's statements every block of
/// every activation sees the word the outermost activation started with.
/// The tail check (`j == len`) is defensive: the lowering passes each slot
/// in its own place, so no source program reaches it (#430's review); it
/// guards hand-written R-MIR, which `wf::check` lets pass a slot elsewhere.
pub(crate) fn untouched(p: &Proc, writes: &[Vec<bool>]) -> Vec<bool> {
    let n = p.blocks.first().map_or(0, |b| b.head.values().len());
    let mut out = vec![true; n];
    for blk in &p.blocks {
        let len = blk.body.len();
        for j in 0..=len {
            for (k, d) in span(blk, n, writes, 0..j, j == len).iter().enumerate() {
                if *d != Delta::Off(0) {
                    out[k] = false;
                }
            }
        }
    }
    out
}

/// The blocks of `p` whose jump in direction `dir` is a fork that reads
/// a value and only values in slots of `fixed`, with its labels.
pub(crate) fn frozen(p: &Proc, dir: Dir, fixed: &[bool]) -> Vec<(usize, [Label; 2])> {
    let mut out = Vec::new();
    for (b, blk) in p.blocks.iter().enumerate() {
        let Link::Fork(f) = ends(blk, dir).1 else {
            continue;
        };
        let (mut reads, mut all) = (0, true);
        f.cond.each_value(&mut |v| {
            reads += 1;
            let slot = f.values.iter().position(|w| *w == v);
            all &= slot.is_some_and(|s| fixed.get(s) == Some(&true));
        });
        if reads > 0 && all {
            out.push((b, f.labels));
        }
    }
    out
}

/// A recursive procedure's chain in one direction, with its plans.
pub(crate) struct Chains {
    /// The chain's bound: its activations.
    pub(crate) activations: u64,
    /// The blocks that hold a self call.
    pub(crate) marks: Vec<bool>,
    /// The plan of all runs.
    full: Plan,
    /// A plan for each way the frozen forks go (none: no frozen fork;
    /// `None`: the cut leaves a loop with no proven bound, and the full
    /// plan bounds the way's runs).
    ways: Vec<Option<Plan>>,
}

/// The worst run of a chain in one class: its events, and the plan and
/// runs of its outer activations' path and of its last one's.
#[derive(Clone, Copy)]
pub(crate) struct Run<'a> {
    /// The run's events.
    pub(crate) events: u64,
    /// Each outer activation's path: [`Runs::Through`] the self calls
    /// when the run ends, [`Runs::To`] them when it stops in its deepest
    /// activation.
    pub(crate) outer: (&'a Plan, Runs<'a>),
    /// The last activation's path: [`Runs::Done`] or [`Runs::Avoiding`].
    pub(crate) last: (&'a Plan, Runs<'a>),
}

impl Chains {
    /// The chain of `p` (procedure `me` of its table) in direction `dir`,
    /// of at most `activations` activations, with `full` its plan.
    pub(crate) fn new(
        p: &Proc,
        me: usize,
        writes: &[Vec<bool>],
        dir: Dir,
        activations: u64,
        full: Plan,
    ) -> Chains {
        let marks = recur::calls_by_block(p, me)
            .iter()
            .map(|n| n[0] > 0)
            .collect();
        let forks = frozen(p, dir, &untouched(p, writes));
        let forks = &forks[..forks.len().min(FROZEN)];
        let count = match forks.is_empty() {
            true => 0,
            false => 1usize << forks.len(),
        };
        let ways = (0..count)
            .map(|way| {
                let keep: Vec<(usize, Label)> = forks
                    .iter()
                    .enumerate()
                    .map(|(i, (b, l))| (*b, l[(way >> i) & 1]))
                    .collect();
                // A cut only removes edges, and each structured loop keeps
                // the bound of its entry guard, so no source program's cut
                // fails (#430's review). Should one fail (a loop that only
                // an exit rule bounds, with that exit cut), that way takes
                // the full plan: its paths are a superset, so still a bound.
                Plan::cut(p, dir, writes, &keep).ok()
            })
            .collect();
        Chains {
            activations,
            marks,
            full,
            ways,
        }
    }

    /// The worst run of each class (`own` the events of each block's pass,
    /// its self calls' callee left out): [`crate::cost::worst_dir`] has the
    /// argument. A run's frozen forks each go one way, so it is a run of
    /// one way's plan and of the full plan, and each of its paths takes at
    /// most the lesser figure of the two. The most over the ways (the
    /// first on a tie; with no frozen fork, the full plan's).
    pub(crate) fn worst<const N: usize>(&self, own: &[[u64; N]]) -> [Run<'_>; N] {
        let m = &self.marks[..];
        let kinds = [
            Runs::Through(m),
            Runs::Done(m),
            Runs::To(m),
            Runs::Avoiding(m),
        ];
        let figures = |p: &Plan| kinds.map(|r| p.figure(own, r));
        let full = figures(&self.full);
        let ways: Vec<_> = match self.ways.is_empty() {
            true => vec![(&self.full, full)],
            false => self
                .ways
                .iter()
                .map(|p| p.as_ref().unwrap_or(&self.full))
                .map(|p| (p, figures(p)))
                .collect(),
        };
        let calling = self.activations.saturating_sub(1);
        std::array::from_fn(|k| {
            let mut best: Option<Run> = None;
            for (p, f) in &ways {
                // each path's lesser figure, and its plan
                let pick = |i: usize| match f[i][k] < full[i][k] {
                    true => (f[i][k], (*p, kinds[i])),
                    false => (full[i][k], (&self.full, kinds[i])),
                };
                for (o, l) in [(0, 1), (2, 3)] {
                    let ((t, outer), (h, last)) = (pick(o), pick(l));
                    let events = t.saturating_mul(calling).saturating_add(h);
                    if best.is_none_or(|b| events > b.events) {
                        best = Some(Run {
                            events,
                            outer,
                            last,
                        });
                    }
                }
            }
            best.expect("a way")
        })
    }
}
