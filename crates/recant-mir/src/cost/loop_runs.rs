//! Path-sensitive loop figures for [`super::plan::Runs`] (#476): when a
//! loop holds a self call (marked block), a run of one chain activation
//! either avoids the self call (`AvoidDone`, `AvoidStop`), passes it once
//! (`ThroughDone`, `ThroughStop`), or stops at its first block (`ToStop`),
//! rather than taking the loop's heaviest arm on every pass.

use super::plan::{Level, Loop, Node, Runs, blocks};

/// A query on a loop that holds a marked block (or one round of a loop).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Query {
    /// Zero visits to `m`, leaving the loop via `exits`.
    AvoidDone,
    /// Zero visits to `m`, stopping inside the loop.
    AvoidStop,
    /// One visit to `m`, leaving the loop via `exits`.
    ThroughDone,
    /// One visit to `m`, stopping inside the loop at or after `m`.
    ThroughStop,
    /// Zero prior visits to `m`, stopping at the first node holding `m`.
    ToStop,
    /// One full round of the loop from `top` to `backs`.
    OneRound,
}

/// How one node on a [`Level`] path is executed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    /// One pass of a [`Node::Block`].
    Block,
    /// `p` passes of an unmarked [`Node::Loop`] (`Runs::All` or no marks).
    Whole(u64),
    /// A path-sensitive [`Query`] on a [`Node::Loop`].
    Query(Query),
}

pub(crate) type InsidePath = (u64, Vec<(usize, Choice)>);
type Reach = Vec<Option<(Option<usize>, u64)>>;
type Cont = Vec<Option<(usize, u64)>>;

#[derive(Clone, Copy)]
struct Rec {
    node: usize,
    choice: Choice,
    prev: Option<usize>,
}

fn has_mark(n: &Node, m: &[bool]) -> bool {
    blocks(n).iter().any(|&b| m.get(b) == Some(&true))
}

fn trace(recs: &[Rec], end: usize) -> Vec<(usize, Choice)> {
    let mut out: Vec<_> = std::iter::successors(Some(end), |&i| recs[i].prev)
        .map(|i| (recs[i].node, recs[i].choice))
        .collect();
    out.reverse();
    out
}

impl Loop {
    /// Whether pass `p` may go round to `backs` rather than leaving cleanly.
    pub(crate) fn has_full_last(&self, p: u64) -> bool {
        !self
            .bounds
            .iter()
            .any(|b| !b.full_last && (b.capped && p <= b.n || p == b.n))
    }

    /// Cost of `choice` on this loop for class `k` and marks `m`.
    pub(crate) fn choice_cost<const N: usize>(
        &self,
        own: &[[u64; N]],
        k: usize,
        choice: Choice,
        m: &[bool],
    ) -> u64 {
        match choice {
            Choice::Block => 0,
            Choice::Whole(p) => self.cost_for(own, k, p),
            Choice::Query(q) => self.eval_query(own, k, q, m, 0, None).unwrap_or(0),
        }
    }

    /// Credit `times` executions of `choice` on this loop to block `out`.
    pub(crate) fn choice_passes<const N: usize>(
        &self,
        own: &[[u64; N]],
        k: usize,
        choice: Choice,
        m: &[bool],
        times: u64,
        out: &mut [u64],
    ) {
        if times == 0 {
            return;
        }
        match choice {
            Choice::Block => {}
            Choice::Whole(p) => self.passes_for(own, k, p, times, out),
            Choice::Query(q) => {
                let _ = self.eval_query(own, k, q, m, times, Some(out));
            }
        }
    }

