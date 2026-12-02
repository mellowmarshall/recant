//! The grid's pin-drop router (issues #1003, #1009; [`crate::grid`]):
//! each cell's ports, cell by cell and bit row by bit row, the port with
//! the fewest fitting drops first and its shortest drop. A drop keeps the
//! M3 spacing model ([`Spacing::m3`]) from every M3 of another net (the
//! cells' own bridges, every row's, first) and the via spacing from every
//! V2 and V3; it may run along a bridge of its own net. A stage wire's M4
//! keeps the M4 end-to-end spacing from the other wires of its lane, and
//! from a wire on the next track the tip-to-tip spacing or a full parallel
//! run, its M4 running on to its M5 channel's V4 (#1086, [`Grid::span`]),
//! a net's wires of several bit rows each judged in its own row. Each
//! level's cells are its column's ([`Columns`], #1083); the
//! lanes are [`crate::grid::lanes`] or [`crate::lane_plan`]'s.

use std::collections::BTreeMap;

use crate::Generated;
use crate::columns::Columns;
use crate::grid::{Drop, Grid, Lane, PLAN, flipped, place, v3_reach};
use crate::m5_channel::Trunk;
use crate::rules::Rules;
use crate::schematic::{VDD, VSS};
use crate::shapes::{Rect, Spacing};
use crate::slice_stage::Stage;

/// The shapes a drop must keep clear of.
#[derive(Default)]
pub(crate) struct Board {
    m3: Vec<(String, Rect)>,
    v2: Vec<(String, Rect)>,
    v3: Vec<Rect>,
    /// The last cell each net has a port in, by bit row.
    last: BTreeMap<(usize, String), usize>,
}

fn near(a: &Rect, b: &Rect, d: i64) -> bool {
    a.x0 - d < b.x1 && b.x0 - d < a.x1
}

impl Grid {
    /// The M4 extent of stage wire `net` on lane `lane` from its drops
    /// there and its M5 channel's V4, plus `extra` (a column x not yet
    /// drawn): at least `m4_run` long.
    pub(crate) fn span(
        &self,
        r: &Rules,
        lane: usize,
        net: &str,
        extra: Option<i64>,
    ) -> Option<(i64, i64)> {
        let xs: Vec<i64> = (self.drops.iter())
            .filter(|d| d.net == net && d.lane == lane)
            .map(|d| d.x)
            .chain(extra)
            .collect();
        let (mut lo, mut hi) = (
            *xs.iter().min()? - v3_reach(r),
            *xs.iter().max()? + v3_reach(r),
        );
        if let Some(x) = self.trunk(net) {
            let v4 = r.v4_w / 2 + r.v4_m4_end;
            (lo, hi) = (lo.min(x - v4), hi.max(x + v4));
        }
        let pad = (r.m4_run - (hi - lo)).max(0);
        Some((lo - pad / 2, hi + pad - pad / 2))
    }

    /// Whether `d` keeps clear of `b` and, on a shared lane, of the other
    /// wires' M4; and whether it draws its own V2.
    fn fits(&self, r: &Rules, b: &Board, d: &Drop) -> Option<bool> {
        let (m3, v2, v3) = d.shapes(r);
        let sp3 = Spacing::m3(r);
        let reach = r.du(120.0);
        let clash = |x: &Rect, y: &Rect, sp: &Spacing| x.touches(y) || sp.clash(x, y);
        for (n, x) in b.m3.iter().filter(|(_, x)| near(x, &m3, reach)) {
            if *n != d.net && clash(x, &m3, &sp3) {
                return None;
            }
        }
        let shared = b.v2.iter().any(|(n, x)| *n == d.net && *x == v2);
        let via2 = Spacing::via(r.v2_space, r.v2_corner);
        if !shared
            && b.v2
                .iter()
                .any(|(_, x)| near(x, &v2, reach) && clash(x, &v2, &via2))
        {
            return None;
        }
        let via3 = Spacing::via(r.v3_space, r.v3_corner);
        if b.v3
            .iter()
            .any(|x| near(x, &v3, reach) && clash(x, &v3, &via3))
        {
            return None;
        }
        let lane = &self.lanes[d.lane];
        if lane.spine.is_none() {
            // a wire with ports in cells still to route runs on right
            let row = d.lane / PLAN.len();
            let open = |n: &str, (lo, hi): (i64, i64)| {
                let more = (b.last.get(&(row, n.to_string()))).is_some_and(|c| *c > d.cell);
                (lo, if more { i64::MAX / 2 } else { hi })
            };
            let me = open(&d.net, self.span(r, d.lane, &d.net, Some(d.x))?);
            for n in lane.nets.iter().filter(|n| **n != d.net) {
                if let Some(o) = self.span(r, d.lane, n, None).map(|o| open(n, o))
                    && (o.0 - me.1).max(me.0 - o.1) < r.m4_tip_space
                {
                    return None;
                }
            }
            // a wire on the next track down or up: tips `m4_tip_space`
            // apart, or a parallel run of `m4_run` (M4.S.3–5)
            let next = [d.lane.wrapping_sub(1), d.lane + 1];
            for (j, l) in next.iter().filter_map(|j| Some((*j, self.lanes.get(*j)?))) {
                for n in l.nets.iter().filter(|_| l.spine.is_none()) {
                    if let Some(o) = self.span(r, j, n, None).map(|o| open(n, o)) {
                        let gap = (o.0 - me.1).max(me.0 - o.1);
                        if -r.m4_run < gap && gap < r.m4_tip_space {
                            return None;
                        }
                    }
                }
            }
        }
        Some(!shared)
    }
}

