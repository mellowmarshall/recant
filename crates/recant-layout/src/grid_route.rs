//! The grid's pin-drop router (issues #1003, #1009; [`crate::grid`]):
//! each cell's ports, cell by cell and bit row by bit row, the port with
//! the fewest fitting drops first and its shortest drop, the next
//! shortest when a later port of the cell finds none (a bounded
//! backtracking search, #1089). A drop keeps the
//! M3 spacing model ([`Spacing::m3`]) from every M3 of another net (the
//! cells' own bridges, every row's, first) and the via spacing from every
//! V2 and V3; it may run along a bridge of its own net. A stage wire's M4
//! keeps the M4 end-to-end spacing from the other wires of its lane, and
//! from a wire on the next track the tip-to-tip spacing or a full parallel
//! run, its M4 running on to its M5 channel's V4 (#1086, [`Grid::span`]),
//! a net's wires of several bit rows each judged in its own row. Each
//! stage's cell is its function's ([`Columns`], #1083); the lanes are
//! [`crate::grid::lanes`] or [`crate::lane_plan`]'s. On an irregular slice
//! (#1089, [`crate::dag_lanes`]) each drop keeps inside its wire's window
//! and the M4 is the plan's, clear by construction.

use std::collections::BTreeMap;

use crate::Generated;
use crate::columns::Columns;
use crate::grid::{Drop, Grid, Lane, PLAN, Window, flipped, place, v3_reach};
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
    last: Vec<BTreeMap<String, usize>>,
}

