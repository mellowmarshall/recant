//! The recursion rule of the worst case (#417, slice 3 of #24; #483;
//! `crate::cost`, module doc, The recursion rule): a procedure that calls
//! itself, bounded either by an odd-step counter past an equality or
//! negated-equality guard (`k == L` / `!(k == L)`), or by a uniform
//! nonzero-step counter past a non-wrapping window guard (`k < L`).
//! The rule reads the procedure's blocks only; its bound is a number of
//! activations, nested in one chain.

use super::bound::{Delta, Side, equalities, order, span};
use super::graph::{Graph, ends};
use super::{Refused, Unbounded};
use crate::interp::Site;
use crate::ir::{BinOp, Block, Dir, Expr, Instr, Label, Link, Proc, Values};

/// A self-recursive procedure's chain in one direction: at most
/// `activations` nested activations, one of each depth.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Chain {
    /// The activations of a run, the outermost included.
    pub(crate) activations: u64,
    /// The first self call.
    pub(crate) site: Site,
    /// Every `(guard_block, true_label)` and counter slot that bounds `p` (#476).
    pub(crate) guards: Vec<((usize, Label), usize)>,
    /// Whether odd-step equality guards exhaustively force the deepest
    /// activation onto `guards`.
    pub(crate) exhaustive: bool,
}

/// The self calls of `p`, procedure `me.0` of its table: the calls of
/// `me.0`, with their sites and their direction.
pub(crate) fn self_calls(p: &Proc, me: usize) -> Vec<(usize, usize, Dir)> {
    let mut out = Vec::new();
    for (b, blk) in p.blocks.iter().enumerate() {
        for (k, i) in blk.body.iter().enumerate() {
            if let Instr::Call { dir, proc, .. } = i
                && *proc == me
            {
                out.push((b, k, *dir));
            }
        }
    }
    out
}

/// The self calls of `p` (procedure `me` of its table) in each block.
pub(crate) fn calls_by_block(p: &Proc, me: usize) -> Vec<[u64; 1]> {
    let mut out = vec![[0]; p.blocks.len()];
    for (b, _, _) in self_calls(p, me) {
        out[b][0] += 1;
    }
    out
}

/// A pass's change of a variable in direction `dir`: a backward pass
/// undoes a forward one.
fn oriented(d: Delta, dir: Dir) -> Delta {
    match (d, dir) {
        (Delta::Off(o), Dir::Backward) => Delta::Off(o.wrapping_neg()),
        _ => d,
    }
}

/// What a pass of `blk` in direction `dir` does to variable `k` before
/// its statement `at` (a call) passes its arguments: forward the
/// statements before it, backward the tail and the statements after it.
pub(crate) fn before(
    blk: &Block,
    n: usize,
    writes: &[Vec<bool>],
    at: usize,
    dir: Dir,
    k: usize,
) -> Delta {
    let d = match dir {
        Dir::Forward => span(blk, n, writes, 0..at, false),
        Dir::Backward => span(blk, n, writes, at + 1..blk.body.len(), true),
    };
    oriented(d.get(k).copied().unwrap_or(Delta::Any), dir)
}

/// Variable `k`'s offset from its word at the procedure's start, at the
/// start of each block's pass in direction `dir`: `None` not reached,
/// `Some(None)` written otherwise, or two paths that disagree.
fn flow(
    p: &Proc,
    g: &Graph,
    writes: &[Vec<bool>],
    k: usize,
) -> (Vec<Option<Option<u32>>>, Vec<Delta>) {
    let n = p.blocks.first().map_or(0, |b| b.head.values().len());
    let pass: Vec<Delta> = p
        .blocks
        .iter()
        .map(|b| {
            let d = span(b, n, writes, 0..b.body.len(), true);
            oriented(d.get(k).copied().unwrap_or(Delta::Any), g.dir)
        })
        .collect();
    let mut at: Vec<Option<Option<u32>>> = vec![None; p.blocks.len()];
    let Some(entry) = g.entry else {
        return (at, pass);
    };
    at[entry] = Some(Some(0));
    let mut work = vec![entry];
    while let Some(b) = work.pop() {
        let out = match (at[b], pass[b]) {
            (Some(Some(o)), Delta::Off(d)) => Some(o.wrapping_add(d)),
            _ => None,
        };
        for e in &g.succ[b] {
            let joined = match at[e.to] {
                None => Some(out),
                Some(x) if x == out => continue,
                Some(_) => Some(None),
            };
            if at[e.to] != joined {
                at[e.to] = joined;
                work.push(e.to);
            }
        }
    }
    (at, pass)
}

