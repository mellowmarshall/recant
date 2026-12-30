#![doc = "Transistor-level GF180MCU layout generator for R4LAL-2W stage cells."]

use std::collections::BTreeMap;

use crate::gds::GdsCell;
use crate::r4lal::chains::{Chain, Placement, build_chains, place};
use crate::r4lal::maze::{Maze, NetReq, Node};
use crate::r4lal::maze_draw::draw;
use crate::r4lal::spice_in::FetNet;
use crate::r4lal::tech::Tech;
use crate::rules::Layer;
use crate::shapes::{Label, Layout, Rect};

const NMOS_ROWS: i64 = 3;
pub(crate) const RAIL_VSS: i64 = 1;
const RAIL_VDD: i64 = 6 + 4 * NMOS_ROWS;
pub(crate) const CELL_ROWS: i64 = RAIL_VDD + 2;
const TRUNK_PREV: i64 = 6;
const TRUNK_CUR: i64 = 13;
const MAX_ATTEMPTS: u64 = 16;
const STUB_ROWS: i64 = 6;
const STUB_COLS: i64 = 6;
const STUB_LANDING: i64 = 3;
pub(crate) const STUB_NAME: &str = "r4lal2w_gals_stub";
pub(crate) const CORE_NAME: &str = "r4lal2w_core";

#[doc = "Signal ports on the bottom and top cell edges, left to right."]
#[derive(Clone, Debug)]
pub(crate) struct PinPlan {
    pub(crate) bottom: Vec<String>,
    pub(crate) top: Vec<String>,
}

fn pin_column(k: usize, n: usize, cols: i64) -> i64 {
    (2 * k as i64 + 1) * cols / (2 * n as i64)
}

struct Drawing<'a> {
    t: &'a Tech,
    cols: i64,
    rects: Vec<(Layer, Rect)>,
    labels: Vec<Label>,
}

impl Drawing<'_> {
    fn full_row(&mut self, layer: Layer, y0: i64, y1: i64) {
        let w = self.cols * self.t.pitch;
        self.rects.push((layer, Rect::new(0, y0, w, y1)));
    }

    fn label(&mut self, l: usize, col: i64, row: i64, text: &str) {
        self.labels.push(Label {
            layer: self.t.pin_layer(l),
            x: self.t.at(col),
            y: self.t.at(row),
            text: text.to_string(),
        });
    }

    fn rail(&mut self, row: i64, net: &str) {
        let (t, y) = (self.t, self.t.at(row));
        let l = &t.rules.layers;
        let inset = t.rules.implant_enc;
        let w = self.cols * t.pitch;
        self.full_row(l.m1, y - t.wire_half, y + t.wire_half);
        let tap = Rect::new(inset, y - t.land_half, w - inset, y + t.land_half);
        self.rects.push((l.comp, tap));
        for c in (1..self.cols - 1).step_by(2) {
            let cut = Rect::square(t.at(c), y, 2 * t.contact_half);
            self.rects.push((l.contact, cut));
        }
        self.label(0, 0, row, net);
    }

    fn chain(&mut self, c: &Chain, x: i64, gate_row: i64, contacted: impl Fn(usize) -> bool) {
        let t = self.t;
        let r = &t.rules;
        let l = &r.layers;
        let w = t.nm(c.w_nm as f64);
        let (yg, ys) = (t.at(gate_row), t.at(gate_row + 1));
        let land = t.land_half;
        let y0 = if w < 2 * land { ys - w / 2 } else { ys - land };
        let ends = (t.at(x) - land, t.at(x + c.columns() - 1) + land);
        self.rects
            .push((l.comp, Rect::new(ends.0, y0, ends.1, y0 + w)));
        for (k, &n) in c.nodes.iter().enumerate() {
            let cx = t.at(x + 2 * k as i64);
            if w < 2 * land {
                self.rects.push((l.comp, Rect::square(cx, ys, 2 * land)));
            }
            if contacted(n) {
                let cut = Rect::square(cx, ys, 2 * t.contact_half);
                self.rects.push((l.contact, cut));
            }
        }
        for k in 0..c.gates.len() {
            let cx = t.at(x + 2 * k as i64 + 1);
            let half = r.poly_w / 2;
            let bar = Rect::new(cx - half, yg, cx + half, y0 + w + r.poly_ext);
            self.rects.push((l.poly2, bar));
            self.rects.push((l.poly2, Rect::square(cx, yg, 2 * land)));
            let cut = Rect::square(cx, yg, 2 * t.contact_half);
            self.rects.push((l.contact, cut));
        }
    }

    fn wells(&mut self) {
        let t = self.t;
        let r = &t.rules;
        let l = &r.layers;
        let band = t.land_half + r.implant_enc;
        let (vss, vdd) = (t.at(RAIL_VSS), t.at(RAIL_VDD));
        let pmos = t.at(3 + 4 * NMOS_ROWS);
        let split = pmos - t.pitch - t.contact_half - r.contact_poly_enc - 12;
        self.full_row(l.pplus, vss - band, vss + band);
        self.full_row(l.nplus, vss + band, split);
        self.full_row(l.pplus, split, vdd - band);
        self.full_row(l.nplus, vdd - band, vdd + band);
        let reach = t.land_half + r.nwell_enc;
        self.full_row(l.nwell, pmos - reach, vdd + reach);
    }

    fn finish(mut self, name: &str, rows: i64) -> GdsCell {
        let (w, h) = (self.cols * self.t.pitch, rows * self.t.pitch);
        let outline = (self.t.rules.layers.boundary, Rect::new(0, 0, w, h));
        self.rects.push(outline);
        GdsCell {
            layout: Layout {
                name: name.to_string(),
                rects: self.rects,
                labels: self.labels,
                width: w,
                height: h,
            },
            refs: Vec::new(),
        }
    }
}

