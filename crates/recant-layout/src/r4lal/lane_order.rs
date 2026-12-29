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

fn total_cost(order: &[usize], adj: &Adj) -> f64 {
    let m = order.len();
    let span = (m as f64).max(1.0);
    let mut pos = vec![usize::MAX; adj.len()];
    for (p, &u) in order.iter().enumerate() {
        pos[u] = p;
    }
    let mut cost = 0.0;
    for &u in order {
        let pu = pos[u];
        for &(v, w) in &adj[u] {
            if u < v && pos[v] != usize::MAX {
                cost += w * edge_cost(pu.abs_diff(pos[v]) as f64, span);
            }
        }
    }
    cost
}

fn polish(order: &mut Vec<usize>, adj: &Adj) {
    let m = order.len();
    if m <= 1 {
        return;
    }
    let span = (m as f64).max(1.0);
    let mut pos = vec![0usize; adj.len()];
    for (p, &u) in order.iter().enumerate() {
        pos[u] = p;
    }
    let mut best_cost = total_cost(order, adj);
    let mut best_order = order.clone();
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
            let mut best_local = eval(cur_pos);
            for slot in 0..m {
                let c = eval(slot);
                if c + 1e-9 < best_local {
                    best_local = c;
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
        let pass_cost = total_cost(order, adj);
        if pass_cost < best_cost {
            best_cost = pass_cost;
            best_order.clone_from(order);
        }
        if !moved {
            break;
        }
    }
    if total_cost(order, adj) > best_cost {
        *order = best_order;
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

    #[test]
    fn polish_restores_best_order_on_four_node_drift_graph() {
        let mut adj: Adj = vec![Vec::new(); 4];
        for (a, b, w) in [(0, 2, 2.0), (1, 2, 1.0), (1, 3, 3.0), (2, 3, 3.0)] {
            adj[a].push((b, w));
            adj[b].push((a, w));
        }
        let mut ord = vec![0, 1, 2, 3];
        let before = total_cost(&ord, &adj);
        assert!((before - 20.0).abs() < 1e-12, "start cost was {before}");
        polish(&mut ord, &adj);
        let after = total_cost(&ord, &adj);
        assert!(
            (after - 13.0).abs() < 1e-12,
            "expected monotonic best-order cost 13.0, got {after} for {ord:?}"
        );
        let mut sorted = ord.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, vec![0, 1, 2, 3]);
    }

    #[test]
    fn polish_is_monotonically_non_worsening_on_random_and_degenerate_graphs() {
        // Degenerate cases: empty, singleton, edgeless, disconnected subsets.
        for n in [0usize, 1, 2, 6] {
            let adj: Adj = vec![Vec::new(); n];
            let mut ord: Vec<usize> = (0..n).collect();
            let before = total_cost(&ord, &adj);
            polish(&mut ord, &adj);
            let after = total_cost(&ord, &adj);
            assert!(
                after <= before + 1e-12,
                "edgeless n={n}: {after} > {before}"
            );
            let mut sorted = ord.clone();
            sorted.sort_unstable();
            assert_eq!(sorted, (0..n).collect::<Vec<_>>());
        }

        // Disconnected 2-component graph polished as a whole.
        {
            let mut adj: Adj = vec![Vec::new(); 8];
            for (a, b, w) in [(0, 2, 3.0), (2, 4, 1.5), (1, 5, 2.0), (5, 7, 4.0)] {
                adj[a].push((b, w));
                adj[b].push((a, w));
            }
            let mut ord = vec![0, 1, 2, 3, 4, 5, 6, 7];
            let before = total_cost(&ord, &adj);
            polish(&mut ord, &adj);
            let after = total_cost(&ord, &adj);
            assert!(
                after <= before + 1e-12,
                "disconnected graph worsened: {after} > {before}"
            );
        }

        // 32 deterministic seeded sparse and dense weighted graphs.
        let mut state: u64 = 0x517c_c1b7_2722_0a95;
        let mut next_u64 = || -> u64 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };

        for case in 0..32usize {
            let n = 6 + (case % 15);
            let dense = case % 2 == 1;
            let threshold = if dense { 65 } else { 28 };
            let mut adj: Adj = vec![Vec::new(); n];
            for u in 0..n {
                for v in (u + 1)..n {
                    if (next_u64() % 100) < threshold {
                        let w = 0.25 + ((next_u64() % 40) as f64) * 0.25;
                        adj[u].push((v, w));
                        adj[v].push((u, w));
                    }
                }
            }
            let mut ord: Vec<usize> = (0..n).collect();
            for i in (1..n).rev() {
                let j = (next_u64() as usize) % (i + 1);
                ord.swap(i, j);
            }
            let before = total_cost(&ord, &adj);
            polish(&mut ord, &adj);
            let after = total_cost(&ord, &adj);
            assert!(
                after <= before + 1e-12,
                "case {case} (n={n}, dense={dense}) worsened: {after} > {before}"
            );
            let mut sorted = ord.clone();
            sorted.sort_unstable();
            assert_eq!(sorted, (0..n).collect::<Vec<_>>());
        }
    }
}
