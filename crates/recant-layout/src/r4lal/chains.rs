#![doc = "Diffusion-sharing transistor chains and their annealed strip placement."]

use std::collections::BTreeMap;

use crate::r4lal::spice_in::{Fet, FetNet};

const MAX_CHAIN: usize = 8;
const ANNEAL_STEPS: u32 = 60_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Chain {
    pub(crate) pmos: bool,
    pub(crate) w_nm: i64,
    pub(crate) nodes: Vec<usize>,
    pub(crate) gates: Vec<usize>,
}

impl Chain {
    pub(crate) fn columns(&self) -> i64 {
        (self.nodes.len() + self.gates.len()) as i64
    }

    fn flip(&mut self) {
        self.nodes.reverse();
        self.gates.reverse();
    }

    fn split(mut self, out: &mut Vec<Self>) {
        while self.gates.len() > MAX_CHAIN {
            let half = self.gates.len().div_ceil(2);
            let gates = self.gates.split_off(half);
            let nodes = self.nodes[half..].to_vec();
            self.nodes.truncate(half + 1);
            let tail = Self {
                nodes,
                gates,
                ..self.clone()
            };
            tail.split(out);
        }
        out.push(self);
    }
}

fn trails(fets: &[&Fet]) -> Vec<(Vec<usize>, Vec<usize>)> {
    let mut adj: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
    for (i, f) in fets.iter().enumerate() {
        adj.entry(f.d).or_default().push((i, f.s));
        adj.entry(f.s).or_default().push((i, f.d));
    }
    let mut used = vec![false; fets.len()];
    let mut out = Vec::new();
    loop {
        let open = |used: &[bool], v: &usize| adj[v].iter().filter(|e| !used[e.0]).count();
        let start = adj
            .keys()
            .filter(|v| open(&used, v) > 0)
            .max_by_key(|v| (open(&used, v) % 2, open(&used, v)));
        let Some(&start) = start else { return out };
        let mut stack: Vec<(usize, Option<usize>)> = vec![(start, None)];
        let mut walk: Vec<(usize, Option<usize>)> = Vec::new();
        while let Some(&(v, via)) = stack.last() {
            match adj[&v].iter().find(|e| !used[e.0]) {
                Some(&(e, to)) => {
                    used[e] = true;
                    stack.push((to, Some(e)));
                }
                None => {
                    stack.pop();
                    walk.push((v, via));
                }
            }
        }
        let (mut nodes, mut edges) = (vec![walk[0].0], Vec::new());
        for pair in walk.windows(2) {
            let e = pair[0].1;
            let joined = e.filter(|&e| {
                let f = fets[e];
                (f.d, f.s) == (pair[0].0, pair[1].0) || (f.s, f.d) == (pair[0].0, pair[1].0)
            });
            match joined {
                Some(e) => {
                    edges.push(e);
                    nodes.push(pair[1].0);
                }
                None => {
                    if let Some(e) = e {
                        used[e] = false;
                    }
                    if !edges.is_empty() {
                        out.push((std::mem::take(&mut nodes), std::mem::take(&mut edges)));
                    }
                    nodes = vec![pair[1].0];
                }
            }
        }
        if !edges.is_empty() {
            out.push((nodes, edges));
        }
    }
}

