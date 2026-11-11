//! Joint multi-loop pass caps across a top-level plan (`crate::cost::under`,
//! #470): a lifted function can cap the sum of passes across a set of
//! in-place loops on one run while keeping each loop's single-loop bound.
//!
//! In `main` (copy contract), each lifter counter `k` guards one loop in
//! the compute half `C` by its entry (`from k == 0`) and one mirror loop
//! in `inv(C)` by its exit (`until k == 0`). A [`Joint`] cap bounds the
//! forward group in `C` by `n` passes in all and the mirror group in
//! `inv(C)` by `n` passes in all, independently (one run executes both
//! halves). A group applies only when no counter of the cap appears inside
//! a nested loop and each counter matches at most one loop of that half.
//!
//! Along `Level`'s acyclic graph, a group's budget `used in 0..=n` is
//! tracked only in its live zone (strictly after a loop of the group and
//! able to reach another): before it `used` is 0, and past the last loop
//! of the group `used` is projected away.

use super::loop_runs::{Choice, InsidePath};
use super::plan::{Level, Loop, Node, Plan, Runs};
use std::collections::{BTreeMap, HashSet};

/// The largest joint cap tracked explicitly; larger caps fall back soundly
/// to the single-loop bounds.
const MAX_JOINT: u64 = 1 << 14;

/// A joint pass cap across a set of loops under the entry contract (#470):
/// the compute-half loops whose entry guards test `counters` run at most
/// `n` passes in all on one run, and their uncompute-half mirrors (whose
/// exits test `counters`) run at most `n` passes in all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Joint {
    /// The store indices of the loops' counters.
    pub counters: Vec<usize>,
    /// At most this many passes in all across the group on one run.
    pub n: u64,
}

struct Group {
    members: Vec<usize>,
    cap: u16,
}

struct Record {
    node: usize,
    layer: u8,
    events: u64,
    passes: u64,
    prev: Option<usize>,
}

/// All counter variables tested inside nested loops under `lp`.
fn nested_counters(lp: &Loop, out: &mut HashSet<usize>) {
    for n in &lp.inside.nodes {
        if let Node::Loop(inner) = n {
            out.extend(&inner.guard_vars);
            out.extend(&inner.exit_vars);
            nested_counters(inner, out);
        }
    }
}

/// Active per-half groups and nodes banned by `n == 0` caps.
fn resolve(l: &Level, joints: &[Joint]) -> (Vec<Group>, Vec<bool>) {
    let mut zero_ban = vec![false; l.nodes.len()];
    for (v, n) in l.nodes.iter().enumerate() {
        if let Node::Loop(lp) = n
            && lp.unreached()
        {
            zero_ban[v] = true;
        }
    }
    let mut nested = HashSet::new();
    for n in &l.nodes {
        if let Node::Loop(lp) = n {
            nested_counters(lp, &mut nested);
        }
    }
    let mut groups = Vec::new();
    for j in joints {
        let mut cs = j.counters.clone();
        cs.sort_unstable();
        cs.dedup();
        if cs.is_empty() || cs.iter().any(|c| nested.contains(c)) {
            continue;
        }
        for is_fwd in [true, false] {
            let mut members = Vec::new();
            let mut seen_c = HashSet::new();
            let mut one_to_one = true;
            for (v, n) in l.nodes.iter().enumerate() {
                let Node::Loop(lp) = n else { continue };
                if zero_ban[v] {
                    continue;
                }
                let vars = if is_fwd {
                    &lp.guard_vars
                } else {
                    &lp.exit_vars
                };
                let matched: Vec<usize> = vars
                    .iter()
                    .copied()
                    .filter(|c| cs.binary_search(c).is_ok())
                    .collect();
                if matched.is_empty() {
                    continue;
                }
                for c in matched {
                    if !seen_c.insert(c) {
                        one_to_one = false;
                    }
                }
                members.push(v);
            }
            if !one_to_one || members.is_empty() {
                continue;
            }
            if j.n == 0 {
                for v in members {
                    zero_ban[v] = true;
                }
                continue;
            }
            let sum_max = members.iter().fold(0u64, |acc, &v| match &l.nodes[v] {
                Node::Loop(lp) => acc.saturating_add(lp.min_n()),
                Node::Block(_) => acc,
            });
            if sum_max <= j.n || j.n > MAX_JOINT {
                continue;
            }
            if let Ok(cap) = u16::try_from(j.n) {
                groups.push(Group { members, cap });
            }
        }
    }
    (groups, zero_ban)
}

