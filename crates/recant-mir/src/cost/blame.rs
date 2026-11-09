//! The blame of the worst case (`crate::cost`): each statement's events,
//! and where a run first goes over a budget. A procedure the recursion
//! rule bounds is a chain of `A` activations (`crate::cost::recur`), and
//! its worst case for a class is `(A − 1) · T + H` or `(A − 1) · T_to +
//! H_avoid` (`crate::cost::worst_dir`), for the way of its frozen forks
//! that gives the most (`crate::cost::chains`): its worst run makes `A −
//! 1` activations take the outer path (`T`'s or `T_to`'s) and the last
//! the last path (`H`'s or `H_avoid`'s), in the direction whose worst
//! case is larger. So each figure is the statement's events in that run:
//! its passes on the outer path times `A − 1`, plus its passes on the
//! last one's (a self call's own `control`, its callee left out). A
//! statement in a loop on a path passes as the loop's run counts it:
//! `n − 1` times its heaviest round's path, once its last pass's. So
//! the figures of the statements on the two paths add up to the worst
//! case; a statement off both keeps one pass's events, as in a
//! procedure with no self call, and is not in that sum. A budget is
//! refused exactly when the worst case is over it.

use super::chains::Chains;
use super::plan::{Plan, Step};
use super::{Costs, Events, ProcId, Worst, own_events, proc, recur, statement, writes};
use crate::interp::Site;
use crate::ir::{Dir, Module, Proc};

/// The callees' worst cases for `p`'s statements: `p` itself left out
/// (none), as one activation counts its self calls.
fn callee(costs: &Costs, p: ProcId) -> impl Fn(usize) -> Option<Worst> + '_ {
    move |q| match Some(q) == p {
        true => None,
        false => costs.procs.get(q).cloned(),
    }
}

/// The recursion chain of `p` of `m` in direction `dir` with `plan` its
/// plan (none: `p` makes no self call the rule bounds), and its self
/// calls.
fn chain(m: &Module, p: ProcId, dir: Dir, plan: Plan) -> (Option<Chains>, Vec<Site>) {
    let pr = proc(m, p);
    let Some(i) = p else {
        return (None, Vec::new());
    };
    let sites = recur::self_calls(pr, i)
        .iter()
        .map(|s| Site::Instr(s.0, s.1))
        .collect();
    let writes = writes(m);
    match recur::chain(pr, (i, Dir::Forward), &writes, dir) {
        Ok(Some(c)) if c.activations > 1 => {
            let c = Chains::new(pr, i, &writes, dir, c.activations, plan);
            (Some(c), sites)
        }
        _ => (None, sites),
    }
}

/// Each statement's events in `p` of `m` under `costs` (its blame): every
/// instruction, a call with its callee's worst case, and every block's
/// end (at its tail), in block order; for a recursive `p`, times its count
/// in the worst run of each class (module doc).
pub fn statements(m: &Module, costs: &Costs, p: ProcId) -> Vec<(Site, Worst)> {
    let callee = callee(costs, p);
    let times = times(m, p, &callee);
    let mut out = Vec::new();
    for (b, blk) in proc(m, p).blocks.iter().enumerate() {
        let n = times.get(b).copied().unwrap_or([1; 6]);
        let by = |e: Events| Events(std::array::from_fn(|k| e.0[k].saturating_mul(n[k])));
        for (k, i) in blk.body.iter().enumerate() {
            let site = Site::Instr(b, k);
            out.push((site, statement(i, site, &callee).map(by)));
        }
        out.push((Site::Tail(b), Ok(by(Events::end()))));
    }
    out
}

