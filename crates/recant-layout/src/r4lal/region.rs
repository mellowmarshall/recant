#![doc = "Exact Manhattan region operations: unions, booleans, runs, areas, and a spatial index."]

use std::collections::{BTreeMap, HashMap};

use crate::shapes::Rect;

type Spans = Vec<(i64, i64)>;
type Events = BTreeMap<i64, Vec<(bool, (i64, i64))>>;

pub(crate) struct Slab {
    pub(crate) y0: i64,
    pub(crate) y1: i64,
    pub(crate) runs: Spans,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BoolOp {
    And,
    AndNot,
}

pub(crate) fn transpose(rects: &[Rect]) -> Vec<Rect> {
    rects
        .iter()
        .map(|r| Rect::new(r.y0, r.x0, r.y1, r.x1))
        .collect()
}

fn merged_spans(active: &BTreeMap<(i64, i64), u32>) -> Spans {
    let mut out: Spans = Vec::new();
    for &(x0, x1) in active.keys() {
        match out.last_mut() {
            Some(last) if x0 <= last.1 => last.1 = last.1.max(x1),
            _ => out.push((x0, x1)),
        }
    }
    out
}

fn y_events(rects: &[Rect]) -> Events {
    let mut ev = Events::new();
    for r in rects.iter().filter(|r| r.w() > 0 && r.h() > 0) {
        ev.entry(r.y0).or_default().push((true, (r.x0, r.x1)));
        ev.entry(r.y1).or_default().push((false, (r.x0, r.x1)));
    }
    ev
}

fn apply(active: &mut BTreeMap<(i64, i64), u32>, events: &[(bool, (i64, i64))]) {
    for &(open, span) in events {
        if open {
            *active.entry(span).or_insert(0) += 1;
        } else if let Some(n) = active.get_mut(&span) {
            *n -= 1;
            if *n == 0 {
                active.remove(&span);
            }
        }
    }
}

pub(crate) fn slabs(rects: &[Rect]) -> Vec<Slab> {
    let ev = y_events(rects);
    let ys: Vec<i64> = ev.keys().copied().collect();
    let mut active = BTreeMap::new();
    let mut out: Vec<Slab> = Vec::with_capacity(ys.len());
    for (i, y) in ys.iter().enumerate() {
        apply(&mut active, &ev[y]);
        let Some(&y1) = ys.get(i + 1) else { break };
        let runs = merged_spans(&active);
        match out.last_mut() {
            Some(last) if last.y1 == *y && last.runs == runs => last.y1 = y1,
            _ => out.push(Slab { y0: *y, y1, runs }),
        }
    }
    out
}

fn span_op(a: &Spans, b: &Spans, op: BoolOp) -> Spans {
    let mut out = Vec::new();
    for &(x0, x1) in a {
        let mut cur = x0;
        for &(b0, b1) in b.iter().filter(|s| s.1 > x0 && s.0 < x1) {
            match op {
                BoolOp::And => out.push((x0.max(b0), x1.min(b1))),
                BoolOp::AndNot => {
                    if b0 > cur {
                        out.push((cur, b0));
                    }
                    cur = cur.max(b1);
                }
            }
        }
        if op == BoolOp::AndNot && cur < x1 {
            out.push((cur, x1));
        }
    }
    out
}

pub(crate) fn boolean(a: &[Rect], b: &[Rect], op: BoolOp) -> Vec<Rect> {
    let (ea, eb) = (y_events(a), y_events(b));
    let mut ys: Vec<i64> = ea.keys().chain(eb.keys()).copied().collect();
    ys.sort_unstable();
    ys.dedup();
    let (mut aa, mut ab) = (BTreeMap::new(), BTreeMap::new());
    let mut open: HashMap<(i64, i64), i64> = HashMap::new();
    let mut out = Vec::new();
    for (i, y) in ys.iter().enumerate() {
        if let Some(e) = ea.get(y) {
            apply(&mut aa, e);
        }
        if let Some(e) = eb.get(y) {
            apply(&mut ab, e);
        }
        let runs = if i + 1 < ys.len() {
            span_op(&merged_spans(&aa), &merged_spans(&ab), op)
        } else {
            Vec::new()
        };
        let mut next = HashMap::with_capacity(runs.len());
        for s in runs {
            next.insert(s, open.remove(&s).unwrap_or(*y));
        }
        out.extend(open.drain().map(|((x0, x1), y0)| Rect::new(x0, y0, x1, *y)));
        open = next;
    }
    out.sort_unstable_by_key(|r| (r.y0, r.x0));
    out
}

pub(crate) fn area(rects: &[Rect]) -> i64 {
    slabs(rects)
        .iter()
        .map(|s| (s.y1 - s.y0) * s.runs.iter().map(|r| r.1 - r.0).sum::<i64>())
        .sum()
}

pub(crate) fn covers(rects: &[Rect], target: &Rect) -> bool {
    boolean(std::slice::from_ref(target), rects, BoolOp::AndNot).is_empty()
}

pub(crate) fn overlaps(a: &Rect, b: &Rect) -> bool {
    a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1
}

pub(crate) fn abuts(a: &Rect, b: &Rect) -> bool {
    let ox = a.x1.min(b.x1) - a.x0.max(b.x0);
    let oy = a.y1.min(b.y1) - a.y0.max(b.y0);
    ox >= 0 && oy >= 0 && (ox > 0 || oy > 0)
}

pub(crate) fn grow(r: &Rect, d: i64) -> Rect {
    Rect {
        x0: r.x0 - d,
        y0: r.y0 - d,
        x1: r.x1 + d,
        y1: r.y1 + d,
    }
}

const BIN: i64 = 800;

pub(crate) struct RectIndex<'a> {
    rects: &'a [Rect],
    bins: HashMap<(i64, i64), Vec<u32>>,
}

