//! Deterministic layered DAG layout engine for crate and module graphs.
//!
//! Performs cycle breaking (reversing DFS back-edges and tagging them as
//! feedback edges), longest-path layering, transitive reduction on the
//! forward DAG, 4-sweep barycenter crossing reduction, row wrapping, and
//! cubic Bezier edge routing.

use std::collections::{BTreeMap, BTreeSet};

/// One input node for the layered DAG layout.
#[derive(Clone, Debug)]
pub struct DagNodeInput {
    /// Stable unique identifier (used for deterministic sorting and `data-id`).
    pub id: String,
    /// Primary title displayed inside the node box.
    pub title: String,
    /// Secondary short subtitle (role or file summary).
    pub subtitle: String,
    /// Right-aligned metric label (e.g. `11.5k`).
    pub metric: String,
    /// Palette series slot (`0..=7`).
    pub slot: usize,
    /// Optional architectural band key (`foundation`, `compiler`, etc.).
    pub band: String,
    /// Optional compact chips drawn inside the box (e.g. top module clusters).
    pub chips: Vec<String>,
    /// File count stored on the element for inspection.
    pub files: usize,
    /// LOC count stored on the element for inspection.
    pub loc: usize,
}

/// One directed dependency edge `(from -> to)` where `to` depends on `from`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DagEdgeInput {
    /// Prerequisite node id.
    pub from: String,
    /// Dependent node id.
    pub to: String,
}

/// Positioned node box in the laid-out DAG.
#[derive(Clone, Debug)]
pub struct NodeBox {
    /// Source node metadata.
    pub node: DagNodeInput,
    /// Longest-path level (`0` for roots).
    pub level: usize,
    /// Top-left X coordinate.
    pub x: f64,
    /// Top-left Y coordinate.
    pub y: f64,
    /// Box width.
    pub w: f64,
    /// Box height.
    pub h: f64,
}

/// Routed edge in the laid-out DAG.
#[derive(Clone, Debug)]
pub struct RoutedEdge {
    /// Prerequisite node id.
    pub from: String,
    /// Dependent node id.
    pub to: String,
    /// True when this edge belongs to the forward DAG's transitive reduction.
    pub reduced: bool,
    /// True when this edge was reversed during DFS cycle breaking (feedback edge).
    pub back: bool,
    /// SVG cubic Bezier `d` path string.
    pub path: String,
}

/// Horizontal guide band marking one longest-path level.
#[derive(Clone, Debug)]
pub struct LevelBand {
    /// Level index (`0..`).
    pub level: usize,
    /// Top Y coordinate of the level band.
    pub y: f64,
    /// Height of the level band.
    pub h: f64,
}

/// Complete computed layout for a DAG.
#[derive(Clone, Debug)]
pub struct DagLayout {
    /// Total SVG canvas width.
    pub width: f64,
    /// Total SVG canvas height.
    pub height: f64,
    /// Positioned boxes (in deterministic order).
    pub boxes: Vec<NodeBox>,
    /// All routed edges (forward reduced, forward extra, and feedback back-edges).
    pub edges: Vec<RoutedEdge>,
    /// Level bands for background striping and `L0..Lk` labels.
    pub levels: Vec<LevelBand>,
    /// Number of forward edges in the transitive reduction.
    pub reduced_edges: usize,
    /// Total direct forward edges before transitive reduction.
    pub forward_edges: usize,
    /// Number of feedback (cycle) back-edges detected.
    pub back_edges: usize,
}

const CANVAS_W: f64 = 900.0;
const PAD_LEFT: f64 = 38.0;
const PAD_RIGHT: f64 = 18.0;
const PAD_TOP: f64 = 16.0;
const PAD_BOT: f64 = 18.0;
const GAP_X: f64 = 14.0;
const SUB_ROW_GAP_Y: f64 = 14.0;
const LEVEL_GAP_Y: f64 = 38.0;
const MIN_BOX_W: f64 = 112.0;
const MAX_BOX_W: f64 = 248.0;

