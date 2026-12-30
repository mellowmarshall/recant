#![doc = "Negotiated-congestion maze router on the uniform multi-layer grid."]

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use crate::r4lal::tech::Tech;
use crate::rules::Layer;
use crate::shapes::Rect;

pub(crate) const FREE: u32 = 0;
pub(crate) const BLOCKED: u32 = u32::MAX;
pub(crate) const STEP: u64 = 10;
const WRONG_WAY: u64 = 25;
const VIA: u64 = 30;
const HISTORY: u64 = 8;
const MAX_ROUNDS: usize = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Node {
    pub(crate) l: u8,
    pub(crate) x: i32,
    pub(crate) y: i32,
}

impl Node {
    pub(crate) fn new(l: usize, x: i64, y: i64) -> Self {
        Self {
            l: l as u8,
            x: x as i32,
            y: y as i32,
        }
    }
}

pub(crate) struct NetReq {
    pub(crate) name: String,
    pub(crate) id: u32,
    pub(crate) terms: Vec<Vec<Node>>,
    pub(crate) margin: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Wiring {
    pub(crate) edges: Vec<(Node, Node)>,
}

pub(crate) struct Maze {
    nx: i32,
    ny: i32,
    nl: i32,
    layer_step: [u64; 4],
    owner: Vec<u32>,
    users: Vec<u16>,
    history: Vec<u32>,
    cost: Vec<u64>,
    stamp: Vec<u32>,
    from: Vec<u32>,
    epoch: u32,
    heap: BinaryHeap<Reverse<(u64, u64, u32)>>,
    occ_buf: Vec<usize>,
}

#[derive(Clone, Copy)]
struct Window {
    x0: i32,
    x1: i32,
    y0: i32,
    y1: i32,
}

impl Window {
    fn around<'a>(nodes: impl Iterator<Item = &'a Node>, pad: i32) -> Self {
        let start = Self {
            x0: i32::MAX,
            x1: i32::MIN,
            y0: i32::MAX,
            y1: i32::MIN,
        };
        let w = nodes.fold(start, |w, n| Self {
            x0: w.x0.min(n.x),
            x1: w.x1.max(n.x),
            y0: w.y0.min(n.y),
            y1: w.y1.max(n.y),
        });
        Self {
            x0: w.x0 - pad,
            x1: w.x1 + pad,
            y0: w.y0 - pad,
            y1: w.y1 + pad,
        }
    }

    fn has(&self, n: Node) -> bool {
        n.x >= self.x0 && n.x <= self.x1 && n.y >= self.y0 && n.y <= self.y1
    }

    fn distance(&self, n: Node) -> u64 {
        let dx = (self.x0 - n.x).max(n.x - self.x1).max(0);
        let dy = (self.y0 - n.y).max(n.y - self.y1).max(0);
        (dx + dy) as u64
    }
}

impl Maze {
    pub(crate) fn new(nx: i64, ny: i64, nl: usize) -> Self {
        let n = nx as usize * ny as usize * nl;
        Self {
            nx: nx as i32,
            ny: ny as i32,
            nl: nl as i32,
            layer_step: [STEP; 4],
            owner: vec![FREE; n],
            users: vec![0; n],
            history: vec![0; n],
            cost: vec![0; n],
            stamp: vec![0; n],
            from: vec![0; n],
            epoch: 0,
            heap: BinaryHeap::new(),
            occ_buf: Vec::new(),
        }
    }

    pub(crate) fn set_layer_steps(&mut self, steps: [u64; 4]) {
        self.layer_step = steps.map(|s| s.max(STEP));
    }

    fn inside(&self, n: Node) -> bool {
        n.x >= 0 && n.x < self.nx && n.y >= 0 && n.y < self.ny && i32::from(n.l) < self.nl
    }

    fn index(&self, n: Node) -> usize {
        ((i32::from(n.l) * self.ny + n.y) * self.nx + n.x) as usize
    }

    fn node(&self, i: usize) -> Node {
        let (nx, ny) = (self.nx as usize, self.ny as usize);
        Node::new(i / (nx * ny), (i % nx) as i64, (i / nx % ny) as i64)
    }