impl<'a> RectIndex<'a> {
    pub(crate) fn new(rects: &'a [Rect]) -> Self {
        let mut bins: HashMap<(i64, i64), Vec<u32>> = HashMap::new();
        for (i, r) in rects.iter().enumerate() {
            for bx in r.x0.div_euclid(BIN)..=r.x1.div_euclid(BIN) {
                for by in r.y0.div_euclid(BIN)..=r.y1.div_euclid(BIN) {
                    bins.entry((bx, by)).or_default().push(i as u32);
                }
            }
        }
        Self { rects, bins }
    }

    pub(crate) fn near(&self, q: &Rect) -> Vec<usize> {
        let mut hits = Vec::new();
        for bx in q.x0.div_euclid(BIN)..=q.x1.div_euclid(BIN) {
            for by in q.y0.div_euclid(BIN)..=q.y1.div_euclid(BIN) {
                if let Some(v) = self.bins.get(&(bx, by)) {
                    hits.extend(v.iter().map(|&i| i as usize));
                }
            }
        }
        hits.sort_unstable();
        hits.dedup();
        hits.retain(|&i| self.rects[i].touches(q));
        hits
    }

    pub(crate) fn rects_near(&self, q: &Rect) -> Vec<Rect> {
        self.near(q).into_iter().map(|i| self.rects[i]).collect()
    }
}

pub(crate) struct UnionFind(Vec<usize>);

impl UnionFind {
    pub(crate) fn new(n: usize) -> Self {
        Self((0..n).collect())
    }

    pub(crate) fn find(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    pub(crate) fn join(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            self.0[ra.max(rb)] = ra.min(rb);
        }
    }
}

pub(crate) fn join_touching(rects: &[Rect], base: usize, uf: &mut UnionFind) {
    let idx = RectIndex::new(rects);
    for (i, r) in rects.iter().enumerate() {
        for j in idx.near(r) {
            if j > i && abuts(r, &rects[j]) {
                uf.join(base + i, base + j);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn booleans_and_areas_are_exact_on_overlapping_rects() {
        let a = [Rect::new(0, 0, 10, 10), Rect::new(5, 5, 20, 10)];
        let b = [Rect::new(4, 0, 6, 10)];
        assert_eq!(area(&a), 100 + 50);
        assert_eq!(area(&boolean(&a, &b, BoolOp::And)), 20);
        assert_eq!(area(&boolean(&a, &b, BoolOp::AndNot)), 130);
        assert!(covers(&a, &Rect::new(2, 6, 18, 9)));
        assert!(!covers(&a, &Rect::new(2, 4, 18, 9)));
        assert!(!abuts(&Rect::new(0, 0, 5, 5), &Rect::new(5, 5, 9, 9)));
        assert!(abuts(&Rect::new(0, 0, 5, 5), &Rect::new(5, 0, 9, 9)));
        assert_eq!(area(&transpose(&a)), area(&a));
    }
}
