//! Per-statement figures and budget checks (`crate::cost`, module doc):
//! [`statements`] gives each instruction's and each block end's worst-case
//! contribution, and [`over`] finds the first site where a run passes a
//! budget limit. Both share `super::summary::DirBound` with
//! [`crate::cost::worst_dir`].

use super::summary::DirBound;
use super::{CLASS_COUNT, Costs, Events, ProcId, Step, Worst, own_events, proc, statement, writes};
use crate::interp::Site;
use crate::ir::{Dir, Instr, Module, Proc};

fn callee(costs: &Costs, p: ProcId) -> impl Fn(usize) -> Option<Worst> + '_ {
    move |q| match Some(q) == p {
        true => None,
        false => costs.procs.get(q).cloned(),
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
        let n = times.get(b).copied().unwrap_or([1; CLASS_COUNT]);
        let by = |e: Events| Events(std::array::from_fn(|k| e.0[k].saturating_mul(n[k])));
        for (k, i) in blk.body.iter().enumerate() {
            let site = Site::Instr(b, k);
            out.push((site, statement(i, site, &callee).map(by)));
        }
        out.push((Site::Tail(b), Ok(by(Events::end()))));
    }
    out
}

fn has_self_call(p: &Proc, me: usize) -> bool {
    p.blocks.iter().any(|blk| {
        blk.body
            .iter()
            .any(|instr| matches!(instr, Instr::Call { proc, .. } if *proc == me))
    })
}

/// For each block of a recursive `p` and each class, the passes of the
/// block in the class's worst run (module doc; a block off it, 1). Empty
/// when `p` makes no self call the rule bounds.
fn times(
    m: &Module,
    p: ProcId,
    callee: &dyn Fn(usize) -> Option<Worst>,
) -> Vec<[u64; CLASS_COUNT]> {
    let Some(i) = p else { return Vec::new() };
    let pr = proc(m, p);
    if !has_self_call(pr, i) {
        return Vec::new();
    }
    let Ok(own) = own_events(pr, callee) else {
        return Vec::new();
    };
    let own: Vec<[u64; CLASS_COUNT]> = own.iter().map(|e| e.0).collect();
    let writes = writes(m);
    let me = Some((i, Dir::Forward));
    let mut dirs = Vec::with_capacity(2);
    for dir in [Dir::Forward, Dir::Backward] {
        let Ok(db) = DirBound::new(pr, me, &writes, dir) else {
            return Vec::new();
        };
        if !db.is_recursive() {
            return Vec::new();
        }
        let w = db.worst(&own);
        dirs.push((db, w));
    }
    let passes: Vec<Vec<u64>> = (0..CLASS_COUNT)
        .map(|k| {
            let mut on = vec![0u64; pr.blocks.len()];
            // the direction of the larger worst case, forward on a tie
            let Some((db, _)) = dirs.iter().rev().max_by_key(|(_, w)| w[k]) else {
                return on;
            };
            db.passes(&own, k, &mut on);
            on
        })
        .collect();
    (0..pr.blocks.len())
        .map(|b| std::array::from_fn(|k| passes[k][b].max(1)))
        .collect()
}

/// The events of class `k` of the steps of `path` in `pr`, in the order a
/// run in direction `dir` meets them.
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
/// backward).
pub fn over(m: &Module, costs: &Costs, p: ProcId, k: usize, limit: u64) -> Option<(Site, u64)> {
    let pr = proc(m, p);
    let callee = callee(costs, p);
    let own: Vec<[u64; CLASS_COUNT]> = own_events(pr, &callee).ok()?.iter().map(|e| e.0).collect();
    let writes = writes(m);
    let me = p.map(|i| (i, Dir::Forward));
    for dir in [Dir::Forward, Dir::Backward] {
        let db = DirBound::new(pr, me, &writes, dir).ok()?;
        let run = db.steps_for_over(&own, k, &|steps| items(pr, dir, steps, &callee, k))?;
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