/// Compute a deterministic layered layout for `nodes` and `edges`.
pub fn layout(
    mut nodes: Vec<DagNodeInput>,
    raw_edges: &[DagEdgeInput],
) -> Result<DagLayout, String> {
    if nodes.is_empty() {
        return Err("cannot lay out an empty graph".to_string());
    }
    nodes.sort_by(|a, b| a.id.cmp(&b.id));
    let n = nodes.len();
    let idx: BTreeMap<String, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, nd)| (nd.id.clone(), i))
        .collect();

    let mut edge_set: BTreeSet<(usize, usize)> = BTreeSet::new();
    for e in raw_edges {
        if let (Some(&u), Some(&v)) = (idx.get(&e.from), idx.get(&e.to))
            && u != v
        {
            edge_set.insert((u, v));
        }
    }

    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for &(u, v) in &edge_set {
        adj[u].push(v);
    }

    // 1. Deterministic DFS cycle breaking.
    let mut state = vec![0u8; n];
    let mut back_set: BTreeSet<(usize, usize)> = BTreeSet::new();
    for root in 0..n {
        if state[root] != 0 {
            continue;
        }
        let mut stack: Vec<(usize, usize)> = vec![(root, 0)];
        state[root] = 1;
        while let Some((u, pos)) = stack.last_mut() {
            let u = *u;
            if *pos == adj[u].len() {
                state[u] = 2;
                stack.pop();
                continue;
            }
            let v = adj[u][*pos];
            *pos += 1;
            if state[v] == 1 {
                back_set.insert((u, v));
            } else if state[v] == 0 {
                state[v] = 1;
                stack.push((v, 0));
            }
        }
    }

    let mut fwd_out: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut fwd_in: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut forward_edges = Vec::new();
    for &(u, v) in &edge_set {
        if !back_set.contains(&(u, v)) {
            fwd_out[u].push(v);
            fwd_in[v].push(u);
            forward_edges.push((u, v));
        }
    }

    // 2. Longest-path layering via Kahn topological order on forward DAG.
    let mut indeg: Vec<usize> = fwd_in.iter().map(Vec::len).collect();
    let mut ready: BTreeSet<usize> = (0..n).filter(|&i| indeg[i] == 0).collect();
    let mut topo = Vec::with_capacity(n);
    while let Some(u) = ready.pop_first() {
        topo.push(u);
        for &v in &fwd_out[u] {
            indeg[v] -= 1;
            if indeg[v] == 0 {
                ready.insert(v);
            }
        }
    }

    let mut level = vec![0usize; n];
    for &u in &topo {
        for &v in &fwd_out[u] {
            if level[u] + 1 > level[v] {
                level[v] = level[u] + 1;
            }
        }
    }
    let max_level = level.iter().copied().max().unwrap_or(0);

    // 3. Transitive reduction on forward DAG.
    let words = n.div_ceil(64);
    let mut reach = vec![0u64; n * words];
    for &u in topo.iter().rev() {
        let u_base = u * words;
        for &v in &fwd_out[u] {
            reach[u_base + v / 64] |= 1u64 << (v % 64);
            let v_base = v * words;
            if u < v {
                let (left, right) = reach.split_at_mut(v_base);
                let dst = &mut left[u_base..u_base + words];
                for (d, &s) in dst.iter_mut().zip(&right[..words]) {
                    *d |= s;
                }
            } else {
                let (left, right) = reach.split_at_mut(u_base);
                let src = &left[v_base..v_base + words];
                for (d, &s) in right[..words].iter_mut().zip(src) {
                    *d |= s;
                }
            }
        }
    }
    let mut reduced_set: BTreeSet<(usize, usize)> = BTreeSet::new();
    for &(u, v) in &forward_edges {
        let word = v / 64;
        let bit = 1u64 << (v % 64);
        let redundant = fwd_out[u]
            .iter()
            .any(|&w| w != v && (reach[w * words + word] & bit) != 0);
        if !redundant {
            reduced_set.insert((u, v));
        }
    }

    // 4. Barycenter crossing reduction (4 sweeps).
    let mut by_level: Vec<Vec<usize>> = vec![Vec::new(); max_level + 1];
    for (i, &lvl) in level.iter().enumerate() {
        by_level[lvl].push(i);
    }
    for row in &mut by_level {
        row.sort_by(|&a, &b| {
            nodes[a]
                .band
                .cmp(&nodes[b].band)
                .then(nodes[a].id.cmp(&nodes[b].id))
        });
    }
    let mut pos = vec![0usize; n];
    let update_pos = |rows: &[Vec<usize>], pos: &mut [usize]| {
        for row in rows {
            for (k, &u) in row.iter().enumerate() {
                pos[u] = k;
            }
        }
    };
    update_pos(&by_level, &mut pos);

    let mut scores = vec![(false, 0.0); n];
    for _ in 0..4 {
        for lvl in 1..=max_level {
            barycenter_sort(&mut by_level[lvl], &fwd_in, &pos, &nodes, &mut scores);
            update_pos(&by_level[lvl..=lvl], &mut pos);
        }
        for lvl in (0..max_level).rev() {
            barycenter_sort(&mut by_level[lvl], &fwd_out, &pos, &nodes, &mut scores);
            update_pos(&by_level[lvl..=lvl], &mut pos);
        }
    }

    // 5. Box sizing, row wrapping, and coordinate placement.
    let dims: Vec<(f64, f64)> = nodes.iter().map(measure_node).collect();
    let usable_w = CANVAS_W - PAD_LEFT - PAD_RIGHT;
    let mut boxes: Vec<Option<NodeBox>> = vec![None; n];
    let mut level_bands = Vec::with_capacity(max_level + 1);
    let mut y = PAD_TOP;

    for (lvl, row) in by_level.iter().enumerate() {
        if row.is_empty() {
            continue;
        }
        let sub_rows = wrap_row(row, &dims, usable_w);
        let band_top = y - 6.0;
        for srow in &sub_rows {
            let row_w: f64 = srow.iter().map(|&u| dims[u].0).sum::<f64>()
                + GAP_X * (srow.len().saturating_sub(1) as f64);
            let row_h: f64 = srow.iter().map(|&u| dims[u].1).fold(0.0, f64::max);
            let mut x = PAD_LEFT + ((usable_w - row_w) / 2.0).max(0.0);
            for &u in srow {
                let (w, h) = dims[u];
                boxes[u] = Some(NodeBox {
                    node: nodes[u].clone(),
                    level: lvl,
                    x,
                    y,
                    w,
                    h,
                });
                x += w + GAP_X;
            }
            y += row_h + SUB_ROW_GAP_Y;
        }
        let band_h = (y - SUB_ROW_GAP_Y) - band_top + 6.0;
        level_bands.push(LevelBand {
            level: lvl,
            y: band_top,
            h: band_h,
        });
        y += LEVEL_GAP_Y - SUB_ROW_GAP_Y;
    }

    let placed: Vec<NodeBox> = boxes.into_iter().map(Option::unwrap).collect();
    let height = (y - LEVEL_GAP_Y + PAD_BOT).max(120.0);

    // 6. Cubic Bezier edge routing.
    let mut routed = Vec::with_capacity(edge_set.len());
    for &(u, v) in &forward_edges {
        let a = &placed[u];
        let b = &placed[v];
        let reduced = reduced_set.contains(&(u, v));
        routed.push(RoutedEdge {
            from: a.node.id.clone(),
            to: b.node.id.clone(),
            reduced,
            back: false,
            path: forward_bezier(a, b),
        });
    }
    for (k, &(u, v)) in back_set.iter().enumerate() {
        let a = &placed[u];
        let b = &placed[v];
        routed.push(RoutedEdge {
            from: a.node.id.clone(),
            to: b.node.id.clone(),
            reduced: true,
            back: true,
            path: back_bezier(a, b, k),
        });
    }

    Ok(DagLayout {
        width: CANVAS_W,
        height,
        boxes: placed,
        edges: routed,
        levels: level_bands,
        reduced_edges: reduced_set.len(),
        forward_edges: forward_edges.len(),
        back_edges: back_set.len(),
    })
}

