//! The grid's pin-drop router (issues #1003, #1009; [`crate::grid`]):
//! each cell's ports, cell by cell and bit row by bit row, the port with
//! the fewest fitting drops first and its shortest drop. A drop keeps the
//! M3 spacing model ([`Spacing::m3`]) from every M3 of another net (the
//! cells' own bridges, every row's, first) and the via spacing from every
//! V2 and V3; it may run along a bridge of its own net. A stage wire's M4
//! keeps the M4 end-to-end spacing from the other wires of its lane, and
//! from a wire on the next track the tip-to-tip spacing or a full parallel
//! run.
//!
//! **Port lanes** (#1013, [`port_lanes`]): a slice of one level gives each
//! port of its cell a lane of its own, the same in every row: the tracks
//! each port's drops reach past the cell's own bridges, matched to the
//! ports (augmenting paths, the ports with the fewest tracks first).

use std::collections::BTreeMap;

use crate::Generated;
use crate::grid::{Drop, Grid, Lane, PLAN, Spine, flipped, place, v3_reach};
use crate::rules::Rules;
use crate::schematic::{VDD, VSS};
use crate::shapes::{Rect, Spacing};
use crate::slice_stage::Stage;

/// The shapes a drop must keep clear of.
#[derive(Default)]
struct Board {
    m3: Vec<(String, Rect)>,
    v2: Vec<(String, Rect)>,
    v3: Vec<Rect>,
    /// The last cell each net has a port in.
    last: BTreeMap<String, usize>,
}

fn near(a: &Rect, b: &Rect, d: i64) -> bool {
    a.x0 - d < b.x1 && b.x0 - d < a.x1
}

