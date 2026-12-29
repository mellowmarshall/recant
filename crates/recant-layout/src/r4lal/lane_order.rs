#![doc = "Global 1D lane ordering via spectral Fiedler embedding and linear-arrangement polish."]

use std::collections::BTreeMap;

use recant_netlist::r4lal::R4lalNetlist;

const SPECTRAL_ITERS: usize = 120;
const POLISH_PASSES: usize = 12;

type Adj = Vec<Vec<(usize, f64)>>;

fn interaction_graph(net: &R4lalNetlist) -> Adj {
    let n = net.metrics.lane_count;
    let mut maps: Vec<BTreeMap<usize, f64>> = vec![BTreeMap::new(); n];
    for cell in &net.cells {
        let k = cell.lanes.len();
        if k < 2 {
            continue;
        }
        let w = 1.0 / (k - 1) as f64;
        for (i, &u) in cell.lanes.iter().enumerate() {
            for &v in &cell.lanes[i + 1..] {
                *maps[u].entry(v).or_insert(0.0) += w;
                *maps[v].entry(u).or_insert(0.0) += w;
            }
        }
    }
    maps.into_iter().map(|m| m.into_iter().collect()).collect()
}

fn components(adj: &Adj) -> Vec<Vec<usize>> {
    let mut seen = vec![false; adj.len()];
    let mut out = Vec::new();
    for start in 0..adj.len() {
        if seen[start] {
            continue;
        }
        let mut comp = Vec::new();
        let mut stack = vec![start];
        seen[start] = true;
        while let Some(u) = stack.pop() {
            comp.push(u);
            for &(v, _) in &adj[u] {
                if !seen[v] {
                    seen[v] = true;
                    stack.push(v);
                }
            }
        }
        comp.sort_unstable();
        out.push(comp);
    }
    out
}

fn fiedler_order(comp: &[usize], adj: &Adj) -> Vec<usize> {
    let m = comp.len();
    if m <= 2 {
        return comp.to_vec();
    }
    let mut local = BTreeMap::new();
    for (idx, &lane) in comp.iter().enumerate() {
        local.insert(lane, idx);
    }
    let mut sub: Vec<Vec<(usize, f64)>> = vec![Vec::new(); m];
    let mut deg = vec![0.0; m];
    for (i, &u) in comp.iter().enumerate() {
        for &(v, w) in &adj[u] {
            let j = local[&v];
            sub[i].push((j, w));
            deg[i] += w;
        }
    }
    let sqrt_d: Vec<f64> = deg.iter().map(|&d| d.max(1e-12).sqrt()).collect();
    let v1_norm2: f64 = deg.iter().map(|&d| d.max(1e-12)).sum();
    let mut x: Vec<f64> = (0..m).map(|i| i as f64 - 0.5 * (m - 1) as f64).collect();
    let project = |v: &mut [f64]| {
        let dot: f64 = v.iter().zip(&sqrt_d).map(|(a, b)| a * b).sum();
        let scale = dot / v1_norm2;
        for (a, b) in v.iter_mut().zip(&sqrt_d) {
            *a -= scale * b;
        }
        let norm = v.iter().map(|a| a * a).sum::<f64>().sqrt();
        if norm > 1e-12 {
            for a in v.iter_mut() {
                *a /= norm;
            }
            true
        } else {
            false
        }
    };
    if project(&mut x) {
        let mut next = vec![0.0; m];
        for _ in 0..SPECTRAL_ITERS {
            for i in 0..m {
                let mut sum = 0.0;
                for &(j, w) in &sub[i] {
                    sum += w * x[j] / (sqrt_d[i] * sqrt_d[j]);
                }
                next[i] = 0.5 * (x[i] + sum);
            }
            if !project(&mut next) {
                break;
            }
            std::mem::swap(&mut x, &mut next);
        }
    }
    let mut idx: Vec<usize> = (0..m).collect();
    idx.sort_by(|&a, &b| {
        (x[a] / sqrt_d[a])
            .total_cmp(&(x[b] / sqrt_d[b]))
            .then_with(|| comp[a].cmp(&comp[b]))
    });
    if idx.iter().position(|&i| i == 0).unwrap_or(0) * 2 >= m {
        idx.reverse();
    }
    let mut order: Vec<usize> = idx.into_iter().map(|i| comp[i]).collect();
    polish(&mut order, adj);
    order
}

fn edge_cost(dx: f64, span: f64) -> f64 {
    dx * (1.0 + dx / span)
}

fn polish(order: &mut Vec<usize>, adj: &Adj) {
    let m = order.len();
    let span = (m as f64).max(1.0);
    let mut pos = vec![0usize; adj.len()];
    for (p, &u) in order.iter().enumerate() {
        pos[u] = p;
    }
    for _ in 0..POLISH_PASSES {
        let mut moved = false;
        for idx in 0..m {
            let u = order[idx];
            if adj[u].is_empty() {
                continue;
            }
            let cur_pos = pos[u];
            let eval = |slot: usize| -> f64 {
                adj[u]
                    .iter()
                    .map(|&(v, w)| {
                        let pv = pos[v];
                        let eff = if pv > cur_pos && pv <= slot {
                            pv - 1
                        } else if pv >= slot && pv < cur_pos {
                            pv + 1
                        } else {
                            pv
                        };
                        w * edge_cost(slot.abs_diff(eff) as f64, span)
                    })
                    .sum()
            };
            let mut best_slot = cur_pos;
            let mut best_cost = eval(cur_pos);
            for slot in 0..m {
                let c = eval(slot);
                if c + 1e-9 < best_cost {
                    best_cost = c;
                    best_slot = slot;
                }
            }
            if best_slot != cur_pos {
                order.remove(cur_pos);
                order.insert(best_slot, u);
                let lo = cur_pos.min(best_slot);
                let hi = cur_pos.max(best_slot);
                for (p, &lane) in order[lo..=hi].iter().enumerate() {
                    pos[lane] = lo + p;
                }
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
}

#[doc = "Global 1D column rank `0..lane_count` per bit lane minimizing cross-lane wire spans."]
pub(crate) fn lane_ranks(net: &R4lalNetlist) -> Vec<usize> {
    let adj = interaction_graph(net);
    let mut order = Vec::with_capacity(adj.len());
    for comp in components(&adj) {
        order.extend(fiedler_order(&comp, &adj));
    }
    let mut rank = vec![0; adj.len()];
    for (r, lane) in order.into_iter().enumerate() {
        rank[lane] = r;
    }
    rank
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spectral_order_clusters_interleaved_pairs() {
        let mut adj = vec![Vec::new(); 8];
        for (a, b) in [(0, 4), (4, 1), (1, 5), (5, 2), (2, 6), (6, 3), (3, 7)] {
            adj[a].push((b, 1.0));
            adj[b].push((a, 1.0));
        }
        let comp: Vec<usize> = (0..8).collect();
        let ord = fiedler_order(&comp, &adj);
        let mut pos = [0usize; 8];
        for (p, &u) in ord.iter().enumerate() {
            pos[u] = p;
        }
        let max_span = [(0, 4), (4, 1), (1, 5), (5, 2), (2, 6), (6, 3), (3, 7)]
            .into_iter()
            .map(|(a, b)| pos[a].abs_diff(pos[b]))
            .max()
            .unwrap();
        assert_eq!(max_span, 1, "order {ord:?} did not linearize path");
    }
}
