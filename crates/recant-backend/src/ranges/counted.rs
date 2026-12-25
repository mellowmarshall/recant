use super::assertion::{Edge, dead, labelled};
use super::{Fact, indexed};
use crate::zeros::SlotIndex;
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

fn post(p: &Proc, k: usize, x: usize, mut r: Interval, slots: &mut SlotIndex) -> Interval {
    let b = &p.blocks[k];
    slots.reset(b.head.values());
    for i in &b.body {
        if slots.step_written(i).may_write(x) {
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
    }
    if slots.at(x) == b.tail.values().at(x) {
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
    let mut slots = SlotIndex::default();
    while let Some(k) = todo.pop_front() {
        let end = post(p, k, x, heads[k].unwrap(), &mut slots);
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
    es: &[Edge],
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
    let mut slots = SlotIndex::default();
    let mut inverse: Option<(Proc, Vec<Edge>)> = None;
    for x in counters {
        let mut sites = Vec::new();
        for (k, b) in p.blocks.iter().enumerate() {
            slots.reset(b.head.values());
            let mut changes = false;
            let start = sites.len();
            for (j, i) in b.body.iter().enumerate() {
                if let Instr::Mem { addr, .. } = i
                    && let Some((v, base)) = indexed(addr)
                    && slots.at(x) == v
                    && !listed.contains(&(k, j))
                {
                    sites.push((k, j, base));
                }
                changes |= slots.step_written(i).may_write(x);
            }
            if changes || slots.at(x) != b.tail.values().at(x) {
                sites.truncate(start);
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
        let forward = intervals(p, es, x, &cuts);
        let (inv, inv_es) = inverse.get_or_insert_with(|| {
            let inv = recant_mir::invert::proc(p);
            let inv_es = labelled(&inv);
            (inv, inv_es)
        });
        let back = intervals(inv, inv_es, x, &cuts);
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
