#![doc = "Incremental FM pass engine: gain maintenance, single-move and paired-swap selection, and best-prefix rollback."]

use super::fm::ActiveEdge;
use super::fm_balance::TierBound;

struct PassState<'a> {
    areas: &'a [i128],
    tiers: &'a [u8],
    bounds: &'a [TierBound; 2],
    edges: &'a [ActiveEdge],
    of: &'a [Vec<usize>],
    side: Vec<bool>,
    locked: Vec<bool>,
    n0: Vec<usize>,
    n1: Vec<usize>,
    gain: Vec<i128>,
    count1: [usize; 2],
    area1: [i128; 2],
    cur_cut: i128,
}

impl<'a> PassState<'a> {
    fn new(
        areas: &'a [i128],
        tiers: &'a [u8],
        bounds: &'a [TierBound; 2],
        edges: &'a [ActiveEdge],
        of: &'a [Vec<usize>],
        side: Vec<bool>,
    ) -> Self {
        let n = areas.len();
        let mut st = Self {
            areas,
            tiers,
            bounds,
            edges,
            of,
            side,
            locked: vec![false; n],
            n0: vec![0; edges.len()],
            n1: vec![0; edges.len()],
            gain: vec![0; n],
            count1: [0; 2],
            area1: [0; 2],
            cur_cut: 0,
        };
        st.rebuild();
        st
    }

    fn rebuild(&mut self) {
        self.locked.fill(false);
        self.count1 = [0; 2];
        self.area1 = [0; 2];
        for i in 0..self.side.len() {
            if self.side[i] {
                let t = usize::from(self.tiers[i]);
                self.count1[t] += 1;
                self.area1[t] += self.areas[i];
            }
        }
        self.cur_cut = 0;
        for (eid, e) in self.edges.iter().enumerate() {
            let mut c0 = usize::from(e.fixed0);
            let mut c1 = usize::from(e.fixed1);
            for &v in &e.nodes {
                if self.side[v] {
                    c1 += 1;
                } else {
                    c0 += 1;
                }
            }
            self.n0[eid] = c0;
            self.n1[eid] = c1;
            if c0 > 0 && c1 > 0 {
                self.cur_cut += e.weight;
            }
        }
        for v in 0..self.side.len() {
            let mut g = 0i128;
            let s = self.side[v];
            for &eid in &self.of[v] {
                let (fc, tc) = if s {
                    (self.n1[eid], self.n0[eid])
                } else {
                    (self.n0[eid], self.n1[eid])
                };
                if fc == 1 && tc > 0 {
                    g += self.edges[eid].weight;
                } else if tc == 0 && fc > 1 {
                    g -= self.edges[eid].weight;
                }
            }
            self.gain[v] = g;
        }
    }

    fn is_feasible(&self) -> bool {
        self.bounds[0].allows(self.count1[0], self.area1[0])
            && self.bounds[1].allows(self.count1[1], self.area1[1])
    }

    fn apply_flip(&mut self, v: usize) {
        let from_one = self.side[v];
        let t = usize::from(self.tiers[v]);
        let area = self.areas[v];
        self.cur_cut -= self.gain[v];
        self.locked[v] = true;
        self.side[v] = !from_one;
        if from_one {
            self.count1[t] -= 1;
            self.area1[t] -= area;
        } else {
            self.count1[t] += 1;
            self.area1[t] += area;
        }
        for &eid in &self.of[v] {
            let e = &self.edges[eid];
            let w = e.weight;
            let (fc, tc) = if from_one {
                (self.n1[eid], self.n0[eid])
            } else {
                (self.n0[eid], self.n1[eid])
            };
            if tc == 0 {
                for &u in &e.nodes {
                    if !self.locked[u] {
                        self.gain[u] += w;
                    }
                }
            } else if tc == 1 {
                for &u in &e.nodes {
                    if !self.locked[u] && self.side[u] != from_one {
                        self.gain[u] -= w;
                    }
                }
            }
            if from_one {
                self.n1[eid] -= 1;
                self.n0[eid] += 1;
            } else {
                self.n0[eid] -= 1;
                self.n1[eid] += 1;
            }
            let fc_after = fc - 1;
            if fc_after == 0 {
                for &u in &e.nodes {
                    if !self.locked[u] {
                        self.gain[u] -= w;
                    }
                }
            } else if fc_after == 1 {
                for &u in &e.nodes {
                    if !self.locked[u] && self.side[u] == from_one {
                        self.gain[u] += w;
                    }
                }
            }
        }
    }

