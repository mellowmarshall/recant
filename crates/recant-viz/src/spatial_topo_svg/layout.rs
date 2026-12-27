use std::collections::BTreeMap;

use super::{CanonicalTopology, SpatialChannelEdge};
use crate::markup::Px;
use crate::panel::WIDTH;

pub(super) const CARD_W: f64 = 152.0;
pub(super) const CARD_H: f64 = 104.0;
const COL_GAP: f64 = 224.0;
const ROW_GAP: f64 = 62.0;
const GRAPH_TOP: f64 = 136.0;
const TRACK_H: f64 = 96.0;
const GUTTER: f64 = 28.0;

pub(super) struct EdgeGeom {
    pub(super) x1: f64,
    pub(super) y1: f64,
    pub(super) x2: f64,
    pub(super) y2: f64,
    pub(super) mx: f64,
    pub(super) my: f64,
    pub(super) bottom: bool,
    pub(super) path_d: String,
}

pub(super) struct TopoLayout<'a> {
    pub(super) width: f64,
    pub(super) height: f64,
    pub(super) table_top: f64,
    pub(super) pos: BTreeMap<&'a str, (f64, f64)>,
    pub(super) edges: Vec<EdgeGeom>,
}

fn adjacent_edge((x1, y1): (f64, f64), (x2, y2): (f64, f64), track: f64) -> EdgeGeom {
    let left = x1 + GUTTER;
    let right = x2 - GUTTER;
    let path_d = format!(
        "M {},{} C {},{} {},{} {},{} H {} C {},{} {},{} {},{}",
        Px(x1),
        Px(y1),
        Px(left),
        Px(y1),
        Px(x1),
        Px(track),
        Px(left),
        Px(track),
        Px(right),
        Px(x2),
        Px(track),
        Px(right),
        Px(y2),
        Px(x2),
        Px(y2)
    );
    EdgeGeom {
        x1,
        y1,
        x2,
        y2,
        mx: (x1 + x2) / 2.0,
        my: track - 10.0,
        bottom: false,
        path_d,
    }
}

fn bottom_edge((sx, sy): (f64, f64), (dx, dy): (f64, f64), track: f64, offset: f64) -> EdgeGeom {
    let sign = if dx >= sx { 1.0 } else { -1.0 };
    let (x1, y1) = (sx + CARD_W / 2.0 + sign * (36.0 + offset), sy + CARD_H);
    let (x2, y2) = (dx + CARD_W / 2.0 - sign * (36.0 + offset), dy + CARD_H);
    let reach = (CARD_W / 2.0 + GUTTER + offset * 0.25) * sign;
    let a = sx + CARD_W / 2.0 + reach;
    let b = dx + CARD_W / 2.0 - reach;
    let arc_y = track - 9.0;
    let depth = track + 3.0;
    let path_d = format!(
        "M {},{} C {},{} {},{} {},{} V {} C {},{} {},{} {},{} V {} C {},{} {},{} {},{}",
        Px(x1),
        Px(y1),
        Px(x1),
        Px(y1 + 24.0),
        Px(a),
        Px(y1 + 4.0),
        Px(a),
        Px(y1 + 28.0),
        Px(arc_y),
        Px(a),
        Px(depth),
        Px(b),
        Px(depth),
        Px(b),
        Px(arc_y),
        Px(y2 + 28.0),
        Px(b),
        Px(y2 + 4.0),
        Px(x2),
        Px(y2 + 24.0),
        Px(x2),
        Px(y2)
    );
    EdgeGeom {
        x1,
        y1,
        x2,
        y2,
        mx: (a + b) / 2.0,
        my: 0.25 * arc_y + 0.75 * depth - 10.0,
        bottom: true,
        path_d,
    }
}

#[derive(Default, Clone, Copy)]
struct Slots {
    count: usize,
    next: usize,
}

impl Slots {
    fn offset(&mut self, pitch: f64) -> f64 {
        let offset = (self.next as f64 - (self.count - 1) as f64 / 2.0) * pitch;
        self.next += 1;
        offset
    }

