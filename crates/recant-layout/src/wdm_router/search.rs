//! Each A* edge spans a complete straight run, so a crossing is always
//! strictly inside an edge and never a turn or an intermediate grid stop.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

use super::{Floorplan, Pad, Point};
use crate::island_floorplan::Edge;
use crate::shapes::Rect;

pub(super) fn distance(a: Point, b: Point) -> i64 {
    (a.0 - b.0).abs() + (a.1 - b.1).abs()
}

fn near(p: Point, q: Point, gap: i64) -> bool {
    (p.0 - q.0).pow(2) + (p.1 - q.1).pow(2) < gap * gap
}

fn line(a: Point, b: Point) -> Rect {
    Rect::new(a.0, a.1, b.0, b.1)
}

fn conflict(a: Rect, b: Rect, gap: i64) -> bool {
    let dx = (a.x0 - b.x1).max(b.x0 - a.x1).max(0);
    let dy = (a.y0 - b.y1).max(b.y0 - a.y1).max(0);
    dx * dx + dy * dy < gap * gap
}

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
pub(super) struct Path {
    pub points: Vec<Point>,
    pub hits: Vec<(usize, Point)>,
    length: i64,
}

impl Path {
    fn tip(&self) -> Point {
        self.points[self.points.len() - 1]
    }
}

pub(super) struct Board<'a> {
    die: &'a Floorplan,
    occupied: Vec<(usize, Rect)>,
    bends: Vec<Point>,
    pub crossings: Vec<Point>,
}

impl<'a> Board<'a> {
    pub fn new(die: &'a Floorplan) -> Self {
        Self {
            die,
            occupied: Vec::new(),
            bends: Vec::new(),
            crossings: Vec::new(),
        }
    }

    pub fn add(&mut self, id: usize, points: &[Point]) {
        self.occupied
            .extend(points.windows(2).map(|p| (id, line(p[0], p[1]))));
        self.bends.extend_from_slice(&points[1..points.len() - 1]);
    }

    fn legal_segment(
        &self,
        path: &Path,
        q: Point,
        [tx, rx]: [Pad; 2],
    ) -> Option<Vec<(usize, Point)>> {
        let p = path.tip();
        let first = path.points.len() == 1;
        let last = q == rx.point;
        let r = self.die.rules;
        if distance(p, q) < 2 * r.min_bend_radius_um
            || (first && !tx.edge.outward(p, q))
            || (last && !rx.edge.outward(q, p))
        {
            return None;
        }
        let run = line(p, q);
        for (i, island) in self.die.islands.iter().enumerate() {
            let guard = island.keepout();
            if guard.touches(&run)
                && !(first && i == tx.island && !guard.touches(&line(q, q)))
                && !(last && i == rx.island && !guard.touches(&line(p, p)))
            {
                return None;
            }
        }
        let clearance = r.min_crossing_clearance_um;
        let spacing = r.min_waveguide_spacing_um;
        if !last
            && (self.crossings.iter().any(|&c| near(c, q, clearance))
                || path.hits.iter().any(|&(_, c)| near(c, q, clearance)))
        {
            return None;
        }
        for w in path.points.windows(2).rev().skip(1) {
            let old = line(w[0], w[1]);
            if old.touches(&run) || (old.w() == 0) == (run.w() == 0) && conflict(old, run, spacing)
            {
                return None;
            }
        }
        let mut hits = Vec::new();
        for &(id, old) in &self.occupied {
            if (old.w() == 0) == (run.w() == 0) {
                if conflict(old, run, spacing) {
                    return None;
                }
            } else if old.touches(&run) {
                let (h, v) = if run.h() == 0 { (run, old) } else { (old, run) };
                let c = (v.x0, h.y0);
                if c.0 <= h.x0
                    || c.0 >= h.x1
                    || c.1 <= v.y0
                    || c.1 >= v.y1
                    || self
                        .crossings
                        .iter()
                        .chain(&self.bends)
                        .any(|&b| near(b, c, clearance))
                    || path.points[1..].iter().any(|&b| near(b, c, clearance))
                    || (!last && near(q, c, clearance))
                    || path
                        .hits
                        .iter()
                        .chain(&hits)
                        .any(|&(_, b)| near(b, c, clearance))
                {
                    return None;
                }
                hits.push((id, c));
            }
        }
        Some(hits)
    }

    pub fn find(&self, pads: [Pad; 2]) -> Result<Path, String> {
        let mut work = 0;
        let path = self.search(pads, &mut work);
        recant_meter::charge(recant_meter::Unit::Route, work);
        path
    }

    /// A state is a bend and the axis of the next run. Pad coordinates
    /// augment the pitch grid for direct access even at off-grid offsets.
    /// The remaining propagation loss is an admissible Manhattan heuristic.
    /// Finite nonnegative dB costs sort by their unsigned IEEE bit patterns.
    /// Bound each attempt to two million candidate runs and 65,536 states.
    fn search(&self, pads: [Pad; 2], work: &mut u64) -> Result<Path, String> {
        let [tx, rx] = pads;
        let r = self.die.rules;
        let start = Path {
            points: vec![tx.point],
            hits: Vec::new(),
            length: 0,
        };
        let horizontal = matches!(tx.edge, Edge::East | Edge::West);
        let mut queue = BinaryHeap::from([Reverse((0, 0, horizontal, start))]);
        let mut best = BTreeMap::new();
        while let Some(Reverse((_, cost, horizontal, path))) = queue.pop() {
            let p = path.tip();
            if p == rx.point {
                return Ok(path);
            }
            if best.get(&(p, horizontal)).is_some_and(|&v| v < cost) {
                continue;
            }
            let (limit, target) = if horizontal {
                (self.die.width_um, rx.point.0)
            } else {
                (self.die.height_um, rx.point.1)
            };
            let grid = (0..=limit)
                .step_by(r.track_pitch_um as usize)
                .filter(|&x| x != target);
            for x in std::iter::once(target).chain(grid) {
                *work += 1;
                if *work > 2_000_000 || best.len() > 65_536 {
                    return Err("WDM search budget exhausted".into());
                }
                let q = if horizontal { (x, p.1) } else { (p.0, x) };
                let Some(hits) = self.legal_segment(&path, q, pads) else {
                    continue;
                };
                let length = path.length + distance(p, q);
                let bends = path.points.len() - usize::from(q == rx.point);
                let crossings = path.hits.len() + hits.len();
                let loss = r.propagation(length)
                    + bends as f64 * r.bend_loss_db
                    + (2 * crossings) as f64 * r.crossing_loss_db;
                let estimate = loss + r.propagation(distance(q, rx.point));
                let key = (q, !horizontal);
                if !estimate.is_finite() || best.get(&key).is_some_and(|&v| v <= loss.to_bits()) {
                    continue;
                }
                best.insert(key, loss.to_bits());
                let mut next = path.clone();
                next.points.push(q);
                next.hits.extend(hits);
                next.length = length;
                if q == rx.point && bends == 0 && crossings == 0 {
                    return Ok(next);
                }
                queue.push(Reverse((
                    estimate.to_bits(),
                    loss.to_bits(),
                    !horizontal,
                    next,
                )));
            }
        }
        Err("no legal WDM path".into())
    }
}
