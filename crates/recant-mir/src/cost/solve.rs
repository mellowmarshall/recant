use super::summary::DirBound;
use super::{CLASS_COUNT, Costs, Events, Joint, Plan, ProcId, Unbounded, Worst, proc, writes};
use crate::interp::Site;
use crate::invert::Oriented;
use crate::ir::{Dir, Instr, Module, Proc};

#[doc = r"The worst case of every procedure of `m` (module doc). `m` must be
well formed (`crate::wf::check`); a call of a missing procedure is
taken as a call of no events."]
pub fn infer(m: &Module) -> Costs {
    infer_by(m, &worst_of)
}

type Evaluate<'a, T> =
    dyn Fn(&Proc, ProcId, &[Vec<bool>], &dyn Fn(usize) -> Option<Worst<T>>) -> Worst<T> + 'a;

pub(crate) fn infer_by<T: Clone>(m: &Module, evaluate: &Evaluate<'_, T>) -> Costs<T> {
    let writes = writes(m);
    let mut memo = vec![None; m.procs.len()];
    let mut open = vec![false; memo.len()];
    for i in 0..m.procs.len() {
        if memo[i].is_none() {
            solve(m, i, &writes, &mut memo, &mut open, evaluate);
        }
    }
    let procs: Vec<_> = memo
        .into_iter()
        .map(|w| w.expect("every procedure was solved"))
        .collect();
    let main = evaluate(&m.main, None, &writes, &|q| procs.get(q).cloned());
    Costs { main, procs }
}

#[doc = "Visit callees before callers, leaving self calls to the recursion analysis."]
fn solve<T: Clone>(
    m: &Module,
    i: usize,
    writes: &[Vec<bool>],
    memo: &mut [Option<Worst<T>>],
    open: &mut [bool],
    evaluate: &Evaluate<'_, T>,
) {
    let mut stack = vec![i];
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
            let w = evaluate(&m.procs[p], Some(p), writes, &|q| {
                memo.get(q).cloned().flatten()
            });
            memo[p] = Some(w);
            open[p] = false;
            stack.pop();
        }
    }
}

#[doc = r"The calls of `p`, with their sites."]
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

#[doc = r"The worst case of `p`, procedure `me` of the table (`None`: `main`),
given its callees' (`callee`: `None` for a missing procedure, and for
`p` itself, whose self calls the recursion rule bounds) and the
procedures' write sets."]
fn worst_of(
    p: &Proc,
    me: ProcId,
    writes: &[Vec<bool>],
    callee: &dyn Fn(usize) -> Option<Worst>,
) -> Worst {
    let own: Vec<[u64; CLASS_COUNT]> = own_events(p, callee)?.iter().map(|e| e.0).collect();
    let me = me.map(|i| (i, Dir::Forward));
    worst_self(p, me, writes, &own).map(Events)
}

#[doc = r"The worst case of `p` with `own` the events of each block's pass (its
callees' included): the larger of its forward and backward plans', or
[`Unbounded`]."]
pub fn worst_over<const N: usize>(
    p: &Proc,
    writes: &[Vec<bool>],
    own: &[[u64; N]],
) -> Result<[u64; N], Unbounded> {
    worst_self(p, None, writes, own)
}

#[doc = r"[`worst_over`] for `p` that may call itself: `me` names its self calls
(`(i, d)`: a call of procedure `i` in direction `d`, the same code run
the same way), and `own` leaves their callee out (the recursion rule
counts each activation once)."]
pub fn worst_self<const N: usize>(
    p: &Proc,
    me: Option<(usize, Dir)>,
    writes: &[Vec<bool>],
    own: &[[u64; N]],
) -> Result<[u64; N], Unbounded> {
    worst_dimensions(p, me, writes, own, N)
}

#[doc = "Refuse overflow of the leading count dimensions. Remaining target prices saturate independently."]
pub(crate) fn worst_dimensions<const N: usize>(
    p: &Proc,
    me: Option<(usize, Dir)>,
    writes: &[Vec<bool>],
    own: &[[u64; N]],
    counts: usize,
) -> Result<[u64; N], Unbounded> {
    let fwd = dimensions_in(p, me, writes, own, Dir::Forward, counts);
    let bwd = dimensions_in(p, me, writes, own, Dir::Backward, counts);
    match (fwd, bwd) {
        (Ok(f), Ok(b)) => Ok(std::array::from_fn(|k| f[k].max(b[k]))),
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

#[doc = r"[`worst_self`] for runs in direction `dir` alone (a count of
`u64::MAX` is a sum that saturated: [`Unbounded::Overflow`]).

With self calls (`crate::cost::summary`):
- When one activation makes at most one self call (`crate::cost::chains`),
  each class takes the largest over frozen-fork ways of the guard-exhausted
  `k = A` candidates (`(A − 1) · T + H_guard` and `(A − 1) · T_to +
  H_avoid,guard`, with every valid odd-step literal guard's false label
  cut) and the unconstrained `k ≤ A − 1` candidates (`(A − 2) · T + H`
  and `(A − 2) · T_to + H_avoid`). With the callee of a self call left
  out and loops holding a self call split per activation by
  `crate::cost::loop_runs` (`AvoidDone`, `AvoidStop`, `ThroughDone`,
  `ThroughStop`, `ToStop`):
  - `T`: the most events of a path through a self call (either ended
    or stopped at or after it);
  - `T_to`: the most of a path that ends at the first self call;
  - `H`, `H_guard`: the most of a path that visits no self call and
    reaches the activation's end (unconstrained, or with all valid
    odd-step literal guards forced to their true labels);
  - `H_avoid`, `H_avoid,guard`: the same, ended anywhere.