/// The drops of `cell`'s port `p` (slice net `net`) in cell `k` at
/// `(dx, dy)`, flipped when `flip`, onto lane `lane` that keep clear of
/// `b`.
pub(crate) fn options(
    g: &Grid,
    r: &Rules,
    b: &Board,
    cell: &Generated,
    (k, dx, dy, flip): (usize, i64, i64, bool),
    (p, net, lane): (&str, &str, usize),
) -> Vec<Drop> {
    let (w, h) = (cell.layout.width, cell.layout.height);
    let edge = r.v2_w / 2 + r.v2_m2_end;
    let yt = g.track(r, lane);
    let mut opts = Vec::new();
    for seg in cell.routing.segments.get(p).into_iter().flatten() {
        let seg = place(seg, (0, dy), flip, h);
        let y = (seg.y0 + seg.y1) / 2;
        for c in 0..w / r.m3_track_pitch {
            let x = dx + r.m3_track_offset + c * r.m3_track_pitch;
            if x - dx < seg.x0 + edge || x - dx > seg.x1 - edge {
                continue;
            }
            let mut d = Drop {
                cell: k,
                net: net.to_string(),
                x,
                y,
                new_v2: true,
                lane,
                track: yt,
            };
            if let Some(new) = g.fits(r, b, &d) {
                d.new_v2 = new;
                opts.push(d);
            }
        }
    }
    opts
}

/// The board of the bridges of every stage of `stages`, each its
/// column's cell placed.
pub(crate) fn bridges(cols: &Columns, stages: &[Stage]) -> Board {
    let mut b = Board::default();
    for st in stages {
        let cell = cols.cell(st.level);
        let h = cell.layout.height;
        let put = |x: &Rect| place(x, cols.origin(st), flipped(st.level), h);
        for (net, bs) in &cell.routing.bridges {
            for br in bs {
                b.m3.push((st.net(net), put(&br.m3)));
                b.v2.extend(br.v2.iter().map(|v| (st.net(net), put(v))));
            }
        }
    }
    b
}

/// Route the drops of every port of each stage of `stages`, its
/// column's cell of `cols`, onto `lanes`, the nets of several bit rows
/// on `trunks` (module notes).
pub fn route(
    r: &Rules,
    cols: &Columns,
    stages: &[Stage],
    lanes: Vec<Lane>,
    trunks: Vec<Trunk>,
) -> Result<Grid, String> {
    let h = cols.height();
    let mut b = bridges(cols, stages);
    for (k, st) in stages.iter().enumerate() {
        for p in &cols.cell(st.level).schematic.ports {
            b.last.insert((st.bit, st.net(p)), k);
        }
    }
    let rows = stages.iter().map(|s| s.bit + 1).max().unwrap_or(0);
    let mut rails = Vec::new();
    for row in 0..rows as i64 {
        for (y, n) in cols.cells.iter().flat_map(|c| c.1.template(r).rails()) {
            if !rails.contains(&(y + row * h, n)) {
                rails.push((y + row * h, n));
            }
        }
    }
    let mut g = Grid {
        lanes,
        drops: Vec::new(),
        width: cols.width(),
        height: rows as i64 * h,
        row_h: h,
        rails,
        trunks,
    };
    for (k, st) in stages.iter().enumerate() {
        let cell = cols.cell(st.level);
        let (dx, dy) = cols.origin(st);
        let mut pins: Vec<&String> = (cell.schematic.ports.iter())
            .filter(|p| *p != VSS && *p != VDD)
            .collect();
        while !pins.is_empty() {
            let mut best: Option<(usize, usize, Drop)> = None;
            for (i, p) in pins.iter().enumerate() {
                let net = st.net(p);
                let lane = g.lane_of(st.bit, &net)?;
                let yt = g.track(r, lane);
                let at = (k, dx, dy, flipped(st.level));
                let opts = options(&g, r, &b, cell, at, (p, &net, lane));
                let Some(d) = opts.iter().min_by_key(|d| (d.y - yt).abs()) else {
                    return Err(format!("cell {k} port {p} ({net}): no drop fits"));
                };
                if best.as_ref().is_none_or(|x| opts.len() < x.1) {
                    best = Some((i, opts.len(), d.clone()));
                }
            }
            let Some((i, _, d)) = best else { break };
            let (m3, v2, v3) = d.shapes(r);
            b.m3.push((d.net.clone(), m3));
            b.v2.push((d.net.clone(), v2));
            b.v3.push(v3);
            g.drops.push(d);
            pins.remove(i);
        }
    }
    Ok(g)
}