/// Whether a state at `(node, layer)` may end a path of `runs`.
fn ends(l: &Level, runs: Runs, marked: &[bool], node: usize, layer: u8) -> bool {
    match runs {
        Runs::All | Runs::Avoiding(_) => true,
        Runs::Through(_) => layer == 1 || marked[node],
        Runs::To(_) => layer == 0 && marked[node],
        Runs::Done(_) => l.succ[node].is_empty(),
    }
}

/// The heaviest path of `runs` for class `k` under `joints`: its events,
/// and `(node, chosen_passes)` in run order. `None` when no active group
/// needs the joint search (though `zero_ban` still applies in `Level`).
pub(crate) fn path<const N: usize>(
    l: &Level,
    own: &[[u64; N]],
    k: usize,
    marked: &[bool],
    banned: &[bool],
    runs: Runs,
    joints: &[Joint],
) -> Option<Option<InsidePath>> {
    let (groups, zero_ban) = resolve(l, joints);
    let banned_all: Vec<bool> = (0..l.nodes.len())
        .map(|v| banned[v] || zero_ban[v])
        .collect();
    if groups.is_empty() && zero_ban.iter().all(|b| !*b) {
        return None;
    }
    let g_len = groups.len();
    let v_len = l.nodes.len();
    let mut in_group = vec![vec![false; v_len]; g_len];
    let mut after = vec![vec![false; v_len]; g_len];
    let mut reach_mem = vec![vec![false; v_len]; g_len];
    for (g, grp) in groups.iter().enumerate() {
        for &v in &grp.members {
            if !banned_all[v] {
                in_group[g][v] = true;
            }
        }
        for &u in &l.order {
            if banned_all[u] || !(in_group[g][u] || after[g][u]) {
                continue;
            }
            for &w in &l.succ[u] {
                if !banned_all[w] {
                    after[g][w] = true;
                }
            }
        }
        for &u in l.order.iter().rev() {
            if banned_all[u] {
                continue;
            }
            reach_mem[g][u] =
                in_group[g][u] || l.succ[u].iter().any(|&w| !banned_all[w] && reach_mem[g][w]);
        }
    }
    let live_in = |g: usize, v: usize| after[g][v] && reach_mem[g][v];

    type Key = (u8, Vec<u16>);
    type At = (u64, Option<usize>);
    let mut reach: Vec<BTreeMap<Key, At>> = vec![BTreeMap::new(); v_len];
    if !banned_all[l.entry] {
        let init: Vec<u16> = (0..g_len)
            .filter(|&g| live_in(g, l.entry))
            .map(|_| 0)
            .collect();
        reach[l.entry].insert((0, init), (0, None));
    }
    let mut records: Vec<Record> = Vec::new();

    for &v in &l.order {
        if banned_all[v] {
            continue;
        }
        let incoming = std::mem::take(&mut reach[v]);
        if incoming.is_empty() {
            continue;
        }
        let keep_out: Vec<bool> = (0..g_len)
            .map(|g| l.succ[v].iter().any(|&u| !banned_all[u] && live_in(g, u)))
            .collect();
        // Best transition out of `v` per `(layer_in, projected_used_after)`
        let mut best_out: BTreeMap<(u8, Vec<u16>), Record> = BTreeMap::new();

        for ((layer_in, live_vec), (at_ev, prev)) in incoming {
            let mut full_used = vec![0u16; g_len];
            let mut it = live_vec.into_iter();
            for (g, slot) in full_used.iter_mut().enumerate() {
                if live_in(g, v) {
                    *slot = it.next().unwrap_or(0);
                }
            }
            match &l.nodes[v] {
                Node::Block(b) => {
                    let total = at_ev.saturating_add(own[*b][k]);
                    let proj: Vec<u16> = (0..g_len)
                        .filter(|&g| keep_out[g])
                        .map(|g| full_used[g])
                        .collect();
                    let rec = Record {
                        node: v,
                        layer: layer_in,
                        events: total,
                        passes: 1,
                        prev,
                    };
                    match best_out.get_mut(&(layer_in, proj.clone())) {
                        Some(old) if old.events >= total => {}
                        Some(old) => *old = rec,
                        None => {
                            best_out.insert((layer_in, proj), rec);
                        }
                    }
                }
                Node::Loop(lp) => {
                    let rem = (0..g_len)
                        .filter(|&g| in_group[g][v])
                        .map(|g| u64::from(groups[g].cap.saturating_sub(full_used[g])))
                        .min()
                        .unwrap_or(u64::MAX);
                    let hi = lp.min_n().min(rem);
                    if hi < 1 {
                        continue;
                    }
                    let (round, out_c, out_f) = lp.parts(own, k);
                    let any_kept = (0..g_len).any(|g| in_group[g][v] && keep_out[g]);
                    let (lo_p, hi_p) = match (any_kept, round == 0 && out_c == out_f) {
                        (false, _) => (hi, hi),
                        (true, true) => (1, 1),
                        (true, false) => (1, hi),
                    };
                    for p in lo_p..=hi_p {
                        let add = lp.cost_for(own, k, p);
                        let total = at_ev.saturating_add(add);
                        let p16 = u16::try_from(p).unwrap_or(u16::MAX);
                        let proj: Vec<u16> = (0..g_len)
                            .filter(|&g| keep_out[g])
                            .map(|g| {
                                if in_group[g][v] {
                                    full_used[g].saturating_add(p16)
                                } else {
                                    full_used[g]
                                }
                            })
                            .collect();
                        let rec = Record {
                            node: v,
                            layer: layer_in,
                            events: total,
                            passes: p,
                            prev,
                        };
                        match best_out.get_mut(&(layer_in, proj.clone())) {
                            Some(old) if old.events >= total => {}
                            Some(old) => *old = rec,
                            None => {
                                best_out.insert((layer_in, proj), rec);
                            }
                        }
                    }
                }
            }
        }

        for ((layer_in, proj), rec) in best_out {
            let total = rec.events;
            let idx = records.len();
            records.push(rec);
            let layer_next = layer_in | u8::from(marked[v]);
            for &u in &l.succ[v] {
                if banned_all[u] {
                    continue;
                }
                let mut u_vec = Vec::new();
                let mut it = proj.iter().copied();
                for (g, &kept) in keep_out.iter().enumerate() {
                    if kept {
                        let val = it.next().unwrap_or(0);
                        if live_in(g, u) {
                            u_vec.push(val);
                        }
                    }
                }
                match reach[u].get_mut(&(layer_next, u_vec.clone())) {
                    Some(old) if old.0 >= total => {}
                    Some(old) => *old = (total, Some(idx)),
                    None => {
                        reach[u].insert((layer_next, u_vec), (total, Some(idx)));
                    }
                }
            }
        }
    }

    let last = (0..records.len())
        .filter(|&i| ends(l, runs, marked, records[i].node, records[i].layer))
        .max_by_key(|&i| records[i].events);
    let Some(last_idx) = last else {
        return Some(None);
    };
    let events = records[last_idx].events;
    let mut steps: Vec<(usize, Choice)> =
        std::iter::successors(Some(last_idx), |&i| records[i].prev)
            .map(|i| {
                let v = records[i].node;
                let ch = match &l.nodes[v] {
                    Node::Block(_) => Choice::Block,
                    Node::Loop(_) => Choice::Whole(records[i].passes),
                };
                (v, ch)
            })
            .collect();
    steps.reverse();
    Some(Some((events, steps)))
}

