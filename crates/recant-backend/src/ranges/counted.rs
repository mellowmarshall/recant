use super::assertion::{Edge, dead, labelled};
use super::{Fact, indexed};
use crate::zeros::{step_slots, written};
use recant_mir::ir::{BinOp, Expr, Instr, Link, Proc, Region, UpdateOp};
use std::collections::{BTreeSet, VecDeque};

type Interval = (u32, u32);
const FULL: Interval = (0, u32::MAX);

fn equal(link: &Link) -> Option<(usize, u32)> {
    let Link::Fork(f) = link else { return None };
    let Expr::Bin(BinOp::Eq, a, b) = &f.cond else {
        return None;
    };
    let (Expr::Val(v), Expr::Lit(n)) = (&**a, &**b) else {
        return None;
    };
    Some((f.values.position(*v)?, *n))
}

fn refine(r: Interval, link: &Link, arm: usize, x: usize) -> Option<Interval> {
    let Some((_, n)) = equal(link).filter(|(i, _)| *i == x) else {
        return Some(r);
    };
    match (arm, r) {
        (0, (lo, hi)) => (lo <= n && n <= hi).then_some((n, n)),
        (_, (lo, hi)) if lo == hi && lo == n => None,
        (_, (lo, hi)) if lo == n => Some((lo + 1, hi)),
        (_, (lo, hi)) if hi == n => Some((lo, hi - 1)),
        _ => Some(r),
    }
}

fn post(p: &Proc, k: usize, x: usize, mut r: Interval) -> Interval {
    let b = &p.blocks[k];
    let mut slots = b.head.values().to_vec();
    for i in &b.body {
        if written(i, &slots).is_none_or(|w| w.contains(&x)) {
            r = match i {
                Instr::Update {
                    op,
                    e: Expr::Lit(n),
                    ..
                } => match op {
                    UpdateOp::Add if r.1.checked_add(*n).is_some() => (r.0 + n, r.1 + n),
                    UpdateOp::Sub if r.0 >= *n => (r.0 - n, r.1 - n),
                    UpdateOp::Xor if r.0 == r.1 => (r.0 ^ n, r.0 ^ n),
                    _ => FULL,
                },
                _ => FULL,
            };
        }
        step_slots(i, &mut slots);
    }
    if slots[x] == b.tail.values().at(x) {
        r
    } else {
        FULL
    }
}

fn intervals(p: &Proc, es: &[Edge], x: usize, cuts: &BTreeSet<u32>) -> Vec<Option<Interval>> {
    let n = p.blocks.len();
    let mut succs: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (ei, e) in es.iter().enumerate() {
        if !dead(p, e) {
            succs[e.0].push(ei);
        }
    }
    let mut heads = vec![None; n];
    let mut todo = VecDeque::new();
    for (k, b) in p.blocks.iter().enumerate() {
        if matches!(b.head, Link::Ends(_)) {
            heads[k] = Some(FULL);
            todo.push_back(k);
        }
    }
    while let Some(k) = todo.pop_front() {
        let end = post(p, k, x, heads[k].unwrap());
        for &ei in &succs[k] {
            let (_, t, s, h) = es[ei];
            let r = refine(end, &p.blocks[k].tail, t, x)
                .and_then(|r| refine(r, &p.blocks[s].head, h, x));
            if let Some((mut lo, mut hi)) = r {
                if let Some((a, b)) = heads[s] {
                    lo = lo.min(a);
                    hi = hi.max(b);
                }
                let range = Some((
                    *cuts.range(..=lo).next_back().unwrap(),
                    *cuts.range(hi..).next().unwrap(),
                ));
                if heads[s] != range {
                    heads[s] = range;
                    todo.push_back(s);
                }
            }
        }
    }
    heads
}

pub(super) fn extend(
    p: &Proc,
    msize: u32,
    facts: &mut [Vec<Fact>],
    listed: &mut Vec<(usize, usize)>,
) {
    let mut counters = BTreeSet::new();
    for b in &p.blocks {
        if matches!(&b.head,Link::Fork(f) if f.region==Region::Loop)
            && let Some((x, _)) = equal(&b.head)
        {
            counters.insert(x);
        }
    }
    for x in counters {
        let mut sites = Vec::new();
        for (k, b) in p.blocks.iter().enumerate() {
            let mut slots = b.head.values().to_vec();
            let mut changes = false;
            for (j, i) in b.body.iter().enumerate() {
                if let Instr::Mem { addr, .. } = i
                    && let Some((v, base)) = indexed(addr)
                    && slots[x] == v
                    && !listed.contains(&(k, j))
                {
                    sites.push((k, j, base));
                }
                changes |= written(i, &slots).is_none_or(|w| w.contains(&x));
                step_slots(i, &mut slots);
            }
            if changes || slots[x] != b.tail.values().at(x) {
                sites.retain(|(b, _, _)| *b != k);
            }
        }
        if sites.is_empty() {
            continue;
        }
        let cuts: BTreeSet<_> = p
            .blocks
            .iter()
            .flat_map(|b| [&b.head, &b.tail])
            .filter_map(equal)
            .filter(|(slot, _)| *slot == x)
            .flat_map(|(_, n)| [n.saturating_sub(1), n, n.saturating_add(1)])
            .chain([0, u32::MAX])
            .collect();
        let forward = intervals(p, &labelled(p), x, &cuts);
        let inverse = recant_mir::invert::proc(p);
        let back = intervals(&inverse, &labelled(&inverse), x, &cuts);
        let old = listed.len();
        for (k, j, base) in sites {
            let fits = |(_, hi): Interval| u64::from(base) + u64::from(hi) < u64::from(msize);
            if forward[k].is_some_and(fits) && back[p.blocks.len() - 1 - k].is_some_and(fits) {
                listed.push((k, j));
            }
        }
        if listed.len() == old {
            continue;
        }
        for (fs, r) in facts.iter_mut().zip(forward) {
            match r {
                Some(FULL) => {}
                None => fs.push(Fact::Dead),
                Some((lo, hi)) => fs.push(Fact::OffsetBelow(x, lo.wrapping_neg(), hi - lo + 1)),
            }
        }
    }
}