fn barycenter_sort(
    row: &mut [usize],
    neighbors: &[Vec<usize>],
    pos: &[usize],
    nodes: &[DagNodeInput],
    scores: &mut [(bool, f64)],
) {
    for &u in row.iter() {
        let nb = &neighbors[u];
        scores[u] = if nb.is_empty() {
            (true, pos[u] as f64)
        } else {
            let sum: usize = nb.iter().map(|&v| pos[v]).sum();
            (false, sum as f64 / nb.len() as f64)
        };
    }
    row.sort_by(|&a, &b| {
        let sa = scores[a];
        let sb = scores[b];
        sa.1.total_cmp(&sb.1)
            .then(sa.0.cmp(&sb.0))
            .then(nodes[a].id.cmp(&nodes[b].id))
    });
}

fn measure_node(node: &DagNodeInput) -> (f64, f64) {
    let header_w = (node.title.len() as f64 * 6.8) + (node.metric.len() as f64 * 6.0) + 28.0;
    let sub_w = (node.subtitle.len() as f64 * 5.6) + 20.0;
    let chips_w = if node.chips.is_empty() {
        0.0
    } else {
        let total: f64 = node
            .chips
            .iter()
            .take(3)
            .map(|c| (c.len() as f64 * 5.2) + 12.0)
            .sum();
        total + 22.0
    };
    let w = header_w.max(sub_w).max(chips_w).clamp(MIN_BOX_W, MAX_BOX_W);
    let h = if node.chips.is_empty() { 46.0 } else { 62.0 };
    (w, h)
}

fn wrap_row(row: &[usize], dims: &[(f64, f64)], max_w: f64) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    let mut cur_w = 0.0;
    for &u in row {
        let w = dims[u].0;
        let next_w = if cur.is_empty() { w } else { cur_w + GAP_X + w };
        if !cur.is_empty() && next_w > max_w {
            out.push(std::mem::take(&mut cur));
            cur_w = w;
            cur.push(u);
        } else {
            cur_w = next_w;
            cur.push(u);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn forward_bezier(a: &NodeBox, b: &NodeBox) -> String {
    let x1 = a.x + a.w / 2.0;
    let y1 = a.y + a.h;
    let x2 = b.x + b.w / 2.0;
    let y2 = b.y;
    let dy = ((y2 - y1).abs() * 0.48).max(20.0);
    format!(
        "M {x1:.2} {y1:.2} C {x1:.2} {:.2}, {x2:.2} {:.2}, {x2:.2} {y2:.2}",
        y1 + dy,
        y2 - dy
    )
}

fn back_bezier(a: &NodeBox, b: &NodeBox, ordinal: usize) -> String {
    let x1 = a.x + a.w - 10.0;
    let y1 = a.y + a.h * 0.5;
    let x2 = b.x + b.w - 10.0;
    let y2 = b.y + b.h * 0.5;
    let bend = 26.0 + ((ordinal % 5) as f64 * 8.0);
    let cx = x1.max(x2) + bend;
    format!("M {x1:.2} {y1:.2} C {cx:.2} {y1:.2}, {cx:.2} {y2:.2}, {x2:.2} {y2:.2}")
}