    /// Evaluate `q` on this loop for class `k`, optionally crediting `times`
    /// runs to `out` (`None` when no path in the loop satisfies `q`).
    pub(crate) fn eval_query<const N: usize>(
        &self,
        own: &[[u64; N]],
        k: usize,
        q: Query,
        m: &[bool],
        times: u64,
        out: Option<&mut [u64]>,
    ) -> Option<u64> {
        let p = self.min_n();
        if self.unreached() || p == 0 {
            return None;
        }
        if q == Query::OneRound {
            let r = self
                .inside
                .inside_continue(own, k, &[], false, &self.backs)?;
            if let Some(out) = out {
                self.inside.credit_choices(own, k, m, &r.1, times, out);
            }
            return Some(r.0);
        }
        let full = self.has_full_last(p);
        let ra = self.inside.inside_continue(own, k, m, false, &self.backs);
        let mut cands: Vec<Vec<(u64, InsidePath)>> = Vec::new();
        let with_avoid_rounds = |n_rounds: u64, tail: InsidePath, ra: &Option<InsidePath>| {
            let mut terms = Vec::new();
            if n_rounds > 0
                && let Some(r) = ra
            {
                terms.push((n_rounds, r.clone()));
            }
            terms.push((1, tail));
            terms
        };
        match q {
            Query::OneRound => unreachable!(),
            Query::AvoidDone => {
                if let Some(ex) = self.inside.inside_continue(own, k, m, false, &self.exits) {
                    cands.push(with_avoid_rounds(p - 1, ex, &ra));
                }
            }
            Query::AvoidStop => {
                let stop_any = self.inside.inside_stop(own, k, m, 0, None);
                let stop_nb =
                    self.inside
                        .inside_stop(own, k, m, 0, Some((&self.backs, &self.exits)));
                if (p == 1 || ra.is_some())
                    && let Some(sp) = if full { &stop_any } else { &stop_nb }
                {
                    cands.push(with_avoid_rounds(p - 1, sp.clone(), &ra));
                }
                if p >= 2
                    && let Some(sa) = stop_any
                {
                    cands.push(with_avoid_rounds(p - 2, sa, &ra));
                }
            }
            Query::ToStop => {
                if let Some(ts) = self.inside.inside_stop(own, k, m, 2, None) {
                    cands.push(with_avoid_rounds(p - 1, ts, &ra));
                }
            }
            Query::ThroughDone => {
                if let Some(et) = self.inside.inside_continue(own, k, m, true, &self.exits) {
                    cands.push(with_avoid_rounds(p - 1, et, &ra));
                }
                if p >= 2
                    && let Some(rt) = self.inside.inside_continue(own, k, m, true, &self.backs)
                    && let Some(ea) = self.inside.inside_continue(own, k, m, false, &self.exits)
                {
                    debug_assert_eq!(p, 2);
                    cands.push(vec![(1, rt), (1, ea)]);
                }
            }
            Query::ThroughStop => {
                let st_any = self.inside.inside_stop(own, k, m, 1, None);
                let st_nb = self
                    .inside
                    .inside_stop(own, k, m, 1, Some((&self.backs, &self.exits)));
                if (p == 1 || ra.is_some())
                    && let Some(sp) = if full { &st_any } else { &st_nb }
                {
                    cands.push(with_avoid_rounds(p - 1, sp.clone(), &ra));
                }
                if p >= 2
                    && let Some(sa) = st_any
                {
                    cands.push(with_avoid_rounds(p - 2, sa, &ra));
                }
                if p >= 2
                    && let Some(rt) = self.inside.inside_continue(own, k, m, true, &self.backs)
                {
                    debug_assert_eq!(p, 2);
                    let sp = if full {
                        self.inside.inside_stop(own, k, m, 0, None)
                    } else {
                        self.inside
                            .inside_stop(own, k, m, 0, Some((&self.backs, &self.exits)))
                    };
                    if let Some(sp) = sp {
                        cands.push(vec![(1, rt), (1, sp)]);
                    }
                }
            }
        }
        let cost_of = |terms: &[(u64, InsidePath)]| {
            terms.iter().fold(0u64, |acc, (mult, (ev, _))| {
                acc.saturating_add(mult.saturating_mul(*ev))
            })
        };
        let best = cands.into_iter().max_by_key(|t| cost_of(t))?;
        let total = cost_of(&best);
        if let Some(out) = out {
            for (mult, (_, path)) in &best {
                self.inside
                    .credit_choices(own, k, m, path, times.saturating_mul(*mult), out);
            }
        }
        Some(total)
    }
}