- When `plan.worst` exceeds 1 because a single loop-held self call
  repeats across passes, `crate::cost::summary` bounds preserved loop
  chains (`FirstPassStops` and `SecondPassStops`, proved by
  `crate::cost::preserves`) or refuses with [`super::Refused::Tree`].

In the single-chain case (`1 ≤ k ≤ A`, `A = 2^32`), activation `j + 1`
is called by activation `j`'s sole self call. When `k = A`, the `A − 1`
outer activations take `2^32 − 1` distinct words past every valid
odd-step literal guard's false label, so activation `A` must take every
such guard's true label (`H_guard` if it returns, `H_avoid,guard` if it
stops); when activation `k` instead takes a guard's false label (or
stops at its own self call, bounded by `(A − 1) · T_to`), `k ≤ A − 1`
and at most `A − 2` outer activations lie above `H` or `H_avoid` (#424,
#430, #476)."]
pub fn worst_dir<const N: usize>(
    p: &Proc,
    me: Option<(usize, Dir)>,
    writes: &[Vec<bool>],
    own: &[[u64; N]],
    dir: Dir,
) -> Result<[u64; N], Unbounded> {
    dimensions_in(p, me, writes, own, dir, N)
}

fn dimensions_in<const N: usize>(
    p: &Proc,
    me: Option<(usize, Dir)>,
    writes: &[Vec<bool>],
    own: &[[u64; N]],
    dir: Dir,
    counts: usize,
) -> Result<[u64; N], Unbounded> {
    let db = DirBound::new(p, me, writes, dir)?;
    let site = db.site();
    let w = db.worst(own);
    match w[..counts].contains(&u64::MAX) {
        true => Err(Unbounded::Overflow {
            site: site.unwrap_or(Site::Head(0)),
        }),
        false => Ok(w),
    }
}

#[doc = r"`main`'s worst case over the runs under a lifted program's entry
contract (#440, module doc): `caps` holds `(k, n)` for each loop whose
pass count the lifter states (`recant_lift::trips`), `k` the store
index of its counter. Each loop that tests `k` (the loop and its mirror
in the uncompute half, when there is one: a closed-form erase, #762,
has none) runs at most `n` passes; every other loop keeps
its rules' bound. `costs` gives the callees'. The forward plan alone:
a backward run under the contract starts at a forward run's end and
is that run reversed, with the same events (an instruction's inverse
has the instruction's events)."]
pub fn under(m: &Module, costs: &Costs, caps: &[(usize, u64)], joints: &[Joint]) -> Worst {
    let callee = |q: usize| costs.procs.get(q).cloned();
    let own: Vec<[u64; CLASS_COUNT]> = own_events(&m.main, &callee)?.iter().map(|e| e.0).collect();
    let plan = Plan::capped_joint(&m.main, Dir::Forward, &writes(m), caps, joints)?;
    let e = plan.worst(&own);
    match e.contains(&u64::MAX) {
        true => Err(Unbounded::Overflow {
            site: plan.site().unwrap_or(Site::Head(0)),
        }),
        false => Ok(Events(e)),
    }
}

#[doc = r"The worst case of the runs of `p` of `m` in direction `dir` alone, its
callees' worst cases (either way) from `costs`: at most `costs.of(p)`."]
pub fn worst_in(m: &Module, costs: &Costs, p: ProcId, dir: Dir) -> Worst {
    let callee = |q: usize| match Some(q) == p {
        true => None,
        false => costs.procs.get(q).cloned(),
    };
    let own: Vec<[u64; CLASS_COUNT]> = own_events(proc(m, p), &callee)?
        .iter()
        .map(|e| e.0)
        .collect();
    let me = p.map(|i| (i, Dir::Forward));
    worst_dir(proc(m, p), me, &writes(m), &own, dir).map(Events)
}

#[doc = r"Each block's events: its statements (a call with its callee's worst
case) and its end; the first call of an unbounded callee is the
procedure's reason."]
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

#[doc = r"The events of statement `i` at `site`, its callee's worst case
included."]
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