    fn port(&mut self, span: f64, max_pitch: f64) -> f64 {
        let pitch = span / self.count.saturating_sub(1).max(1) as f64;
        self.offset(pitch.min(max_pitch))
    }
}

pub(super) fn compute(topo: &CanonicalTopology) -> TopoLayout<'_> {
    let mut by_layer: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (idx, r) in topo.regions.iter().enumerate() {
        by_layer.entry(topo.layers[&r.id]).or_default().push(idx);
    }
    let num_layers = by_layer.keys().next_back().copied().unwrap_or(0) + 1;
    let max_rows = by_layer.values().map(Vec::len).max().unwrap_or(1);
    let content_w = num_layers as f64 * CARD_W + (num_layers - 1) as f64 * COL_GAP;
    let width = (2.0 * (GUTTER + 20.0) + content_w).max(WIDTH);
    let start_x = (width - content_w) / 2.0;
    let mut tracks = vec![Slots::default(); num_layers];
    let mut out_ports = BTreeMap::<&str, Slots>::new();
    let mut in_ports = BTreeMap::<&str, Slots>::new();
    let mut bottom_ports = BTreeMap::<(&str, &str), Slots>::new();
    let adjacent = |c: &SpatialChannelEdge| topo.layers[&c.dst] == topo.layers[&c.src] + 1;
    for c in &topo.channels {
        if adjacent(c) {
            tracks[topo.layers[&c.src]].count += 1;
            out_ports.entry(&c.src).or_default().count += 1;
            in_ports.entry(&c.dst).or_default().count += 1;
        } else {
            bottom_ports.entry((&c.src, &c.dst)).or_default().count += 1;
        }
    }
    let card_height = |rows: usize| rows as f64 * CARD_H + (rows - 1) as f64 * ROW_GAP;
    let track_height = tracks.iter().map(|t| t.count).max().unwrap_or(0) as f64 * TRACK_H;
    let dag_h = card_height(max_rows).max(track_height);
    let mid = GRAPH_TOP + dag_h / 2.0;
    let mut pos = BTreeMap::new();
    for (&layer, idxs) in &by_layer {
        let top_y = mid - card_height(idxs.len()) / 2.0;
        let x = start_x + layer as f64 * (CARD_W + COL_GAP);
        for (row, &r_idx) in idxs.iter().enumerate() {
            pos.insert(
                topo.regions[r_idx].id.as_str(),
                (x, top_y + row as f64 * (CARD_H + ROW_GAP)),
            );
        }
    }

    let mut bottom = GRAPH_TOP + dag_h;
    let mut edges = Vec::with_capacity(topo.channels.len());
    for c in &topo.channels {
        let src = pos[c.src.as_str()];
        let dst = pos[c.dst.as_str()];
        edges.push(if adjacent(c) {
            let y1 = src.1
                + CARD_H / 2.0
                + out_ports
                    .get_mut(c.src.as_str())
                    .unwrap()
                    .port(CARD_H - 16.0, TRACK_H);
            let y2 = dst.1
                + CARD_H / 2.0
                + in_ports
                    .get_mut(c.dst.as_str())
                    .unwrap()
                    .port(CARD_H - 16.0, TRACK_H);
            let track = mid + tracks[topo.layers[&c.src]].offset(TRACK_H);
            adjacent_edge((src.0 + CARD_W, y1), (dst.0, y2), track)
        } else {
            let track = bottom + 64.0;
            bottom += TRACK_H;
            let ports = bottom_ports
                .get_mut(&(c.src.as_str(), c.dst.as_str()))
                .unwrap();
            bottom_edge(src, dst, track, -ports.port(56.0, 24.0))
        });
    }
    let table_top = bottom + 52.0;
    let height = table_top + 40.0 + 28.0 * topo.channels.len().max(1) as f64;
    TopoLayout {
        width,
        height,
        table_top,
        pos,
        edges,
    }
}