pub(crate) fn build_chains(net: &FetNet) -> Vec<Chain> {
    let mut groups: BTreeMap<(bool, i64), Vec<&Fet>> = BTreeMap::new();
    for f in &net.fets {
        groups.entry((f.pmos, f.w_nm)).or_default().push(f);
    }
    let mut out = Vec::new();
    for ((pmos, w_nm), fets) in groups {
        for (nodes, edges) in trails(&fets) {
            let gates = edges.iter().map(|&e| fets[e].g).collect();
            let chain = Chain {
                pmos,
                w_nm,
                nodes,
                gates,
            };
            chain.split(&mut out);
        }
    }
    out
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

#[doc = "Chains assigned to rows; the last row is the PMOS row."]
#[derive(Clone, Debug)]
pub(crate) struct Placement {
    rows: Vec<Vec<Chain>>,
    spacing: i64,
}

impl Placement {
    #[doc = "Every chain with its row and first column."]
    pub(crate) fn chains(&self) -> impl Iterator<Item = (i64, i64, &Chain)> {
        let gap = self.spacing;
        self.rows.iter().enumerate().flat_map(move |(r, row)| {
            row.iter().scan(1, move |x, c| {
                let at = *x;
                *x += c.columns() + gap;
                Some((r as i64, at, c))
            })
        })
    }

    pub(crate) fn width(&self) -> i64 {
        let ends = self.chains().map(|(_, x, c)| x - 1 + c.columns());
        ends.max().unwrap_or(0)
    }

    fn cost(&self, pins: &[(usize, i64, i64)], target: i64) -> i64 {
        let mut boxes: BTreeMap<usize, [i64; 4]> = BTreeMap::new();
        let mut touch = |net: usize, x: i64, y: i64| {
            let b = boxes.entry(net).or_insert([x, x, y, y]);
            *b = [b[0].min(x), b[1].max(x), b[2].min(y), b[3].max(y)];
        };
        for &(n, x, y) in pins {
            touch(n, x, y);
        }
        let mut fill = vec![0i64; self.rows.len()];
        for (r, x, c) in self.chains() {
            for (k, &n) in c.nodes.iter().enumerate() {
                touch(n, x + 2 * k as i64, 4 * r + 3);
            }
            for (k, &n) in c.gates.iter().enumerate() {
                touch(n, x + 2 * k as i64 + 1, 4 * r + 2);
            }
            fill[r as usize] = x - 1 + c.columns();
        }
        let over: i64 = fill.iter().map(|w| (w - target).max(0)).sum();
        let wire: i64 = boxes.values().map(|b| b[1] - b[0] + b[3] - b[2]).sum();
        wire + 40 * over
    }
}

pub(crate) fn place(
    chains: Vec<Chain>,
    rows: usize,
    attempt: u64,
    pins: impl Fn(i64) -> Vec<(usize, i64, i64)>,
) -> Placement {
    let mut start = Placement {
        rows: vec![Vec::new(); rows + 1],
        spacing: (attempt / 4) as i64,
    };
    let mut sorted = chains;
    sorted.sort_by_key(|c| (std::cmp::Reverse(c.columns()), c.nodes.clone()));
    let mut fill = vec![0i64; rows];
    for c in sorted {
        if c.pmos {
            start.rows[rows].push(c);
        } else {
            let k = (0..rows).min_by_key(|&k| fill[k]).unwrap_or(0);
            fill[k] += c.columns();
            start.rows[k].push(c);
        }
    }
    let target = start.width();
    let pins = pins(target);
    let mut rng = Rng(0x2545_f491_4f6c_dd1d ^ (attempt << 32));
    let mut cur = start;
    let mut cost = cur.cost(&pins, target);
    let (mut best, mut best_cost) = (cur.clone(), cost);
    for step in 0..ANNEAL_STEPS {
        let heat = 24.0 * (1.0 - f64::from(step) / f64::from(ANNEAL_STEPS)) + 0.05;
        let mut next = cur.clone();
        let from = rng.below(rows + 1);
        if next.rows[from].is_empty() {
            continue;
        }
        let k = rng.below(next.rows[from].len());
        if rng.below(3) == 0 {
            next.rows[from][k].flip();
        } else {
            let c = next.rows[from].remove(k);
            let to = if from == rows { rows } else { rng.below(rows) };
            let at = rng.below(next.rows[to].len() + 1);
            next.rows[to].insert(at, c);
        }
        let new = next.cost(&pins, target);
        let chance = (rng.below(1 << 20) as f64) / f64::from(1 << 20);
        if new <= cost || chance < (((cost - new) as f64) / heat).exp() {
            (cur, cost) = (next, new);
            if cost < best_cost {
                (best, best_cost) = (cur.clone(), cost);
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::r4lal::spice_in::SpiceLib;
    use recant_netlist::r4lal::R4lalCellKind;
    use recant_netlist::r4lal_spice::emit_r4lal_subckt_library;

    #[test]
    fn chains_use_each_transistor_once_with_matching_terminals() {
        let lib = SpiceLib::parse(&emit_r4lal_subckt_library()).unwrap();
        for kind in R4lalCellKind::ALL {
            let net = lib.flatten(kind.cell_name()).unwrap();
            let mut want: Vec<_> = net
                .fets
                .iter()
                .map(|f| (f.pmos, f.w_nm, f.g, f.d.min(f.s), f.d.max(f.s)))
                .collect();
            let mut got = Vec::new();
            for c in build_chains(&net) {
                assert_eq!(c.nodes.len(), c.gates.len() + 1);
                for (k, &g) in c.gates.iter().enumerate() {
                    let (a, b) = (c.nodes[k], c.nodes[k + 1]);
                    got.push((c.pmos, c.w_nm, g, a.min(b), a.max(b)));
                }
            }
            want.sort_unstable();
            got.sort_unstable();
            assert_eq!(got, want, "{}", kind.cell_name());
            assert_eq!(want.len() as u64, kind.transistor_count());
        }
    }
}