fn near(a: &Rect, b: &Rect, d: i64) -> bool {
    a.x0 - d < b.x1 && b.x0 - d < a.x1 && a.y0 - d < b.y1 && b.y0 - d < a.y1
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
        let (min_x, max_x) = self
            .drops
            .iter()
            .filter(|d| d.net == net && d.lane == lane)
            .map(|d| d.x)
            .chain(extra)
            .fold(None, |acc: Option<(i64, i64)>, x| {
                Some(acc.map_or((x, x), |(lo, hi)| (lo.min(x), hi.max(x))))
            })?;
        let reach = v3_reach(r);
        let (mut lo, mut hi) = (min_x - reach, max_x + reach);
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
        let r3 = sp3.max_reach() + 1;
        let clash = |x: &Rect, y: &Rect, sp: &Spacing| x.touches(y) || sp.clash(x, y);
        for (n, x) in b.m3.iter().filter(|(_, x)| near(x, &m3, r3)) {
            if *n != d.net && clash(x, &m3, &sp3) {
                return None;
            }
        }
        let shared = b.v2.iter().any(|(n, x)| *n == d.net && *x == v2);
        let via2 = Spacing::via(r.v2_space, r.v2_corner);
        let r2 = via2.max_reach() + 1;
        if !shared
            && b.v2
                .iter()
                .any(|(_, x)| near(x, &v2, r2) && clash(x, &v2, &via2))
        {
            return None;
        }
        let via3 = Spacing::via(r.v3_space, r.v3_corner);
        let r3v = via3.max_reach() + 1;
        if b.v3
            .iter()
            .any(|x| near(x, &v3, r3v) && clash(x, &v3, &via3))
        {
            return None;
        }
        let lane = &self.lanes[d.lane];
        if self.trimmed() {
            return Some(!shared);
        }
        if lane.spine.is_none() {
            let row = d.lane / PLAN.len();
            let last_row = b.last.get(row);
            let open = |n: &str, (lo, hi): (i64, i64)| {
                let more = last_row.and_then(|m| m.get(n)).is_some_and(|c| *c > d.cell);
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
    let window = g.windows.get(&(lane / PLAN.len(), net.to_string()));
    let mut opts = Vec::new();
    let mut probe = Drop {
        cell: k,
        net: net.to_string(),
        x: 0,
        y: 0,
        new_v2: true,
        lane,
        track: yt,
    };
    for seg in cell.routing.segments.get(p).into_iter().flatten() {
        let seg = place(seg, (0, dy), flip, h);
        let y = (seg.y0 + seg.y1) / 2;
        for c in 0..w / r.m3_track_pitch {
            let x = dx + r.m3_track_offset + c * r.m3_track_pitch;
            if x - dx < seg.x0 + edge || x - dx > seg.x1 - edge {
                continue;
            }
            if window.is_some_and(|w| x < w.drops.0 || x > w.drops.1) {
                continue;
            }
            probe.x = x;
            probe.y = y;
            if let Some(new) = g.fits(r, b, &probe) {
                let mut hit = probe.clone();
                hit.new_v2 = new;
                opts.push(hit);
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
        let cell = cols.cell(st.op);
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
/// function's cell of `cols`, onto `lanes`, the nets of several bit rows
/// on `trunks`, each drop inside its net's window of `windows` (module
/// notes).
pub fn route(
    r: &Rules,
    cols: &Columns,
    stages: &[Stage],
    (lanes, trunks): (Vec<Lane>, Vec<Trunk>),
    windows: BTreeMap<(usize, String), Window>,
) -> Result<Grid, String> {
    let h = cols.height();
    let rows = stages.iter().map(|s| s.bit + 1).max().unwrap_or(0);
    let mut b = bridges(cols, stages);
    b.last.resize_with(rows, BTreeMap::new);
    for (k, st) in stages.iter().enumerate() {
        for p in &cols.cell(st.op).schematic.ports {
            b.last[st.bit].insert(st.net(p), k);
        }
    }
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
        windows,
    };
    for (k, st) in stages.iter().enumerate() {
        let cell = cols.cell(st.op);
        let (dx, dy) = cols.origin(st);
        let mut pins: Vec<&String> = (cell.schematic.ports.iter())
            .filter(|p| *p != VSS && *p != VDD)
            .collect();
        let at = (k, dx, dy, flipped(st.level));
        let mut c = Cell {
            g: &mut g,
            b: &mut b,
            budget: CELL_BUDGET,
            stuck: None,
        };
        if !c.place(r, (cell, st, at), &mut pins)? {
            let (p, net) = c.stuck.unwrap_or_default();
            return Err(format!("cell {k} port {p} ({net}): no drop fits"));
        }
    }
    Ok(g)
}

/// Whether the drops of `pins` of stage `st` (stage `k` of a slice of
/// `cols`) fit `g`'s lanes beside its cell's own bridges alone (the
/// search of [`route`], within `budget` drops).
pub(crate) fn cell_fits(
    r: &Rules,
    g: &mut Grid,
    (cols, st, k): (&Columns, &Stage, usize),
    mut pins: Vec<&String>,
    budget: usize,
) -> Result<bool, String> {
    let mut b = bridges(cols, std::slice::from_ref(st));
    let (dx, dy) = cols.origin(st);
    let n = g.drops.len();
    let mut c = Cell {
        g,
        b: &mut b,
        budget,
        stuck: None,
    };
    let at = (k, dx, dy, flipped(st.level));
    let ok = c.place(r, (cols.cell(st.op), st, at), &mut pins)?;
    g.drops.truncate(n);
    Ok(ok)
}

/// The most drops one cell's search places before it gives up.
const CELL_BUDGET: usize = 1 << 12;

/// One cell's drops being placed: the grid and board they go on, the
/// search's budget left, and the first port found with no drop.
struct Cell<'a> {
    g: &'a mut Grid,
    b: &'a mut Board,
    budget: usize,
    stuck: Option<(String, String)>,
}

impl Cell<'_> {
    /// Place the drops of `pins` of `cell` (stage `st` at `at`): the port
    /// with the fewest fitting drops first and its shortest drop, the next
    /// shortest when a later port finds none (module notes).
    fn place(
        &mut self,
        r: &Rules,
        (cell, st, at): (&Generated, &Stage, (usize, i64, i64, bool)),
        pins: &mut Vec<&String>,
    ) -> Result<bool, String> {
        let mut best: Option<(usize, Vec<Drop>)> = None;
        for (i, p) in pins.iter().enumerate() {
            let net = st.net(p);
            let lane = self.g.lane_of(st.bit, &net)?;
            let yt = self.g.track(r, lane);
            let mut opts = options(self.g, r, self.b, cell, at, (p, &net, lane));
            if opts.is_empty() {
                self.stuck.get_or_insert(((*p).clone(), net));
                return Ok(false);
            }
            opts.sort_by_key(|d| (d.y - yt).abs());
            if best.as_ref().is_none_or(|x| opts.len() < x.1.len()) {
                best = Some((i, opts));
            }
        }
        let Some((i, opts)) = best else {
            return Ok(true);
        };
        let p = pins.remove(i);
        for d in opts {
            if self.budget == 0 {
                break;
            }
            self.budget -= 1;
            let (m3, v2, v3) = d.shapes(r);
            self.b.m3.push((d.net.clone(), m3));
            self.b.v2.push((d.net.clone(), v2));
            self.b.v3.push(v3);
            self.g.drops.push(d);
            if self.place(r, (cell, st, at), pins)? {
                return Ok(true);
            }
            self.g.drops.pop();
            self.b.m3.pop();
            self.b.v2.pop();
            self.b.v3.pop();
        }
        pins.insert(i, p);
        Ok(false)
    }
}
