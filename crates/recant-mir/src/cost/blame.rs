//! The blame of the worst case (`crate::cost`): each statement's events,
//! and where a run first goes over a budget. A procedure the recursion
//! rule bounds is a chain of activations (`crate::cost::recur`), so each
//! of its figures is the statement's events in one activation (a self
//! call's own `control`, its callee left out) times the chain's
//! activations: the figures on a path add up to the worst case along it,
//! and a budget is refused exactly when the worst case is over it.

use super::plan::{Plan, Step};
use super::{Costs, Events, ProcId, Worst, own_events, proc, recur, statement, writes};
use crate::interp::Site;
use crate::ir::{Dir, Module};

/// The callees' worst cases for `p`'s statements: `p` itself left out
/// (none), as one activation counts its self calls.
fn callee(costs: &Costs, p: ProcId) -> impl Fn(usize) -> Option<Worst> + '_ {
    move |q| match Some(q) == p {
        true => None,
        false => costs.procs.get(q).cloned(),
    }
}

/// The activations of a run of `p` of `m` in direction `dir`: its
/// recursion chain's, or 1.
fn activations(m: &Module, p: ProcId, dir: Dir) -> u64 {
    let Some(i) = p else { return 1 };
    match recur::chain(proc(m, p), (i, Dir::Forward), &writes(m), dir) {
        Ok(Some(c)) => c.activations,
        _ => 1,
    }
}

/// Each statement's events in `p` of `m` under `costs` (its blame): every
/// instruction, a call with its callee's worst case, and every block's
/// end (at its tail), in block order; for a recursive `p`, times its
/// chain's activations (module doc).
pub fn statements(m: &Module, costs: &Costs, p: ProcId) -> Vec<(Site, Worst)> {
    let callee = callee(costs, p);
    let n = [Dir::Forward, Dir::Backward]
        .map(|d| activations(m, p, d))
        .into_iter()
        .max()
        .unwrap_or(1);
    let mut out = Vec::new();
    for (b, blk) in proc(m, p).blocks.iter().enumerate() {
        for (k, i) in blk.body.iter().enumerate() {
            let site = Site::Instr(b, k);
            out.push((site, statement(i, site, &callee).map(|e| e.times(n))));
        }
        out.push((Site::Tail(b), Ok(Events::end().times(n))));
    }
    out
}

/// Where procedure `p` of `m` first goes over `limit` events of class
/// `k`, on the run that takes the most of them (forward first, then
/// backward): the statement (or block end) whose events take the running
/// count past `limit`, and that count (for a recursive `p`, each
/// statement's events times its chain's activations: module doc). `None`
/// when no run goes over, or when `p` has no worst case.
pub fn over(m: &Module, costs: &Costs, p: ProcId, k: usize, limit: u64) -> Option<(Site, u64)> {
    let pr = proc(m, p);
    let callee = callee(costs, p);
    let own: Vec<[u64; 6]> = own_events(pr, &callee).ok()?.iter().map(|e| e.0).collect();
    let writes = writes(m);
    for dir in [Dir::Forward, Dir::Backward] {
        let n = activations(m, p, dir);
        let path = Plan::new(pr, dir, &writes).ok()?.heaviest(&own, k);
        let mut sum = 0u64;
        for step in path {
            let b = match step {
                Step::Block(b) => b,
                // a loop's whole run at once, at its jump
                Step::Loop { site, events } => {
                    sum = sum.saturating_add(events.saturating_mul(n));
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
                sum = sum.saturating_add(e.ok()?.0[k].saturating_mul(n));
                if sum > limit {
                    return Some((site, sum));
                }
            }
        }
    }
    None
}
