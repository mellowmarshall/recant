//! Value facts and guard exhaustion across a self call (#430, #476;
//! `crate::cost`, module doc, The recursion rule): the plans of a recursive
//! procedure's chain in one direction.
//!
//! 1. **Frozen forks (#430):** a store variable that no statement of the
//!    procedure touches keeps its word in every activation and on every
//!    pass, so a fork reading only such variables goes the same way in
//!    every activation of a run.
//! 2. **Guard exhaustion (#476):** across `A = 2^32` activations an odd
//!    step visits every 32-bit word at the recursion guard `gb`. In a run
//!    of `A` activations (`A − 1` outer activations, all past `gb`'s false
//!    label), the `A`-th activation must meet `gb`'s literal and take its
//!    true label (`guard_plan`); any run whose deepest activation takes
//!    `gb`'s false label has at most `A − 1` activations (`A − 2` outer).

use super::bound::{Delta, span};
use super::graph::ends;
use super::plan::{Plan, Runs};
use super::recur;
use crate::ir::{Dir, Label, Link, Proc};

/// The most frozen forks whose ways are taken apart (2^FROZEN plans); a
/// frozen fork past them goes either way in each plan, which is sound.
const FROZEN: usize = 6;

/// The store variables (slots) of `p` that no statement touches, with
/// `writes` the procedures' write sets.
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
            let slot = f.values.position(v);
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
    exhaustive: bool,
    /// The blocks that hold a self call.
    pub(crate) marks: Vec<bool>,
    /// The plan of all runs.
    full: Plan,
    /// `full` cut to the recursion guard's true label (activation `A`).
    guard_full: Option<Plan>,
    /// For each way the frozen forks go: `(way_plan, guard_way_plan)`.
    ways: Vec<(Option<Plan>, Option<Plan>)>,
}

/// The worst run of a chain in one class: its events, its outer-activation
/// count, and the plan and runs of its outer and deepest activations.
#[derive(Clone, Copy)]
pub(crate) struct Run<'a> {
    /// The run's events.
    pub(crate) events: u64,
    /// Outer activations in this run (`A − 1`, `A − 2`, or `0`).
    pub(crate) calling: u64,
    /// Each outer activation's path: [`Runs::Through`] or [`Runs::To`].
    pub(crate) outer: (&'a Plan, Runs<'a>),
    /// The last activation's path: [`Runs::Done`] or [`Runs::Avoiding`].
    pub(crate) last: (&'a Plan, Runs<'a>),
}

impl Chains {
    /// The chain of `p` (procedure `me` of its table) in direction `dir`,
    /// bounded by `chain`, with `writes` the module's write sets (for frozen
    /// forks) and `w_plan` the returning-call write sets (for loop bounds).
    pub(crate) fn new(
        p: &Proc,
        me: usize,
        writes: &[Vec<bool>],
        w_plan: &[Vec<bool>],
        dir: Dir,
        chain: &recur::Chain,
        full: Plan,
    ) -> Chains {
        let guards: Vec<_> = match chain.exhaustive {
            true => chain.guards.iter().map(|g| g.0).collect(),
            false => Vec::new(),
        };
        let marks = recur::calls_by_block(p, me)
            .iter()
            .map(|n| n[0] > 0)
            .collect();
        let guard_full = match guards.is_empty() {
            true => None,
            false => Plan::cut(p, dir, w_plan, &guards).ok(),
        };
        let forks = frozen(p, dir, &untouched(p, writes));
        let forks = &forks[..forks.len().min(FROZEN)];
        let count = match forks.is_empty() {
            true => 0,
            false => 1usize << forks.len(),
        };
        let ways = (0..count)
            .map(|way| {
                let mut keep: Vec<(usize, Label)> = forks
                    .iter()
                    .enumerate()
                    .map(|(i, (b, l))| (*b, l[(way >> i) & 1]))
                    .collect();
                let way_plan = Plan::cut(p, dir, w_plan, &keep).ok();
                let guard_way = match guards.is_empty() {
                    true => None,
                    false => {
                        keep.extend_from_slice(&guards);
                        Plan::cut(p, dir, w_plan, &keep).ok()
                    }
                };
                (way_plan, guard_way)
            })
            .collect();
        Chains {
            activations: chain.activations,
            exhaustive: !guards.is_empty(),
            marks,
            full,
            guard_full,
            ways,
        }
    }