    pub(crate) fn claim(&mut self, n: Node, id: u32) -> Result<(), String> {
        if !self.inside(n) {
            return Err(format!("grid node {n:?} is outside the routing area"));
        }
        let i = self.index(n);
        if self.owner[i] != FREE && self.owner[i] != id {
            return Err(format!("grid node {n:?} is claimed by two nets"));
        }
        self.owner[i] = id;
        Ok(())
    }

    pub(crate) fn block(&mut self, n: Node) {
        if self.inside(n) {
            let i = self.index(n);
            if self.owner[i] == FREE {
                self.owner[i] = BLOCKED;
            }
        }
    }

    fn neighbors(&self, n: Node) -> impl Iterator<Item = (Node, u64)> + use<> {
        let along_x = n.l.is_multiple_of(2);
        let step = self.layer_step[usize::from(n.l).min(3)];
        let (cx, cy) = if along_x {
            (step, WRONG_WAY)
        } else {
            (WRONG_WAY, step)
        };
        let (l, x, y) = (n.l, n.x, n.y);
        [
            (Node { l, x: x - 1, y }, cx),
            (Node { l, x: x + 1, y }, cx),
            (Node { l, x, y: y - 1 }, cy),
            (Node { l, x, y: y + 1 }, cy),
            (Node { l: l + 1, x, y }, VIA),
            (
                Node {
                    l: l.wrapping_sub(1),
                    x,
                    y,
                },
                VIA,
            ),
        ]
        .into_iter()
    }

    fn search_pair(
        &mut self,
        start: Node,
        goal: Node,
        req_id: u32,
        pressure: u64,
        margin: i32,
    ) -> Option<Vec<Node>> {
        self.epoch += 1;
        let area = Window {
            x0: start.x.min(goal.x) - margin,
            x1: start.x.max(goal.x) + margin,
            y0: start.y.min(goal.y) - margin,
            y1: start.y.max(goal.y) + margin,
        };
        let si = self.index(start);
        let gi = self.index(goal);
        (self.stamp[si], self.cost[si], self.from[si]) = (self.epoch, 0, si as u32);
        let h0 = ((start.x - goal.x).abs() + (start.y - goal.y).abs()) as u64 * STEP;
        self.heap.clear();
        self.heap.push(Reverse((h0, 0u64, si as u32)));
        while let Some(Reverse((_, g, i))) = self.heap.pop() {
            let i = i as usize;
            if g > self.cost[i] {
                continue;
            }
            if i == gi {
                let mut path = vec![goal];
                let mut k = i;
                while self.from[k] as usize != k {
                    k = self.from[k] as usize;
                    path.push(self.node(k));
                }
                return Some(path);
            }
            let n = self.node(i);
            for (m, step) in self.neighbors(n) {
                if !self.inside(m) || !area.has(m) {
                    continue;
                }
                let j = self.index(m);
                if self.owner[j] != FREE && self.owner[j] != req_id {
                    continue;
                }
                let busy = u64::from(self.users[j]) * pressure;
                let next = g + step + u64::from(self.history[j]) * HISTORY + busy;
                if self.stamp[j] != self.epoch || next < self.cost[j] {
                    (self.stamp[j], self.cost[j], self.from[j]) = (self.epoch, next, i as u32);
                    let h = ((m.x - goal.x).abs() + (m.y - goal.y).abs()) as u64 * STEP;
                    self.heap.push(Reverse((next + h, next, j as u32)));
                }
            }
        }
        None
    }

    fn search(
        &mut self,
        tree: &BTreeSet<Node>,
        goals: &BTreeSet<Node>,
        req: &NetReq,
        pressure: u64,
        margin: i32,
    ) -> Option<Vec<Node>> {
        self.epoch += 1;
        let target = Window::around(goals.iter(), 0);
        let area = Window::around(goals.iter().chain(tree), margin);
        self.heap.clear();
        for &n in tree {
            let i = self.index(n);
            (self.stamp[i], self.cost[i], self.from[i]) = (self.epoch, 0, i as u32);
            self.heap
                .push(Reverse((target.distance(n) * STEP, 0u64, i as u32)));
        }
        while let Some(Reverse((_, g, i))) = self.heap.pop() {
            let i = i as usize;
            if g > self.cost[i] {
                continue;
            }
            let n = self.node(i);
            if goals.contains(&n) {
                let mut path = vec![n];
                let mut k = i;
                while self.from[k] as usize != k {
                    k = self.from[k] as usize;
                    path.push(self.node(k));
                }
                return Some(path);
            }
            for (m, step) in self.neighbors(n) {
                if !self.inside(m) || !area.has(m) {
                    continue;
                }
                let j = self.index(m);
                if self.owner[j] != FREE && self.owner[j] != req.id {
                    continue;
                }
                let busy = u64::from(self.users[j]) * pressure;
                let next = g + step + u64::from(self.history[j]) * HISTORY + busy;
                if self.stamp[j] != self.epoch || next < self.cost[j] {
                    (self.stamp[j], self.cost[j], self.from[j]) = (self.epoch, next, i as u32);
                    let f = next + target.distance(m) * STEP;
                    self.heap.push(Reverse((f, next, j as u32)));
                }
            }
        }
        None
    }