impl Loop {
    /// Whether a bound proves 0 passes (no run enters the loop, #470).
    pub(crate) fn unreached(&self) -> bool {
        self.bounds.iter().any(|b| b.n == 0)
    }

    /// The least pass bound proven for this loop.
    pub(crate) fn min_n(&self) -> u64 {
        self.bounds.iter().map(|b| b.n).min().unwrap_or(0)
    }

    /// Inside nodes where a last pass may end: exits, or predecessors of
    /// an unreached inner loop.
    fn exits_and_stops(&self) -> Vec<usize> {
        let mut out = self.exits.clone();
        for (u, s) in self.inside.succ.iter().enumerate() {
            if s.iter()
                .any(|&v| matches!(&self.inside.nodes[v], Node::Loop(lp) if lp.unreached()))
                && !out.contains(&u)
            {
                out.push(u);
            }
        }
        out
    }

    /// `(round, clean_last, full_last)` events of class `k`.
    pub(crate) fn parts<const N: usize>(&self, own: &[[u64; N]], k: usize) -> (u64, u64, u64) {
        let w = self.inside.weights(own);
        let into = self.inside.longest(&w, k).0;
        let most = |vs: &[usize]| vs.iter().filter_map(|v| into[*v]).max().unwrap_or(0);
        let stops = self.exits_and_stops();
        let (round, out) = (most(&self.backs), most(&stops));
        (round, out, out.max(round))
    }

