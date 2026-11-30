//! The slice's bufferless power-clock grid (issue #1003): 16 M4 tracks,
//! one per phase `φ[7:0]` (`ph<i>`) and helper clamp `č[7:0]` (`cl<i>`),
//! each the full slice long and fed from its own M5 spine at the slice
//! edge (phases left, clamps right; the ideal sources sit at the spines'
//! top ends), plus 4 M4 tracks shared by the stage wires (wire `l` of the
//! even or the odd levels), on 22 tracks at the M4 pitch in the 4-row
//! height ([`PLAN`]; 768 nm of it the grid's).
//!
//! **Pin drops.** Every port of every cell but the rails rises
//! M2 → V2 → M3 → V3 → M4 on one M3 column of its cell ([`route`]): the V2
//! on one of the port's M2 segments (or on a V2 the net already has), the
//! M3 from there to its lane's track. A drop keeps the M3 spacing model
//! ([`Spacing::m3`]) from every M3 of another net, the cells' own bridges
//! first, and the via spacing from every V2 and V3; it may run along a
//! bridge of its own net. The router takes, cell by cell, the port with
//! the fewest fitting drops and its shortest one. A stage wire's M4 runs
//! between its drops and keeps the M4 end-to-end spacing from the other
//! wires of its lane.
//!
//! **Straps.** The M1 rails run on past both ends of the cells, where an
//! M3 strap per rail net (VSS, VDD) joins all its rails through V1/M2/V2:
//! one slice-wide VSS and one VDD.

use std::collections::BTreeMap;

use crate::Generated;
use crate::rules::{Layer, Rules};
use crate::schematic::{VDD, VSS};
use crate::shapes::{Label, Rect, Spacing};
use crate::slice::{LEVELS, Stage, signal};
use recant_spice::lal2_chain::wire;

/// The edge a clock lane's spine stands at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spine {
    /// Left of the cells (the phases).
    Left,
    /// Right of the cells (the clamps).
    Right,
}

/// One M4 track: its nets, and its spine (the grid nets).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lane {
    /// The nets on it (one for a grid net).
    pub nets: Vec<String>,
    /// Its spine, for a grid net.
    pub spine: Option<Spine>,
}

/// The lane plan, bottom to top (`w<l><e|o>`: wire `l` of the even or
/// odd levels; empty: a spare track). Two ports fix it: a latch's `ph3`
/// rises only to the 8 lowest tracks and its `r1h` to the 3 lowest (their
/// columns run under other nets' bridges), so the odd levels' cells
/// (upright) take the phases their `ph3` carries (`φ1, φ3, φ5, φ7`) and
/// the even levels' wire 1 low, the even levels' cells (flipped,
/// [`flipped`]) the others high. A wire lane serves levels `k` and `k + 2`
/// end to end.
pub const PLAN: [&str; 22] = [
    "ph1", "w1e", "ph3", "ph5", "ph7", "cl0", "cl1", "w0e", "cl2", "cl3", "cl4", "cl5", "w0o",
    "cl6", "cl7", "", "ph0", "ph2", "ph4", "ph6", "w1o", "",
];

/// Whether the cell of `level` is flipped upside down (its rails stay on
/// theirs: VSS at both edges and the middle).
pub fn flipped(level: usize) -> bool {
    level.is_multiple_of(2)
}

/// The lanes of [`PLAN`].
pub fn lanes() -> Vec<Lane> {
    PLAN.iter()
        .map(|p| match p.strip_prefix('w') {
            Some(w) => {
                let (l, odd) = (u8::from(w.starts_with('1')), usize::from(w.ends_with('o')));
                let nets = (0..=LEVELS + 1)
                    .filter(|k| k % 2 == odd)
                    .map(|k| wire(&signal(k), l))
                    .collect();
                Lane { nets, spine: None }
            }
            None if p.is_empty() => Lane {
                nets: Vec::new(),
                spine: None,
            },
            None => Lane {
                nets: vec![p.to_string()],
                spine: Some(if p.starts_with("ph") {
                    Spine::Left
                } else {
                    Spine::Right
                }),
            },
        })
        .collect()
}

/// `x` of a cell placed at `dx`, flipped upside down in a cell `h` tall
/// when `flip`.
pub fn place(x: &Rect, dx: i64, flip: bool, h: i64) -> Rect {
    let (y0, y1) = if flip {
        (h - x.y1, h - x.y0)
    } else {
        (x.y0, x.y1)
    };
    Rect::new(x.x0 + dx, y0, x.x1 + dx, y1)
}