    fn route_net(&mut self, req: &NetReq, pressure: u64, round: i32) -> Result<Wiring, String> {
        let margin = req.margin + round / 4;
        if req.terms.len() == 2 && req.terms[0].len() == 1 && req.terms[1].len() == 1 {
            let (start, goal) = (req.terms[0][0], req.terms[1][0]);
            let path = self
                .search_pair(start, goal, req.id, pressure, margin)
                .or_else(|| self.search_pair(start, goal, req.id, pressure, self.nx.max(self.ny)))
                .ok_or_else(|| format!("no route for net {}", req.name))?;
            return Ok(Wiring {
                edges: path.windows(2).map(|w| (w[0], w[1])).collect(),
            });
        }
        let mut tree: BTreeSet<Node> = req.terms[0].iter().copied().collect();
        let mut rest: Vec<&Vec<Node>> = req.terms[1..].iter().collect();
        let mut out = Wiring::default();
        while !rest.is_empty() {
            let goals: BTreeSet<Node> = rest.iter().flat_map(|t| t.iter().copied()).collect();
            let path = self
                .search(&tree, &goals, req, pressure, margin)
                .or_else(|| self.search(&tree, &goals, req, pressure, self.nx.max(self.ny)))
                .ok_or_else(|| format!("no route for net {}", req.name))?;
            let hit = path[0];
            out.edges.extend(path.windows(2).map(|w| (w[0], w[1])));
            tree.extend(path);
            let k = rest
                .iter()
                .position(|t| t.contains(&hit))
                .ok_or("router lost a terminal")?;
            tree.extend(rest.swap_remove(k).iter().copied());
        }
        Ok(out)
    }

    fn occupy(&mut self, w: &Wiring, add: bool) {
        if w.edges.is_empty() {
            return;
        }
        self.occ_buf.clear();
        for &(a, b) in &w.edges {
            self.occ_buf.push(self.index(a));
            self.occ_buf.push(self.index(b));
        }
        self.occ_buf.sort_unstable();
        self.occ_buf.dedup();
        for &i in &self.occ_buf {
            if add {
                self.users[i] += 1;
            } else {
                self.users[i] -= 1;
            }
        }
    }

    fn conflicted(&self, w: &Wiring) -> bool {
        w.edges
            .iter()
            .any(|e| self.users[self.index(e.0)] > 1 || self.users[self.index(e.1)] > 1)
    }

    pub(crate) fn route_all(&mut self, nets: &[NetReq]) -> Result<Vec<Wiring>, String> {
        for req in nets {
            for &n in req.terms.iter().flatten() {
                self.claim(n, req.id)?;
            }
        }
        let mut done: Vec<Wiring> = vec![Wiring::default(); nets.len()];
        let mut todo: Vec<usize> = (0..nets.len()).collect();
        for round in 0..MAX_ROUNDS {
            let pressure = STEP * (1 + round as u64) * 2;
            for &k in &todo {
                let old = std::mem::take(&mut done[k]);
                self.occupy(&old, false);
                let new = self.route_net(&nets[k], pressure, round as i32)?;
                self.occupy(&new, true);
                done[k] = new;
            }
            todo = (0..nets.len())
                .filter(|&k| self.conflicted(&done[k]))
                .collect();
            if todo.is_empty() {
                return Ok(done);
            }
            for (h, &u) in self.history.iter_mut().zip(&self.users) {
                *h += u32::from(u.saturating_sub(1));
            }
        }
        let names: Vec<&str> = todo
            .iter()
            .take(6)
            .map(|&k| nets[k].name.as_str())
            .collect();
        Err(format!("routing congestion remains on nets {names:?}"))
    }
}