/// For each block of a recursive `p` and each class, the passes of the
/// block in the class's worst run (module doc; a block off it, 1). Empty
/// when `p` makes no self call the rule bounds.
fn times(m: &Module, p: ProcId, callee: &dyn Fn(usize) -> Option<Worst>) -> Vec<[u64; 6]> {
    let pr = proc(m, p);
    let Ok(own) = own_events(pr, callee) else {
        return Vec::new();
    };
    let own: Vec<[u64; 6]> = own.iter().map(|e| e.0).collect();
    let writes = writes(m);
    let mut dirs = Vec::new();
    for dir in [Dir::Forward, Dir::Backward] {
        let Ok(plan) = Plan::new(pr, dir, &writes) else {
            return Vec::new();
        };
        let (Some(c), _) = chain(m, p, dir, plan) else {
            return Vec::new();
        };
        dirs.push(c);
    }
    let runs: Vec<_> = dirs.iter().map(|c| (c, c.worst(&own))).collect();
    let passes: Vec<Vec<u64>> = (0..6)
        .map(|k| {
            let mut on = vec![0u64; pr.blocks.len()];
            // the direction of the larger worst case, forward on a tie
            let Some((c, run)) = runs.iter().rev().max_by_key(|d| d.1[k].events) else {
                return on;
            };
            let (run, n) = (run[k], c.activations - 1);
            run.outer.0.passes(&own, k, run.outer.1, n, &mut on);
            run.last.0.passes(&own, k, run.last.1, 1, &mut on);
            on
        })
        .collect();
    (0..pr.blocks.len())
        .map(|b| std::array::from_fn(|k| passes[k][b].max(1)))
        .collect()
}

/// The events of class `k` of the steps of `path` in `pr`, in the order a
/// run in direction `dir` meets them: each statement and each block's end
/// (a backward run meets a block's statements in reverse and ends it at
/// its head), and a loop's whole run at its jump.
fn items(
    pr: &Proc,
    dir: Dir,
    path: &[Step],
    callee: &dyn Fn(usize) -> Option<Worst>,
    k: usize,
) -> Option<Vec<(Site, u64)>> {
    let mut out = Vec::new();
    for step in path {
        let b = match *step {
            Step::Block(b) => b,
            Step::Loop { site, events } => {
                out.push((site, events));
                continue;
            }
        };
        let blk = &pr.blocks[b];
        let mut steps: Vec<(Site, u64)> = Vec::new();
        for (j, i) in blk.body.iter().enumerate() {
            let site = Site::Instr(b, j);
            steps.push((site, statement(i, site, callee).ok()?.0[k]));
        }
        let end = match dir {
            Dir::Forward => Site::Tail(b),
            Dir::Backward => {
                steps.reverse();
                Site::Head(b)
            }
        };
        steps.push((end, Events::end().0[k]));
        out.extend(steps);
    }
    Some(out)
}

/// Where procedure `p` of `m` first goes over `limit` events of class
/// `k`, on the run that takes the most of them (forward first, then
/// backward): the statement (or block end) whose events take the running
/// count past `limit`, and that count. For a recursive `p` the run is a
/// chain (module doc): the `A − 1` outer activations' steps through
/// their self calls, then the last activation's heaviest path, then the
/// outer activations' steps back from their self calls, each outer step
/// times `A − 1`. `None` when no run goes over, or when `p` has no worst
/// case.
pub fn over(m: &Module, costs: &Costs, p: ProcId, k: usize, limit: u64) -> Option<(Site, u64)> {
    let pr = proc(m, p);
    let callee = callee(costs, p);
    let own: Vec<[u64; 6]> = own_events(pr, &callee).ok()?.iter().map(|e| e.0).collect();
    let writes = writes(m);
    for dir in [Dir::Forward, Dir::Backward] {
        let plan = Plan::new(pr, dir, &writes).ok()?;
        let heaviest = plan.heaviest(&own, k);
        let (chain, calls) = chain(m, p, dir, plan);
        let run = match &chain {
            None => items(pr, dir, &heaviest, &callee, k)?,
            Some(c) => {
                let (n, run) = (c.activations, c.worst(&own)[k]);
                let path = run.last.0.steps(&own, k, run.last.1);
                let last = items(pr, dir, &path, &callee, k)?;
                let path = run.outer.0.steps(&own, k, run.outer.1);
                let outer = items(pr, dir, &path, &callee, k)?;
                // the steps to the self call, its own included (when the
                // run stops in its deepest activation, the outer paths end
                // in the self call's node, counted whole as its figure is)
                let at = outer.iter().position(|x| calls.contains(&x.0));
                let at = at.map_or(outer.len(), |i| i + 1);
                let times = |x: &(Site, u64)| (x.0, x.1.saturating_mul(n - 1));
                let (to, back) = outer.split_at(at);
                to.iter()
                    .map(times)
                    .chain(last)
                    .chain(back.iter().map(times))
                    .collect()
            }
        };
        let mut sum = 0u64;
        for (site, e) in run {
            sum = sum.saturating_add(e);
            if sum > limit {
                return Some((site, sum));
            }
        }
    }
    None
}