/// One pin drop: its cell, net, M3 column x, the V2's y (on the port's M2
/// segment), whether that V2 is new, and its lane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drop {
    /// The cell (stage index, left to right).
    pub cell: usize,
    /// The slice net.
    pub net: String,
    /// The column centre.
    pub x: i64,
    /// The V2 centre.
    pub y: i64,
    /// Whether the drop draws its V2 (else the net's bridge has it).
    pub new_v2: bool,
    /// Its lane.
    pub lane: usize,
}

/// The routed grid.
#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    /// The tracks.
    pub lanes: Vec<Lane>,
    /// Every pin drop.
    pub drops: Vec<Drop>,
    /// The cells' total width.
    pub width: i64,
    /// The slice height.
    pub height: i64,
    /// The M1 rails: (centre y, net).
    pub rails: Vec<(i64, &'static str)>,
}

/// The track centre of lane `j`.
pub fn track_y(r: &Rules, j: usize) -> i64 {
    r.m4_pitch / 2 + j as i64 * r.m4_pitch
}

/// How far an M4 runs past a V3 centre.
fn v3_reach(r: &Rules) -> i64 {
    r.v3_w / 2 + r.v3_m4_end
}

impl Drop {
    /// Its M3, V2 and V3.
    pub fn shapes(&self, r: &Rules) -> (Rect, Rect, Rect) {
        let yt = track_y(r, self.lane);
        let (lo2, hi2) = (
            self.y - r.v2_w / 2 - r.v2_m3_end,
            self.y + r.v2_w / 2 + r.v2_m3_end,
        );
        let (lo3, hi3) = (yt - r.m4_w / 2 - r.v3_m3_end, yt + r.m4_w / 2 + r.v3_m3_end);
        let m3 = Rect::new(
            self.x - r.m3_w / 2,
            lo2.min(lo3),
            self.x + r.m3_w / 2,
            hi2.max(hi3),
        );
        let v2 = Rect::square(self.x, self.y, r.v2_w);
        let v3 = Rect::new(
            self.x - r.v3_w / 2,
            yt - r.m4_w / 2,
            self.x + r.v3_w / 2,
            yt + r.m4_w / 2,
        );
        (m3, v2, v3)
    }
}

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
    fn span(&self, r: &Rules, net: &str, extra: Option<i64>) -> Option<(i64, i64)> {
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
        }
        Some(!shared)
    }

    /// The lane of `net`.
    pub fn lane_of(&self, net: &str) -> Result<usize, String> {
        (self
            .lanes
            .iter()
            .position(|l| l.nets.iter().any(|n| n == net)))
        .ok_or(format!("{net}: on no M4 lane"))
    }

    /// The x of the spine of grid lane `j`.
    pub fn spine_x(&self, r: &Rules, j: usize) -> Option<i64> {
        let side = self.lanes[j].spine?;
        let i = (self.lanes[..j]
            .iter()
            .filter(|l| l.spine == Some(side))
            .count()
            + 2) as i64;
        Some(match side {
            Spine::Left => -i * r.m5_pitch,
            Spine::Right => self.width + i * r.m5_pitch,
        })
    }

    /// The x-extent of the M4 of lane `j`'s net `net`.
    pub fn extent(&self, r: &Rules, j: usize, net: &str) -> Option<(i64, i64)> {
        let xs = self.drops.iter().filter(|d| d.net == net).map(|d| d.x);
        let (lo, hi) = (
            xs.clone().min().map_or(0, |x| x - v3_reach(r)),
            xs.max().map_or(self.width, |x| x + v3_reach(r)),
        );
        let reach = r.v4_w / 2 + r.v4_m4_end;
        match (self.lanes[j].spine, self.spine_x(r, j)) {
            (Some(Spine::Left), Some(s)) => Some((s - reach, hi.max(self.width))),
            (Some(Spine::Right), Some(s)) => Some((lo.min(0), s + reach)),
            _ => self.span(r, net, None),
        }
    }

    /// The same grid with the drops of `a` and `b` in cell `cell` on each
    /// other's lanes (a tap swap: the LVS mutant).
    pub fn swapped(&self, cell: usize, a: &str, b: &str) -> Result<Grid, String> {
        let mut g = self.clone();
        let find = |n: &str| {
            (g.drops.iter().position(|d| d.cell == cell && d.net == n))
                .ok_or(format!("no drop of {n} in cell {cell}"))
        };
        let (i, k) = (find(a)?, find(b)?);
        let (la, lb) = (g.drops[i].lane, g.drops[k].lane);
        g.drops[i].lane = lb;
        g.drops[k].lane = la;
        Ok(g)
    }

    /// The x of the VSS and VDD straps at each end.
    fn straps(&self, r: &Rules) -> [(i64, i64); 2] {
        let col = |c: i64| r.m3_track_offset + c * r.m3_track_pitch;
        let n = self.width / r.m3_track_pitch;
        [(col(-1), col(-2)), (col(n), col(n + 1))]
    }

    /// The grid's shapes and labels.
    pub fn shapes(&self, r: &Rules) -> (Vec<(Layer, Rect)>, Vec<Label>) {
        let l = &r.layers;
        let mut out = Vec::new();
        let mut labels = Vec::new();
        for d in &self.drops {
            let (m3, v2, v3) = d.shapes(r);
            out.extend([(l.m3, m3), (l.v3, v3)]);
            if d.new_v2 {
                out.push((l.v2, v2));
            }
        }
        for (j, lane) in self.lanes.iter().enumerate() {
            let y = track_y(r, j);
            for n in &lane.nets {
                let Some((x0, x1)) = self.extent(r, j, n) else {
                    continue;
                };
                out.push((l.m4, Rect::new(x0, y - r.m4_w / 2, x1, y + r.m4_w / 2)));
                match self.spine_x(r, j) {
                    Some(s) => {
                        out.push((l.v4, Rect::square(s, y, r.v4_w)));
                        out.push((
                            l.m5,
                            Rect::new(s - r.m5_w / 2, 0, s + r.m5_w / 2, self.height),
                        ));
                        labels.push(label(l.m5_pin, s, self.height - r.m5_w, n));
                    }
                    None => labels.push(label(l.m4_pin, (x0 + x1) / 2, y, n)),
                }
            }
        }
        let pad = r.m2_long / 2 + r.v2_w / 2;
        let [(lv, ld), (rv, rd)] = self.straps(r);
        for (y, _) in &self.rails {
            let w = r.rail_w / 2;
            out.push((l.m1, Rect::new(ld - pad, y - w, 0, y + w)));
            out.push((l.m1, Rect::new(self.width, y - w, rd + pad, y + w)));
        }
        for (xs, net) in [(lv, VSS), (ld, VDD), (rv, VSS), (rd, VDD)] {
            let ys: Vec<i64> = self
                .rails
                .iter()
                .filter(|x| x.1 == net)
                .map(|x| x.0)
                .collect();
            for &y in &ys {
                out.push((l.v1, Rect::square(xs, y, r.v1_w)));
                let h = r.m2_w / 2;
                out.push((l.m2, Rect::new(xs - pad, y - h, xs + pad, y + h)));
                out.push((l.v2, Rect::square(xs, y, r.v2_w)));
            }
            let end = r.v2_w / 2 + r.v2_m3_end;
            let (lo, hi) = (ys.iter().min().copied(), ys.iter().max().copied());
            if let (Some(lo), Some(hi)) = (lo, hi) {
                out.push((
                    l.m3,
                    Rect::new(xs - r.m3_w / 2, lo - end, xs + r.m3_w / 2, hi + end),
                ));
            }
        }
        (out, labels)
    }
}