fn strips(points: &BTreeSet<(i32, i32)>) -> Vec<(i32, i32, i32)> {
    let mut out: Vec<(i32, i32, i32)> = Vec::new();
    for &(row, k) in points {
        match out.last_mut() {
            Some(s) if s.0 == row && s.2 == k => s.2 = k + 1,
            _ => out.push((row, k, k + 1)),
        }
    }
    out
}

#[doc = "Draw wires and vias for one routed net as maximal straight segments."]
pub(crate) fn draw(
    t: &Tech,
    w: &Wiring,
    pads: &[Node],
    dx: i64,
    dy: i64,
    out: &mut Vec<(Layer, Rect)>,
) {
    let mut across: BTreeMap<u8, BTreeSet<(i32, i32)>> = BTreeMap::new();
    let mut up: BTreeMap<u8, BTreeSet<(i32, i32)>> = BTreeMap::new();
    let mut cuts: BTreeSet<Node> = BTreeSet::new();
    let mut nodes: BTreeSet<Node> = pads.iter().copied().collect();
    for &(a, b) in &w.edges {
        nodes.extend([a, b]);
        let low = a.min(b);
        if a.l != b.l {
            cuts.insert(low);
        } else if a.y == b.y {
            across.entry(a.l).or_default().insert((a.y, low.x));
        } else {
            up.entry(a.l).or_default().insert((a.x, low.y));
        }
    }
    let at = |x: i32, y: i32| (i64::from(x) + dx, i64::from(y) + dy);
    let mut wired: BTreeSet<Node> = BTreeSet::new();
    for (&l, pts) in &across {
        for (y, x0, x1) in strips(pts) {
            out.push((t.metal(l.into()), t.wire(at(x0, y), at(x1, y))));
            wired.extend((x0..=x1).map(|x| Node { l, x, y }));
        }
    }
    for (&l, pts) in &up {
        for (x, y0, y1) in strips(pts) {
            out.push((t.metal(l.into()), t.wire(at(x, y0), at(x, y1))));
            wired.extend((y0..=y1).map(|y| Node { l, x, y }));
        }
    }
    for n in nodes.difference(&wired) {
        out.push((t.metal(n.l.into()), t.wire(at(n.x, n.y), at(n.x, n.y))));
    }
    for n in cuts {
        let (x, y) = at(n.x, n.y);
        out.push((t.via(n.l.into()), t.via_rect(x, y)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossing_nets_negotiate_disjoint_routes_and_blocked_nets_fail() {
        let term = |x, y| vec![Node::new(0, x, y)];
        let req = |id, a: (i64, i64), b: (i64, i64)| NetReq {
            name: format!("n{id}"),
            id,
            terms: vec![term(a.0, a.1), term(b.0, b.1)],
            margin: 2,
        };
        let nets = [req(1, (0, 2), (6, 2)), req(2, (3, 0), (3, 5))];
        let done = Maze::new(7, 6, 2).route_all(&nets).unwrap();
        let used =
            |w: &Wiring| -> BTreeSet<Node> { w.edges.iter().flat_map(|e| [e.0, e.1]).collect() };
        assert!(used(&done[0]).is_disjoint(&used(&done[1])));
        let mut walled = Maze::new(7, 6, 1);
        for y in 0..6 {
            walled.block(Node::new(0, 4, y));
        }
        assert!(walled.route_all(&nets[..1]).is_err());

        let mut cap_pref = Maze::new(24, 5, 4);
        cap_pref.set_layer_steps([12, 11, 10, 10]);
        let long = [NetReq {
            name: "long".into(),
            id: 1,
            terms: vec![vec![Node::new(1, 1, 2)], vec![Node::new(1, 22, 2)]],
            margin: 2,
        }];
        let routed = cap_pref.route_all(&long).unwrap();
        let m3_steps = routed[0]
            .edges
            .iter()
            .filter(|(a, b)| a.l == 2 && b.l == 2)
            .count();
        let m1_steps = routed[0]
            .edges
            .iter()
            .filter(|(a, b)| a.l == 0 && b.l == 0)
            .count();
        assert!(
            m3_steps >= 18 && m1_steps == 0,
            "m3={m3_steps} m1={m1_steps}"
        );
    }
}