    fn pick_single(&self) -> Option<usize> {
        let mut best: Option<(i128, i128, usize)> = None;
        for v in 0..self.side.len() {
            if self.locked[v] {
                continue;
            }
            let t = usize::from(self.tiers[v]);
            let a = self.areas[v];
            let (nc, na) = if self.side[v] {
                (self.count1[t] - 1, self.area1[t] - a)
            } else {
                (self.count1[t] + 1, self.area1[t] + a)
            };
            if !self.bounds[t].allows(nc, na) {
                continue;
            }
            let bal_err = (self.bounds[t].total_area - 2 * na).abs();
            let key = (self.gain[v], -bal_err, usize::MAX - v);
            if best.is_none_or(|b| key > b) {
                best = Some(key);
            }
        }
        best.map(|(_, _, inv)| usize::MAX - inv)
    }

    fn pick_swap_pair(&self) -> Option<(usize, usize)> {
        let mut best: Option<(i128, i128, usize, usize)> = None;
        for u in 0..self.side.len() {
            if self.locked[u] || self.side[u] {
                continue;
            }
            let tu = usize::from(self.tiers[u]);
            let au = self.areas[u];
            for v in 0..self.side.len() {
                if self.locked[v] || !self.side[v] || usize::from(self.tiers[v]) != tu {
                    continue;
                }
                let av = self.areas[v];
                let na = self.area1[tu] + au - av;
                if !self.bounds[tu].allows(self.count1[tu], na) {
                    continue;
                }
                let mut g = self.gain[u] + self.gain[v];
                for &eid in &self.of[u] {
                    if self.edges[eid].nodes.binary_search(&v).is_ok() {
                        let c0 = self.n0[eid];
                        let c1 = self.n1[eid];
                        let w = self.edges[eid].weight;
                        if c0 == 1 && c1 == 1 {
                            g -= 2 * w;
                        } else if (c0 == 1 && c1 > 1) || (c1 == 1 && c0 > 1) {
                            g -= w;
                        }
                    }
                }
                let bal_err = (self.bounds[tu].total_area - 2 * na).abs();
                let key = (g, -bal_err, usize::MAX - u, usize::MAX - v);
                if best.is_none_or(|b| key > b) {
                    best = Some(key);
                }
            }
        }
        best.map(|(_, _, iu, iv)| (usize::MAX - iu, usize::MAX - iv))
    }

    fn total_imbalance(&self) -> i128 {
        (0..2)
            .map(|t| (self.bounds[t].total_area - 2 * self.area1[t]).abs())
            .sum()
    }
}

pub(super) fn refine_start(
    areas: &[i128],
    tiers: &[u8],
    bounds: &[TierBound; 2],
    edges: &[ActiveEdge],
    of: &[Vec<usize>],
    init: Vec<bool>,
    max_passes: usize,
) -> (Vec<bool>, i128, usize, usize) {
    let n = areas.len();
    let mut state = PassState::new(areas, tiers, bounds, edges, of, init);
    let mut best_cut = state.cur_cut;
    let mut best_imb = state.total_imbalance();
    let mut moves_applied = 0usize;
    let mut improving_passes = 0usize;
    if max_passes == 0 {
        return (state.side, best_cut, 0, 0);
    }
    let mut start_side = vec![false; n];
    let mut history: Vec<(Vec<usize>, i128, i128, bool)> = Vec::with_capacity(n);

    for _ in 0..max_passes {
        start_side.copy_from_slice(&state.side);
        state.rebuild();
        let start_ok = state.is_feasible();
        history.clear();
        let mut unlocked_left = n;
        while unlocked_left > 0 {
            if let Some(v) = state.pick_single() {
                state.apply_flip(v);
                unlocked_left -= 1;
                moves_applied += 1;
                history.push((
                    vec![v],
                    state.cur_cut,
                    state.total_imbalance(),
                    state.is_feasible(),
                ));
            } else if let Some((u, v)) = state.pick_swap_pair() {
                state.apply_flip(u);
                state.apply_flip(v);
                unlocked_left -= 2;
                moves_applied += 2;
                history.push((
                    vec![u, v],
                    state.cur_cut,
                    state.total_imbalance(),
                    state.is_feasible(),
                ));
            } else {
                break;
            }
        }
        let best_step = history
            .iter()
            .enumerate()
            .filter(|(_, (_, _, _, ok))| *ok)
            .min_by_key(|(idx, (_, cut, imb, _))| (*cut, *imb, *idx));
        state.side.copy_from_slice(&start_side);
        match best_step {
            Some((idx, (_, cut, imb, _)))
                if !start_ok || *cut < best_cut || (*cut == best_cut && *imb < best_imb) =>
            {
                for (nodes, _, _, _) in &history[..=idx] {
                    for &v in nodes {
                        state.side[v] = !state.side[v];
                    }
                }
                best_cut = *cut;
                best_imb = *imb;
                improving_passes += 1;
            }
            _ => break,
        }
    }
    (state.side, best_cut, moves_applied, improving_passes)
}