/// Is no block holding a self call (`calls`) reached from the entry when
/// block `guard`'s jumps by `label` are cut?
fn past(g: &Graph, guard: usize, label: Label, calls: &[bool]) -> bool {
    let Some(entry) = g.entry else { return true };
    let mut seen = vec![false; g.succ.len()];
    let mut stack = vec![entry];
    seen[entry] = true;
    while let Some(b) = stack.pop() {
        if calls[b] {
            return false;
        }
        for e in &g.succ[b] {
            if (b == guard && e.label == label) || seen[e.to] {
                continue;
            }
            seen[e.to] = true;
            stack.push(e.to);
        }
    }
    true
}

fn guard_eqs(cond: &Expr, values: &Values) -> (Vec<(usize, Side)>, bool) {
    match cond {
        Expr::Not(inner) => (equalities(inner, values), true),
        _ => (equalities(cond, values), false),
    }
}

fn window_lt(link: &Link) -> Option<(usize, u32, Label)> {
    let Link::Fork(f) = link else { return None };
    let Expr::Bin(BinOp::Lt, a, b) = &f.cond else {
        return None;
    };
    let (Expr::Val(v), Expr::Lit(limit)) = (a.as_ref(), b.as_ref()) else {
        return None;
    };
    if *limit == 0 {
        return None;
    }
    Some((f.values.position(*v)?, *limit, f.labels[0]))
}

#[derive(Clone, Copy)]
struct WindowGuard {
    block: usize,
    label: Label,
    head: bool,
    limit: u32,
}

fn past_windows(g: &Graph, cuts: &[WindowGuard], calls: &[bool]) -> bool {
    let Some(entry) = g.entry else { return true };
    let mut seen = vec![false; g.succ.len()];
    let mut stack = vec![entry];
    seen[entry] = true;
    while let Some(b) = stack.pop() {
        if calls[b] {
            return false;
        }
        for e in &g.succ[b] {
            let cut = cuts.iter().any(|c| {
                let at = if c.head { e.to } else { b };
                c.label == e.label && c.block == at
            });
            if cut || seen[e.to] {
                continue;
            }
            seen[e.to] = true;
            stack.push(e.to);
        }
    }
    true
}

fn self_step(
    p: &Proc,
    writes: &[Vec<bool>],
    dir: Dir,
    sites: &[(usize, usize, Dir)],
    at: &[Option<Option<u32>>],
    k: usize,
) -> Option<u32> {
    let n = p.blocks.first().map_or(0, |b| b.head.values().len());
    let mut step = None;
    for &(b, j, _) in sites {
        let d = match (at[b], before(&p.blocks[b], n, writes, j, dir, k)) {
            (Some(Some(o)), Delta::Off(d)) => Some(o.wrapping_add(d)),
            _ => None,
        };
        step = match (step, d) {
            (None, Some(d)) => Some(Some(d)),
            (Some(Some(x)), Some(d)) if x == d => Some(Some(d)),
            _ => Some(None),
        };
    }
    step.flatten()
}

