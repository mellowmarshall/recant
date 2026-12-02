//! The full cell drawing: the template's fixed layers (fins, gates and
//! cuts, actives, implants, well, rails, boundary) around the routed
//! accesses and tracks, and the pin labels.

use recant_spice::asap7::Flavor;

use crate::place::{Band, Plan, Row};
use crate::route::{self, Routing};
use crate::rules::{Layer, Layers};
use crate::schematic::Schematic;
use crate::shapes::{Label, Layout, Rect};
use crate::template::Template;

/// The VT implant layer of `flavor` (none for RVT).
pub fn vt(l: &Layers, flavor: Flavor) -> Option<Layer> {
    match flavor {
        Flavor::Rvt => None,
        Flavor::Lvt => Some(l.lvt),
        Flavor::Slvt => Some(l.slvt),
        Flavor::Sram => Some(l.sram),
    }
}

/// The cell width of a plan.
pub fn width(t: &Template, plan: &Plan) -> i64 {
    plan.cols() as i64 * t.r.cpp
}

/// Draw `s`, placed as `plan` and routed as `routing`.
pub fn draw(t: &Template, s: &Schematic, plan: &Plan, routing: &Routing) -> Layout {
    let r = &t.r;
    let l = &r.layers;
    let (w, h) = (width(t, plan), t.height());
    let mut out = Layout {
        name: s.name.clone(),
        width: w,
        height: h,
        ..Layout::default()
    };
    let mut put = |layer: Layer, rect: Rect| out.rects.push((layer, rect));
    put(l.boundary, Rect::new(0, 0, w, h));
    let mut n0 = 0;
    for (p0, p1) in t.p_spans() {
        put(l.nselect, Rect::new(0, n0, w, p0));
        put(l.pselect, Rect::new(0, p0, w, p1));
        put(l.nwell, Rect::new(0, p0, w, p1));
        n0 = p1;
    }
    if n0 < h {
        put(l.nselect, Rect::new(0, n0, w, h));
    }
    if let Some(v) = vt(l, s.flavor) {
        put(v, Rect::new(0, 0, w, h));
    }
    let mut y = r.fin_y0;
    while y + r.fin_w <= h {
        put(l.fin, Rect::new(0, y, w, y + r.fin_w));
        y += r.fin_pitch;
    }
    // gate stripes over the cell, cut at its edges (INVx1) and at a
    // placed cell's rails past the device rows
    for c in 0..plan.cols() {
        let x = t.x_gate(c);
        put(l.gate, Rect::new(x - r.gate_w / 2, 0, x + r.gate_w / 2, h));
    }
    for y in t.gate_cuts() {
        put(l.gcut, Rect::new(0, y - r.gcut_rail, w, y + r.gcut_rail));
    }
    // middle cuts over runs of cut stripes, in each band
    for band in plan.bands() {
        let up = t.lift(band);
        let (c0, c1) = t.mid_cut();
        let reach = r.gate_w / 2 + r.gcut_gate_ext;
        let mut c = 0;
        while c < plan.cols() {
            if !route::cut(plan, band, c) {
                c += 1;
                continue;
            }
            let first = c;
            while c < plan.cols() && route::cut(plan, band, c) {
                c += 1;
            }
            let (x0, x1) = (t.x_gate(first) - reach, t.x_gate(c - 1) + reach);
            put(l.gcut, Rect::new(x0, c0 + up, x1, c1 + up));
        }
    }
    let rows: Vec<(Band, Row)> = (plan.bands().into_iter())
        .flat_map(|b| [(b, Row::N), (b, Row::P)])
        .collect();
    // actives: one per run of each row
    for &(band, row) in &rows {
        let (y0, y1) = t.band(row);
        let (y0, y1) = (y0 + t.lift(band), y1 + t.lift(band));
        let devs = plan.row(band, row);
        let mut c = 0;
        while c < devs.len() {
            if devs[c].is_none() {
                c += 1;
                continue;
            }
            let first = c;
            while c < devs.len() && devs[c].is_some() {
                c += 1;
            }
            let ext = r.gate_w / 2 + r.active_gate_ext;
            put(
                l.active,
                Rect::new(t.x_gate(first) - ext, y0, t.x_gate(c - 1) + ext, y1),
            );
        }
    }
    // LISD (and SDT under it) on every contacted source/drain region and
    // on both ends of every run (ACTIVE.S.2A: the actives facing across a
    // diffusion break carry LISD, as INVx1 draws them)
    let mut contacted: Vec<route::Tie> = routing.rail_ties.clone();
    for a in &routing.accesses {
        if let crate::template::Site::Sd(band, row, k) = a.site {
            contacted.push((band, row, k));
        }
    }
    for &(band, row) in &rows {
        let devs = plan.row(band, row);
        for k in 0..=devs.len() {
            let left = k.checked_sub(1).is_some_and(|i| devs[i].is_some());
            let right = devs.get(k).is_some_and(Option::is_some);
            if left != right {
                contacted.push((band, row, k));
            }
        }
    }
    contacted.sort();
    contacted.dedup();
    for (band, row, k) in contacted {
        let (x, up) = (t.x_sd(k), t.lift(band));
        let (y0, y1) = t.band(row);
        let (y0, y1) = (y0 + up, y1 + up);
        let tie = routing.rail_ties.contains(&(band, row, k));
        // a rail tie's LISD reaches past the rail's V0 (V0.LISD.EN.2)
        let (ty, past) = (t.tie_y(row) + up, t.tie_reach());
        let (ly0, ly1) = if tie {
            (y0.min(ty - past), y1.max(ty + past))
        } else {
            (y0, y1)
        };
        put(
            l.lisd,
            Rect::new(x - r.lisd_w / 2, ly0, x + r.lisd_w / 2, ly1),
        );
        put(l.sdt, Rect::new(x - r.lisd_w / 2, y0, x + r.lisd_w / 2, y1));
        if tie {
            put(l.v0, Rect::square(x, ty, r.v0_w));
        }
    }
    for a in &routing.accesses {
        put(l.m1, a.shapes.m1);
        put(l.v0, a.shapes.v0);
        put(l.v1, a.shapes.v1);
        if let Some(g) = a.shapes.lig {
            put(l.lig, g);
        }
    }
    for seg in routing.segments.values().flatten() {
        put(l.m2, *seg);
    }
    for b in routing.bridges.values().flatten() {
        put(l.m3, b.m3);
        for v in &b.v2 {
            put(l.v2, *v);
        }
    }
    for (y, _) in t.rails() {
        put(l.m1, t.rail(y, w));
    }
    for (net, segs) in &routing.segments {
        if let (true, Some(seg)) = (s.is_port(net), segs.first()) {
            out.labels.push(Label {
                layer: l.m2_pin,
                x: (seg.x0 + seg.x1) / 2,
                y: (seg.y0 + seg.y1) / 2,
                text: net.clone(),
            });
        }
    }
    for (y, net) in t.rails() {
        out.labels.push(Label {
            layer: l.m1_pin,
            x: w / 2,
            y,
            text: net.to_string(),
        });
    }
    out
}