    /// The events of class `k` when this loop runs `p` passes.
    pub(crate) fn cost_for<const N: usize>(&self, own: &[[u64; N]], k: usize, p: u64) -> u64 {
        if self.unreached() || p == 0 {
            return 0;
        }
        let (round, out, full_out) = self.parts(own, k);
        let full = !self
            .bounds
            .iter()
            .any(|b| !b.full_last && (b.capped && p <= b.n || p == b.n));
        let last = if full { full_out } else { out };
        (p - 1).saturating_mul(round).saturating_add(last)
    }

    /// Each block's passes when this loop runs `p` passes (`times` runs).
    pub(crate) fn passes_for<const N: usize>(
        &self,
        own: &[[u64; N]],
        k: usize,
        p: u64,
        times: u64,
        out: &mut [u64],
    ) {
        if self.unreached() || p == 0 {
            return;
        }
        let w = self.inside.weights(own);
        let (into, from) = self.inside.longest(&w, k);
        let best = |vs: &[usize]| {
            vs.iter()
                .copied()
                .filter(|v| into[*v].is_some())
                .max_by_key(|v| into[*v])
        };
        let stops = self.exits_and_stops();
        let (round, exit) = (best(&self.backs), best(&stops));
        let at = |v: Option<usize>| v.and_then(|v| into[v]).unwrap_or(0);
        let full = !self
            .bounds
            .iter()
            .any(|b| !b.full_last && (b.capped && p <= b.n || p == b.n));
        let last = match full && at(round) > at(exit) {
            true => round,
            false => exit,
        };
        let path = |end: Option<usize>| std::iter::successors(end, |v| from[*v]);
        let rounds = (p - 1).saturating_mul(times);
        self.inside.credit(own, k, path(round), rounds, out);
        self.inside.credit(own, k, path(last), times, out);
    }
}

impl Plan {
    /// Each block's pass count on [`Plan::worst`]'s heaviest run of class `k`.
    pub fn block_passes<const N: usize>(
        &self,
        own: &[[u64; N]],
        k: usize,
        blocks: usize,
    ) -> Vec<u64> {
        let mut out = vec![0u64; blocks];
        self.passes(own, k, Runs::All, 1, &mut out);
        out
    }
}