impl Level {
    /// Credit `times` runs of `path` to `out`.
    pub(crate) fn credit_choices<const N: usize>(
        &self,
        own: &[[u64; N]],
        k: usize,
        m: &[bool],
        path: &[(usize, Choice)],
        times: u64,
        out: &mut [u64],
    ) {
        if times == 0 {
            return;
        }
        for &(v, ch) in path {
            match &self.nodes[v] {
                Node::Block(b) => out[*b] = out[*b].saturating_add(times),
                Node::Loop(lp) => lp.choice_passes(own, k, ch, m, times, out),
            }
        }
    }

    /// Heaviest path of `runs` on this level (`None`: no path satisfies `runs`).
    pub(crate) fn run_path<const N: usize>(
        &self,
        own: &[[u64; N]],
        k: usize,
        runs: Runs,
    ) -> Option<InsidePath> {
        match runs {
            Runs::All => {
                let (recs, _, cont) = self.propagate_raw(own, k, &[], true, false);
                let best = (0..self.nodes.len())
                    .filter_map(|v| cont[2 * v])
                    .max_by_key(|x| x.1)?;
                Some((best.1, trace(&recs, best.0)))
            }
            Runs::Avoiding(m) => self.inside_stop(own, k, m, 0, None),
            Runs::Through(m) => self.inside_stop(own, k, m, 1, None),
            Runs::To(m) => self.inside_stop(own, k, m, 2, None),
            Runs::Done(m) => {
                let sinks: Vec<usize> = (0..self.nodes.len())
                    .filter(|&v| self.succ[v].is_empty())
                    .collect();
                self.inside_continue(own, k, m, false, &sinks)
            }
        }
    }

    fn inside_continue<const N: usize>(
        &self,
        own: &[[u64; N]],
        k: usize,
        m: &[bool],
        want_mark: bool,
        targets: &[usize],
    ) -> Option<InsidePath> {
        if targets.is_empty() {
            return None;
        }
        let all_mode = m.is_empty() && !want_mark;
        let (recs, _, cont) = self.propagate_raw(own, k, m, all_mode, want_mark);
        let l = usize::from(want_mark);
        let best = targets
            .iter()
            .filter_map(|&t| cont[2 * t + l])
            .max_by_key(|x| x.1)?;
        Some((best.1, trace(&recs, best.0)))
    }

    /// `mode`: 0 = AvoidStop, 1 = ThroughStop, 2 = ToStop.
    fn inside_stop<const N: usize>(
        &self,
        own: &[[u64; N]],
        k: usize,
        m: &[bool],
        mode: u8,
        noback: Option<(&[usize], &[usize])>,
    ) -> Option<InsidePath> {
        let (mut recs, reach, cont) = self.propagate_raw(own, k, m, false, mode == 1);
        let mut cands: Vec<(usize, u64)> = Vec::new();
        for v in 0..self.nodes.len() {
            if let Some((backs, exits)) = noback
                && backs.contains(&v)
                && !exits.contains(&v)
            {
                continue;
            }
            if matches!(&self.nodes[v], Node::Loop(lp) if lp.unreached()) {
                continue;
            }
            let marked = has_mark(&self.nodes[v], m);
            let mut push_q = |l_in: usize, q: Query, lp: &Loop| {
                if let Some((prev, at)) = reach[2 * v + l_in]
                    && let Some(w) = lp.eval_query(own, k, q, m, 0, None)
                {
                    let idx = recs.len();
                    recs.push(Rec {
                        node: v,
                        choice: Choice::Query(q),
                        prev,
                    });
                    cands.push((idx, at.saturating_add(w)));
                }
            };
            match (&self.nodes[v], marked, mode) {
                (Node::Block(_), false, 0) | (Node::Loop(_), false, 0) => {
                    cands.extend(cont[2 * v]);
                }
                (Node::Loop(lp), true, 0) => push_q(0, Query::AvoidStop, lp),
                (Node::Block(_), _, 1) | (Node::Loop(_), false, 1) => {
                    cands.extend(cont[2 * v + 1]);
                }
                (Node::Loop(lp), true, 1) => {
                    push_q(0, Query::ThroughStop, lp);
                    push_q(1, Query::AvoidStop, lp);
                }
                (Node::Block(b), true, 2) => {
                    if let Some((prev, at)) = reach[2 * v] {
                        let idx = recs.len();
                        recs.push(Rec {
                            node: v,
                            choice: Choice::Block,
                            prev,
                        });
                        cands.push((idx, at.saturating_add(own[*b][k])));
                    }
                }
                (Node::Loop(lp), true, 2) => push_q(0, Query::ToStop, lp),
                _ => {}
            }
        }
        let best = cands.into_iter().max_by_key(|x| x.1)?;
        Some((best.1, trace(&recs, best.0)))
    }