fn label(layer: Layer, x: i64, y: i64, text: &str) -> Label {
    Label {
        layer,
        x,
        y,
        text: text.to_string(),
    }
}

/// Route the drops of every port of `cell`, placed once per stage of
/// `stages` (module notes).
pub fn route(r: &Rules, cell: &Generated, stages: &[Stage]) -> Result<Grid, String> {
    let (w, h) = (cell.layout.width, cell.layout.height);
    let mut b = Board::default();
    for (k, st) in stages.iter().enumerate() {
        let put = |x: &Rect| place(x, k as i64 * w, flipped(st.level), h);
        for (net, bs) in &cell.routing.bridges {
            for br in bs {
                b.m3.push((st.net(net), put(&br.m3)));
                b.v2.extend(br.v2.iter().map(|v| (st.net(net), put(v))));
            }
        }
    }
    for (k, st) in stages.iter().enumerate() {
        for p in &cell.schematic.ports {
            b.last.insert(st.net(p), k);
        }
    }
    let mut g = Grid {
        lanes: lanes(),
        drops: Vec::new(),
        width: stages.len() as i64 * w,
        height: cell.layout.height,
        rails: cell.template(r).rails(),
    };
    let edge = r.v2_w / 2 + r.v2_m2_end;
    for (k, st) in stages.iter().enumerate() {
        let dx = k as i64 * w;
        let mut pins: Vec<&String> = (cell.schematic.ports.iter())
            .filter(|p| *p != VSS && *p != VDD)
            .collect();
        while !pins.is_empty() {
            let mut best: Option<(usize, usize, Drop)> = None;
            for (i, p) in pins.iter().enumerate() {
                let net = st.net(p);
                let lane = g.lane_of(&net)?;
                let yt = track_y(r, lane);
                let mut opts: Vec<Drop> = Vec::new();
                for seg in cell.routing.segments.get(*p).into_iter().flatten() {
                    let seg = place(seg, 0, flipped(st.level), h);
                    let y = (seg.y0 + seg.y1) / 2;
                    for c in 0..w / r.m3_track_pitch {
                        let x = dx + r.m3_track_offset + c * r.m3_track_pitch;
                        if x - dx < seg.x0 + edge || x - dx > seg.x1 - edge {
                            continue;
                        }
                        let mut d = Drop {
                            cell: k,
                            net: net.clone(),
                            x,
                            y,
                            new_v2: true,
                            lane,
                        };
                        if let Some(new) = g.fits(r, &b, &d) {
                            d.new_v2 = new;
                            opts.push(d);
                        }
                    }
                }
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

#[cfg(test)]
mod tests {
    use super::*;
    use recant_spice::clocks::{self, TICKS};
    use recant_spice::lal2;

    /// 22 lanes: every grid net once with its spine side, every stage wire
    /// once, no two shared lanes adjacent, and the top track inside the
    /// 4-row height.
    #[test]
    fn lanes_hold_every_net_once() {
        let r = Rules::asap7();
        let ls = lanes();
        assert_eq!(ls.len(), 22);
        let grid: Vec<&Lane> = ls.iter().filter(|l| l.spine.is_some()).collect();
        assert_eq!(grid.len(), 16);
        for i in 0..TICKS {
            let side = |n: String| {
                ls.iter()
                    .find(|l| l.nets == [n.clone()])
                    .and_then(|l| l.spine)
            };
            assert_eq!(side(clocks::hat(i)), Some(Spine::Left));
            assert_eq!(side(lal2::clamp(i)), Some(Spine::Right));
        }
        let mut wires: Vec<&String> = ls
            .iter()
            .filter(|l| l.spine.is_none())
            .flat_map(|l| &l.nets)
            .collect();
        wires.sort();
        assert_eq!(wires.len(), 2 * (LEVELS + 2));
        wires.dedup();
        assert_eq!(wires.len(), 2 * (LEVELS + 2));
        let wires = |l: &Lane| l.spine.is_none() && !l.nets.is_empty();
        assert!(ls.windows(2).all(|w| !(wires(&w[0]) && wires(&w[1]))));
        // the ports that rise only so far: the upright cells' `ph3`
        // (φ1, φ3, φ5, φ7) on the 8 lowest tracks, the even levels' wire 1
        // on the 3 lowest; the flipped cells' mirror image
        for (k, n) in ls
            .iter()
            .enumerate()
            .flat_map(|(k, l)| l.nets.iter().map(move |n| (k, n)))
        {
            if ["ph1", "ph3", "ph5", "ph7"].contains(&n.as_str()) {
                assert!(k < 8, "{n}");
            }
            if ["ph0", "ph2", "ph4", "ph6"].contains(&n.as_str()) {
                assert!(k >= 14, "{n}");
            }
            if n == "s4_1h" {
                assert!(k < 3);
            }
            if n == "s5_1h" {
                assert!(k >= 19);
            }
        }
        assert_eq!(r.dbu.nm(track_y(&r, 21) + r.m4_w / 2), 1044.0);
        assert_eq!(16.0 * r.dbu.nm(r.m4_pitch), 768.0);
    }
}