    /// The worst run of each class (`own` the events of each block's pass,
    /// its self calls' callee left out).
    pub(crate) fn worst<'s, const N: usize>(&'s self, own: &[[u64; N]]) -> [Run<'s>; N] {
        let m = &self.marks[..];
        let kinds = [
            Runs::Through(m),
            Runs::Done(m),
            Runs::To(m),
            Runs::Avoiding(m),
        ];
        let eval = |p: &Plan| kinds.map(|r| (p.has_run(r), p.figure(own, r)));
        let full_f = eval(&self.full);
        let g_full = self.guard_full.as_ref().unwrap_or(&self.full);
        let g_full_f = match self.exhaustive {
            true => eval(g_full),
            false => full_f,
        };
        let ways: Vec<_> = match self.ways.is_empty() {
            true => vec![(&self.full, full_f, g_full, g_full_f)],
            false => self
                .ways
                .iter()
                .map(|(wp, gp)| {
                    let wp = wp.as_ref().unwrap_or(&self.full);
                    let wf = eval(wp);
                    match self.exhaustive {
                        true => {
                            let gp = gp.as_ref().unwrap_or(g_full);
                            (wp, wf, gp, eval(gp))
                        }
                        false => (wp, wf, wp, wf),
                    }
                })
                .collect(),
        };
        let call_full = self.activations.saturating_sub(1);
        let call_short = self.activations.saturating_sub(2);
        std::array::from_fn(|k| {
            let mut best: Option<Run<'s>> = None;
            let mut consider = |cand: Run<'s>| {
                if best.is_none_or(|b| cand.events > b.events) {
                    best = Some(cand);
                }
            };
            for (wp, wf, gp, gf) in &ways {
                for (o, l) in [(0, 1), (2, 3)] {
                    let any_last = pick_pair(l, k, &kinds, (*wp, wf), (&self.full, &full_f));
                    let guard_last = if self.exhaustive {
                        let cand = pick_pair(l, k, &kinds, (*gp, gf), (g_full, &g_full_f));
                        match (cand, any_last) {
                            (Some(g), Some(a)) => Some(if g.0 <= a.0 { g } else { a }),
                            (g, _) => g,
                        }
                    } else {
                        any_last
                    };
                    match pick_pair(o, k, &kinds, (*wp, wf), (&self.full, &full_f)) {
                        None => {
                            if let Some((h, last)) = any_last {
                                consider(Run {
                                    events: h,
                                    calling: 0,
                                    outer: (&self.full, kinds[o]),
                                    last,
                                });
                            }
                        }
                        Some((t, outer)) => {
                            if let Some((hg, last_g)) = guard_last {
                                consider(Run {
                                    events: t.saturating_mul(call_full).saturating_add(hg),
                                    calling: call_full,
                                    outer,
                                    last: last_g,
                                });
                            }
                            if self.exhaustive
                                && self.activations >= 2
                                && let Some((ha, last_a)) = any_last
                            {
                                consider(Run {
                                    events: t.saturating_mul(call_short).saturating_add(ha),
                                    calling: call_short,
                                    outer,
                                    last: last_a,
                                });
                            }
                        }
                    }
                }
            }
            best.unwrap_or(Run {
                events: 0,
                calling: 0,
                outer: (&self.full, kinds[0]),
                last: (&self.full, kinds[3]),
            })
        })
    }
}

fn pick_pair<'a, const N: usize>(
    i: usize,
    k: usize,
    kinds: &[Runs<'a>; 4],
    a: (&'a Plan, &[(bool, [u64; N]); 4]),
    b: (&'a Plan, &[(bool, [u64; N]); 4]),
) -> Option<(u64, (&'a Plan, Runs<'a>))> {
    if !a.1[i].0 || !b.1[i].0 {
        return None;
    }
    match a.1[i].1[k] < b.1[i].1[k] {
        true => Some((a.1[i].1[k], (a.0, kinds[i]))),
        false => Some((b.1[i].1[k], (b.0, kinds[i]))),
    }
}