fn window_bound(
    p: &Proc,
    g: &Graph,
    writes: &[Vec<bool>],
    sites: &[(usize, usize, Dir)],
    calls: &[bool],
) -> (Option<u64>, bool) {
    let mut by_slot: Vec<(usize, Vec<WindowGuard>)> = Vec::new();
    for (gb, blk) in p.blocks.iter().enumerate() {
        let (head, tail) = ends(blk, g.dir);
        for (is_head, link) in [(true, head), (false, tail)] {
            let Some((k, limit, label)) = window_lt(link) else {
                continue;
            };
            let guard = WindowGuard {
                block: gb,
                label,
                head: is_head,
                limit,
            };
            if let Some((_, list)) = by_slot.iter_mut().find(|(s, _)| *s == k) {
                list.push(guard);
            } else {
                by_slot.push((k, vec![guard]));
            }
        }
    }
    let mut best: Option<u64> = None;
    let mut saw_guard = false;
    for (k, raw) in by_slot {
        if !past_windows(g, &raw, calls) {
            continue;
        }
        saw_guard = true;
        let (at, pass) = flow(p, g, writes, k);
        let Some(d) = self_step(p, writes, g.dir, sites, &at, k) else {
            continue;
        };
        let step = d.min(d.wrapping_neg());
        if step == 0 {
            continue;
        }
        let raw_len = raw.len();
        let mut by_off: Vec<(u32, Vec<WindowGuard>)> = Vec::new();
        for w in raw {
            let off = match (w.head, at[w.block], pass[w.block]) {
                (true, Some(Some(o)), _) => Some(o),
                (false, Some(Some(o)), Delta::Off(b)) => Some(o.wrapping_add(b)),
                _ => None,
            };
            let Some(off) = off else { continue };
            if u64::from(w.limit - 1) + u64::from(step) > u64::from(u32::MAX) {
                continue;
            }
            if let Some((_, list)) = by_off.iter_mut().find(|(o, _)| *o == off) {
                list.push(w);
            } else {
                by_off.push((off, vec![w]));
            }
        }
        let all_same_off = by_off.len() == 1 && by_off[0].1.len() == raw_len;
        for (_, mut group) in by_off {
            group.sort_unstable_by_key(|w| w.limit);
            let mut i = 0;
            while i < group.len() {
                let limit = group[i].limit;
                while i < group.len() && group[i].limit == limit {
                    i += 1;
                }
                if (all_same_off && i == group.len()) || past_windows(g, &group[..i], calls) {
                    let outer_max = u64::from(limit).div_ceil(u64::from(step));
                    let acts = outer_max + 1;
                    best = Some(best.map_or(acts, |b| b.min(acts)));
                    break;
                }
            }
        }
    }
    (best, saw_guard)
}

/// The chain of `p`, procedure `me.0` of its table, run in direction
/// `dir`, with `writes` the procedures' write sets: `None` when `p` makes
/// no self call. A self call is a call of `me.0` in direction `me.1` (the
/// same code, run the same way). Any other call of `me.0`, or a self
/// call that no guard and counter bound, is [`Unbounded::SelfCall`] with
/// the condition that fails (module doc of `crate::cost`, The recursion
/// rule).
pub(crate) fn chain(
    p: &Proc,
    me: (usize, Dir),
    writes: &[Vec<bool>],
    dir: Dir,
) -> Result<Option<Chain>, Unbounded> {
    let sites = self_calls(p, me.0);
    let Some(&(b0, k0, _)) = sites.first() else {
        return Ok(None);
    };
    let site = Site::Instr(b0, k0);
    let refused = |why| Unbounded::SelfCall {
        site,
        dir,
        why,
        other: false,
    };
    if sites.iter().any(|s| s.2 != me.1) {
        return Err(refused(Refused::Uncall));
    }
    let mut why = Refused::Guard;
    let g = Graph::new(p, dir);
    let mut calls = vec![false; p.blocks.len()];
    for s in &sites {
        calls[s.0] = true;
    }
    let mut guards = Vec::new();
    let mut eq_activations = u64::MAX;
    for (gb, blk) in p.blocks.iter().enumerate() {
        let Link::Fork(f) = ends(blk, dir).1 else {
            continue;
        };
        let (eqs, negated) = guard_eqs(&f.cond, &f.values);
        let (base_label, call_label) = match negated {
            false => (f.labels[0], f.labels[1]),
            true => (f.labels[1], f.labels[0]),
        };
        for (k, side) in eqs {
            let Side::Lit(_) = side else { continue };
            if !past(&g, gb, call_label, &calls) {
                continue;
            }
            why = Refused::Step;
            let (at, _) = flow(p, &g, writes, k);
            if let Some(d) = self_step(p, writes, dir, &sites, &at, k)
                && d % 2 == 1
            {
                eq_activations = eq_activations.min(order(d));
                guards.push(((gb, base_label), k));
            }
        }
    }
    let (win_activations, saw_window) = window_bound(p, &g, writes, &sites, &calls);
    if saw_window {
        why = Refused::Step;
    }
    let activations = win_activations.map_or(eq_activations, |w| eq_activations.min(w));
    if !guards.is_empty() || win_activations.is_some() {
        let exhaustive = !guards.is_empty() && activations == eq_activations;
        return Ok(Some(Chain {
            activations,
            site,
            guards,
            exhaustive,
        }));
    }
    Err(refused(why))
}

#[cfg(test)]
mod tests {
    use super::{Chain, chain};
    use crate::cost::{Refused, Unbounded, writes};
    use crate::ir::Dir;
    use crate::lower::lower;

    fn chain_of(src: &str, dir: Dir) -> Result<Option<Chain>, Unbounded> {
        let p = recant_syntax::parse(src).expect("parses");
        let m = lower(&p).expect("lowers");
        let w = writes(&m);
        chain(&m.procs[0], (0, Dir::Forward), &w, dir)
    }