struct Terminals {
    by_net: BTreeMap<usize, Vec<Vec<Node>>>,
    internal: Vec<bool>,
}

fn gather_terminals(net: &FetNet, p: &Placement, cols: i64) -> Terminals {
    let mut uses = vec![0usize; net.nets.len()];
    for (_, _, c) in p.chains() {
        for &n in &c.nodes {
            uses[n] += 1;
        }
        for &n in &c.gates {
            uses[n] += 2;
        }
    }
    for (_, n) in &net.ports {
        uses[*n] += 2;
    }
    let internal: Vec<bool> = uses.iter().map(|&u| u == 1).collect();
    let mut by_net: BTreeMap<usize, Vec<Vec<Node>>> = BTreeMap::new();
    let row_of = |l: usize, y: i64| (0..cols).map(|x| Node::new(l, x, y)).collect::<Vec<_>>();
    for (name, n) in &net.ports {
        let fixed = match name.as_str() {
            "vss" => row_of(0, RAIL_VSS),
            "vdd" => row_of(0, RAIL_VDD),
            "phi_prev" => row_of(2, TRUNK_PREV),
            "phi_cur" | "phi" => row_of(2, TRUNK_CUR),
            _ => continue,
        };
        by_net.entry(*n).or_default().push(fixed);
    }
    for (r, x, c) in p.chains() {
        let gate_row = 2 + 4 * r;
        for (k, &n) in c.nodes.iter().enumerate().filter(|(_, n)| !internal[**n]) {
            let at = Node::new(0, x + 2 * k as i64, gate_row + 1);
            by_net.entry(n).or_default().push(vec![at]);
        }
        for (k, &n) in c.gates.iter().enumerate() {
            let at = Node::new(0, x + 2 * k as i64 + 1, gate_row);
            by_net.entry(n).or_default().push(vec![at]);
        }
    }
    Terminals { by_net, internal }
}

fn port_net(net: &FetNet, name: &str) -> Result<usize, String> {
    net.ports
        .iter()
        .find(|(p, _)| p == name)
        .map(|(_, n)| *n)
        .ok_or_else(|| format!("subcircuit has no port {name:?}"))
}