impl Grid {
    /// The M4 extent of stage wire `net` from its drops, plus `extra` (a
    /// column x not yet drawn): at least `m4_run` long.
    pub(crate) fn span(&self, r: &Rules, net: &str, extra: Option<i64>) -> Option<(i64, i64)> {
        let xs: Vec<i64> = (self.drops.iter().filter(|d| d.net == net).map(|d| d.x))
            .chain(extra)
            .collect();
        let (lo, hi) = (
            *xs.iter().min()? - v3_reach(r),
            *xs.iter().max()? + v3_reach(r),
        );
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
            let open = |n: &str, (lo, hi): (i64, i64)| {
                let more = b.last.get(n).is_some_and(|c| *c > d.cell);
                (lo, if more { i64::MAX / 2 } else { hi })
            };
            let me = open(&d.net, self.span(r, &d.net, Some(d.x))?);
            for n in lane.nets.iter().filter(|n| **n != d.net) {
                if let Some(o) = self.span(r, n, None).map(|o| open(n, o))
                    && (o.0 - me.1).max(me.0 - o.1) < r.m4_tip_space
                {
                    return None;
                }
            }
            // a wire on the next track down or up: tips `m4_tip_space`
            // apart, or a parallel run of `m4_run` (M4.S.3–5)
            let next = [d.lane.wrapping_sub(1), d.lane + 1];
            for l in next.iter().filter_map(|j| self.lanes.get(*j)) {
                for n in l.nets.iter().filter(|_| l.spine.is_none()) {
                    if let Some(o) = self.span(r, n, None).map(|o| open(n, o)) {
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
fn options(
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

/// The board of `cell`'s bridges, placed once per stage of `stages`.
fn bridges(cell: &Generated, stages: &[Stage]) -> Board {
    let (w, h) = (cell.layout.width, cell.layout.height);
    let mut b = Board::default();
    for st in stages {
        let put = |x: &Rect| place(x, origin(st, w, h), flipped(st.level), h);
        for (net, bs) in &cell.routing.bridges {
            for br in bs {
                b.m3.push((st.net(net), put(&br.m3)));
                b.v2.extend(br.v2.iter().map(|v| (st.net(net), put(v))));
            }
        }
    }
    b
}

/// The lane of a grid net's spine side, by its name.
fn spine(net: &str) -> Option<Spine> {
    match () {
        _ if net.starts_with("ph") => Some(Spine::Left),
        _ if net.starts_with("cl") => Some(Spine::Right),
        _ => None,
    }
}

/// The port lanes of a one-level slice of `cell` placing `stages`, one
/// stage a row (module notes), or why there are none.
pub fn port_lanes(r: &Rules, cell: &Generated, stages: &[Stage]) -> Result<Vec<Lane>, String> {
    let level = stages.first().map_or(1, |s| s.level);
    if let Some(s) = stages.iter().find(|s| s.level != level) {
        return Err(format!(
            "{}: level {}, not {level}: an Op::{:?} slice places one level (more: not placed yet)",
            s.name, s.level, s.op
        ));
    }
    let ports: Vec<&String> = (cell.schematic.ports.iter())
        .filter(|p| *p != VSS && *p != VDD)
        .collect();
    let mut rows: Vec<Vec<String>> = Vec::new();
    for (i, st) in stages.iter().enumerate() {
        let mine: Vec<String> = ports.iter().map(|p| st.net(p)).collect();
        if let Some((n, o)) = (mine.iter())
            .filter(|n| spine(n).is_none())
            .find_map(|n| rows.iter().position(|row| row.contains(n)).map(|o| (n, o)))
        {
            return Err(format!(
                "{n}: in bit rows {o} and {i}: a net across rows needs M5 channels (not placed yet)"
            ));
        }
        rows.push(mine);
    }
    let alone = Stage {
        level,
        bit: 0,
        ..stages[0].clone()
    };
    let b = bridges(cell, std::slice::from_ref(&alone));
    let lane = |net: &str| Lane {
        nets: vec![net.to_string()],
        spine: Some(Spine::Left),
    };
    let probe = Grid {
        lanes: (0..PLAN.len()).map(|_| lane("")).collect(),
        drops: Vec::new(),
        width: cell.layout.width,
        height: cell.layout.height,
        row_h: cell.layout.height,
        rails: Vec::new(),
    };
    let at = (0, 0, 0, flipped(level));
    let reach: Vec<Vec<usize>> = (ports.iter())
        .map(|p| {
            (0..PLAN.len())
                .filter(|j| !options(&probe, r, &b, cell, at, (p, p, *j)).is_empty())
                .collect()
        })
        .collect();
    let mut order: Vec<usize> = (0..ports.len()).collect();
    order.sort_by_key(|i| reach[*i].len());
    let mut owner: Vec<Option<usize>> = vec![None; PLAN.len()];
    for i in order {
        let mut seen = vec![false; PLAN.len()];
        if !augment(i, &reach, &mut owner, &mut seen) {
            return Err(format!(
                "port {}: none of the tracks {:?} is free",
                ports[i], reach[i]
            ));
        }
    }
    Ok((0..rows.len())
        .flat_map(|row| {
            let (rows, ports) = (&rows, &ports);
            owner.iter().map(move |o| match o {
                None => Lane {
                    nets: Vec::new(),
                    spine: None,
                },
                Some(i) => Lane {
                    nets: vec![rows[row][*i].clone()],
                    spine: spine(ports[*i]),
                },
            })
        })
        .collect())
}

/// Kuhn's augmenting path from port `i` over the tracks it `reach`es.
fn augment(i: usize, reach: &[Vec<usize>], owner: &mut [Option<usize>], seen: &mut [bool]) -> bool {
    for &j in &reach[i] {
        if seen[j] {
            continue;
        }
        seen[j] = true;
        if owner[j].is_none_or(|o| augment(o, reach, owner, seen)) {
            owner[j] = Some(i);
            return true;
        }
    }
    false
}

/// The origin of stage `st`'s cell, `w` wide and `h` tall: its level's
/// column and its bit's row.
pub fn origin(st: &Stage, w: i64, h: i64) -> (i64, i64) {
    ((st.level as i64 - 1) * w, st.bit as i64 * h)
}

/// Route the drops of every port of `cell`, placed once per stage of
/// `stages`, onto `lanes` (module notes).
pub fn route(
    r: &Rules,
    cell: &Generated,
    stages: &[Stage],
    lanes: Vec<Lane>,
) -> Result<Grid, String> {
    let (w, h) = (cell.layout.width, cell.layout.height);
    let mut b = bridges(cell, stages);
    for (k, st) in stages.iter().enumerate() {
        for p in &cell.schematic.ports {
            b.last.insert(st.net(p), k);
        }
    }
    let rows = stages.iter().map(|s| s.bit + 1).max().unwrap_or(0);
    let mut rails = Vec::new();
    for row in 0..rows as i64 {
        for (y, n) in cell.template(r).rails() {
            if !rails.contains(&(y + row * h, n)) {
                rails.push((y + row * h, n));
            }
        }
    }
    let top = stages.iter().map(|s| s.level).max().unwrap_or(0);
    let mut g = Grid {
        lanes,
        drops: Vec::new(),
        width: top as i64 * w,
        height: rows as i64 * h,
        row_h: h,
        rails,
    };
    for (k, st) in stages.iter().enumerate() {
        let (dx, dy) = origin(st, w, h);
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