    #[test]
    fn negated_equality_bounds_both_ways_and_rejects_inverted_arm() {
        let ok = "k a\nprocedure r\n  if k != 0 then\n    k -= 1;\n    call r;\n    k += 1\n  else\n    skip\n  fi k != 0\nprocedure main\n  call r\n";
        for dir in [Dir::Forward, Dir::Backward] {
            let c = chain_of(ok, dir).expect("bounded").expect("recursive");
            assert_eq!(c.activations, 1 << 32);
            assert!(c.exhaustive);
            assert_eq!(c.guards.len(), 1);
        }
        let bad = "k a\nprocedure r\n  if k != 0 then\n    skip\n  else\n    k -= 1;\n    call r;\n    k += 1\n  fi k != 0\nprocedure main\n  call r\n";
        for dir in [Dir::Forward, Dir::Backward] {
            assert!(matches!(
                chain_of(bad, dir),
                Err(Unbounded::SelfCall {
                    why: Refused::Guard,
                    ..
                })
            ));
        }
    }

    #[test]
    fn window_guard_bounds_head_tail_multi_arm_and_decrement() {
        let assert_win = "k a\nprocedure r\n  assert k < 61;\n  k += 4;\n  call r;\n  k -= 4;\n  assert k < 61\nprocedure main\n  call r\n";
        let multi_arm = "k a\nprocedure r\n  if a == 0 then\n    assert k < 61;\n    k += 4;\n    call r;\n    k -= 4;\n    assert k < 61\n  else\n    assert k < 61;\n    k += 4;\n    call r;\n    k -= 4;\n    assert k < 61\n  fi a == 0\nprocedure main\n  call r\n";
        for src in [assert_win, multi_arm] {
            for dir in [Dir::Forward, Dir::Backward] {
                let c = chain_of(src, dir).expect("bounded").expect("recursive");
                assert_eq!(c.activations, 17);
                assert!(!c.exhaustive);
                assert!(c.guards.is_empty());
            }
        }
        let dec = "k a\nprocedure r\n  if k < 10 then\n    k -= 3;\n    call r;\n    k += 3\n  else\n    skip\n  fi k < 10\nprocedure main\n  call r\n";
        for dir in [Dir::Forward, Dir::Backward] {
            let c = chain_of(dec, dir).expect("bounded").expect("recursive");
            assert_eq!(c.activations, 5);
            assert!(!c.exhaustive);
        }
    }

    #[test]
    fn window_guard_enforces_wrap_step_offset_and_exhaustiveness() {
        let edge = "k a\nprocedure r\n  if k < 4294967294 then\n    k += 2;\n    call r;\n    k -= 2\n  else\n    skip\n  fi k < 4294967294\nprocedure main\n  call r\n";
        let wrap = edge.replace("4294967294", "4294967295");
        let zero = "k a\nprocedure r\n  if k < 10 then\n    a += 1;\n    call r\n  else\n    skip\n  fi k < 10\nprocedure main\n  call r\n";
        let split = "k a\nprocedure r\n  if a == 0 then\n    assert k < 10;\n    k += 1;\n    call r;\n    k -= 1;\n    assert k < 10\n  else\n    k -= 10;\n    assert k < 10;\n    k += 11;\n    call r;\n    k -= 11;\n    assert k < 10;\n    k += 10\n  fi a == 0\nprocedure main\n  call r\n";
        let both = "n k a\nprocedure r\n  if n == 0 then\n    skip\n  else\n    n -= 1;\n    assert k < 64;\n    k += 1;\n    call r;\n    k -= 1;\n    assert k < 64;\n    n += 1\n  fi n == 0\nprocedure main\n  call r\n";
        for dir in [Dir::Forward, Dir::Backward] {
            let c = chain_of(edge, dir).expect("no wrap").expect("recursive");
            assert_eq!(c.activations, 1 << 31);
            assert!(!c.exhaustive);
            for bad in [wrap.as_str(), zero, split] {
                assert!(matches!(
                    chain_of(bad, dir),
                    Err(Unbounded::SelfCall {
                        why: Refused::Step,
                        ..
                    })
                ));
            }
            let b = chain_of(both, dir).expect("bounded").expect("recursive");
            assert_eq!(b.activations, 65);
            assert!(!b.exhaustive);
            assert_eq!(b.guards.len(), 1);
        }
    }
}