#[doc = "Generate the drawn cell for a flattened transistor netlist, widening it until it routes."]
pub(crate) fn generate(
    t: &Tech,
    name: &str,
    net: &FetNet,
    plan: &PinPlan,
) -> Result<GdsCell, String> {
    let mut last = String::new();
    for attempt in 0..MAX_ATTEMPTS {
        match try_generate(t, name, net, plan, attempt) {
            Ok(cell) => return Ok(cell),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn try_generate(
    t: &Tech,
    name: &str,
    net: &FetNet,
    plan: &PinPlan,
    attempt: u64,
) -> Result<GdsCell, String> {
    let sides = [(&plan.bottom, 0), (&plan.top, CELL_ROWS - 1)];
    let mut pins = Vec::new();
    for (names, row) in sides {
        for (k, p) in names.iter().enumerate() {
            pins.push((p.clone(), port_net(net, p)?, k, names.len(), row));
        }
    }
    let widest = plan.bottom.len().max(plan.top.len()) as i64;
    let placed = place(build_chains(net), NMOS_ROWS as usize, attempt, |w| {
        let cols = (w + 2).max(2 * widest);
        let at = |p: &(String, usize, usize, usize, i64)| (p.1, pin_column(p.2, p.3, cols), p.4);
        pins.iter().map(at).collect()
    });
    let cols = (placed.width() + 2).max(2 * widest);
    let mut terms = gather_terminals(net, &placed, cols);
    let mut maze = Maze::new(cols, CELL_ROWS, 3);
    for (_, n, k, count, row) in &pins {
        let at = Node::new(1, pin_column(*k, *count, cols), *row);
        maze.claim(at, *n as u32 + 1)?;
        terms.by_net.entry(*n).or_default().push(vec![at]);
    }
    let has_prev = net.ports.iter().any(|(p, _)| p == "phi_prev");
    for x in 0..cols {
        for l in 0..3 {
            maze.block(Node::new(l, x, 0));
            maze.block(Node::new(l, x, CELL_ROWS - 1));
        }
        if !has_prev {
            maze.block(Node::new(2, x, TRUNK_PREV));
        }
    }
    let reqs: Vec<NetReq> = terms
        .by_net
        .iter()
        .map(|(&n, terms)| NetReq {
            name: format!("{name}/{}", net.nets[n]),
            id: n as u32 + 1,
            terms: terms.clone(),
            margin: 6,
        })
        .collect();
    let routed = maze.route_all(&reqs)?;

    let mut d = Drawing {
        t,
        cols,
        rects: Vec::new(),
        labels: Vec::new(),
    };
    d.wells();
    d.rail(RAIL_VSS, "vss");
    d.rail(RAIL_VDD, "vdd");
    let half = t.wire_half;
    for (port, row) in [
        ("phi_prev", TRUNK_PREV),
        ("phi_cur", TRUNK_CUR),
        ("phi", TRUNK_CUR),
    ] {
        if net.ports.iter().any(|(p, _)| p == port) {
            d.full_row(t.metal(2), t.at(row) - half, t.at(row) + half);
            d.label(2, 0, row, port);
        }
    }
    for (r, x, c) in placed.chains() {
        d.chain(c, x, 2 + 4 * r, |n| !terms.internal[n]);
    }
    for (req, w) in reqs.iter().zip(&routed) {
        let pads: Vec<Node> = req
            .terms
            .iter()
            .filter(|v| v.len() == 1)
            .map(|v| v[0])
            .collect();
        draw(t, w, &pads, 0, 0, &mut d.rects);
    }
    for (port, _, k, count, row) in &pins {
        d.label(1, pin_column(*k, *count, cols), *row, port);
    }
    Ok(d.finish(name, CELL_ROWS))
}

#[doc = "Island boundary stub: one dual-rail pair brought to M4 landing pads over a substrate-tap guard."]
pub(crate) fn generate_stub(t: &Tech) -> GdsCell {
    let mut d = Drawing {
        t,
        cols: STUB_COLS,
        rects: Vec::new(),
        labels: Vec::new(),
    };
    let band = t.land_half + t.rules.implant_enc;
    let y = t.at(RAIL_VSS);
    d.full_row(t.rules.layers.pplus, y - band, y + band);
    d.rail(RAIL_VSS, "vss");
    for (port, col) in [("d_l", 1), ("d_h", 4)] {
        let bar = t.wire((col, 0), (col, STUB_ROWS - 1));
        let pad = t.wire((col, STUB_LANDING), (col, STUB_LANDING));
        d.rects.push((t.metal(1), bar));
        for l in [1, 2] {
            d.rects.push((t.via(l), t.via_rect(col, STUB_LANDING)));
            d.rects.push((t.metal(l + 1), pad));
        }
        d.label(1, col, 0, port);
        d.label(1, col, STUB_ROWS - 1, port);
        d.label(3, col, STUB_LANDING, port);
    }
    d.finish(STUB_NAME, STUB_ROWS)
}