    fn propagate_raw<const N: usize>(
        &self,
        own: &[[u64; N]],
        k: usize,
        m: &[bool],
        all_mode: bool,
        need_through: bool,
    ) -> (Vec<Rec>, Reach, Cont) {
        let n = 2 * self.nodes.len();
        let mut reach: Vec<Option<(Option<usize>, u64)>> = vec![None; n];
        let mut cont: Vec<Option<(usize, u64)>> = vec![None; n];
        let mut recs: Vec<Rec> = Vec::new();
        reach[2 * self.entry] = Some((None, 0));
        for &v in &self.order {
            if matches!(&self.nodes[v], Node::Loop(lp) if lp.unreached()) {
                continue;
            }
            let marked = !all_mode && has_mark(&self.nodes[v], m);
            let mut outs: Vec<(usize, Choice, Option<usize>, u64)> = Vec::new();
            match (&self.nodes[v], marked) {
                (Node::Block(b), false) => {
                    for l_in in [0, 1] {
                        if let Some((prev, at)) = reach[2 * v + l_in] {
                            outs.push((l_in, Choice::Block, prev, at.saturating_add(own[*b][k])));
                        }
                    }
                }
                (Node::Block(b), true) => {
                    if need_through {
                        for l_in in [0, 1] {
                            if let Some((prev, at)) = reach[2 * v + l_in] {
                                outs.push((1, Choice::Block, prev, at.saturating_add(own[*b][k])));
                            }
                        }
                    }
                }
                (Node::Loop(lp), false) => {
                    let p = lp.min_n();
                    let w = lp.cost_for(own, k, p);
                    for l_in in [0, 1] {
                        if let Some((prev, at)) = reach[2 * v + l_in] {
                            outs.push((l_in, Choice::Whole(p), prev, at.saturating_add(w)));
                        }
                    }
                }
                (Node::Loop(lp), true) => {
                    if let Some((prev, at)) = reach[2 * v] {
                        if let Some(w) = lp.eval_query(own, k, Query::AvoidDone, m, 0, None) {
                            outs.push((
                                0,
                                Choice::Query(Query::AvoidDone),
                                prev,
                                at.saturating_add(w),
                            ));
                        }
                        if need_through
                            && let Some(w) = lp.eval_query(own, k, Query::ThroughDone, m, 0, None)
                        {
                            outs.push((
                                1,
                                Choice::Query(Query::ThroughDone),
                                prev,
                                at.saturating_add(w),
                            ));
                        }
                    }
                    if need_through
                        && let Some((prev, at)) = reach[2 * v + 1]
                        && let Some(w) = lp.eval_query(own, k, Query::AvoidDone, m, 0, None)
                    {
                        outs.push((
                            1,
                            Choice::Query(Query::AvoidDone),
                            prev,
                            at.saturating_add(w),
                        ));
                    }
                }
            }
            for (l_out, choice, prev, ev) in outs {
                if cont[2 * v + l_out].is_none_or(|x| ev > x.1) {
                    let idx = recs.len();
                    recs.push(Rec {
                        node: v,
                        choice,
                        prev,
                    });
                    cont[2 * v + l_out] = Some((idx, ev));
                    for &u in &self.succ[v] {
                        let t = 2 * u + l_out;
                        if reach[t].is_none_or(|x| ev > x.1) {
                            reach[t] = Some((Some(idx), ev));
                        }
                    }
                }
            }
        }
        (recs, reach, cont)
    }
}
