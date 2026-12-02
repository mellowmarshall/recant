//! The slice's bufferless power-clock grid (issues #1003, #1009): per bit
//! row, 16 M4 tracks, one per phase `φ[7:0]` (`ph<i>`) and helper clamp
//! `č[7:0]` (`cl<i>`), each the full slice long, plus 4 M4 tracks shared
//! by the row's stage wires (wire `l` of the even or the odd levels), on
//! 22 tracks at the M4 pitch in the 4-row height ([`PLAN`]; 768 nm of it
//! the grid's). Each grid net has one M5 spine at the slice edge (phases
//! left, clamps right) over every bit row, with a V4 onto the net's track
//! in each row; its ideal source sits at the spine's top end.
//!
//! **Rows.** Bit row `b` is the cells of bit `b` at `y = b·h` (the cell
//! height `h`; VSS at both edges, so rows share their edge rails), its
//! lanes `b·22 … b·22 + 21` ([`Grid::track`]).
//!
//! **Pin drops.** Every port of every cell but the rails rises
//! M2 → V2 → M3 → V3 → M4 on one M3 column of its cell ([`Drop`], routed
//! by [`crate::grid_route`]): the V2 on one of the port's M2 segments (or
//! on a V2 the net already has), the M3 from there to its lane's track. A
//! stage wire's M4 runs between its drops.
//!
//! **Channels.** A signal net in several bit rows has an M5 trunk inside
//! the cells' width, a V4 onto its track in each of its rows
//! ([`crate::m5_channel`], #1086).
//!
//! **Irregular slices** (#1089, [`crate::dag_lanes`]): a grid net's M4
//! runs from its spine only to its farthest drop in each row (none in a
//! row it has no cell in), and stage wires share the rest of its track;
//! each stage wire's drops keep inside the x window planned for it in its
//! row ([`Grid::windows`]).
//!
//! **Straps.** The M1 rails run on past both ends of the cells, where an
//! M3 strap per rail net (VSS, VDD) joins all its rails, every row's,
//! through V1/M2/V2: one slice-wide VSS and one VDD.

use std::collections::BTreeMap;

use crate::m5_channel::Trunk;
use crate::rules::{Layer, Rules};
use crate::schematic::{VDD, VSS};
use crate::shapes::{Label, Rect};
use crate::slice::{LEVELS, signal};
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
/// odd levels; empty: a spare track), for the dual-band latch of
/// [`crate::stage_cell`] (#1079). One port fixes it: an upright latch's
/// `q0h` rises only to the 8 lowest tracks (its columns run under other
/// nets' bridges), so the odd levels' wire 0 is low and, the flipped
/// cells ([`flipped`]) being the upright one's mirror image, the even
/// levels' wire 0 high; the odd phases low, the clamps between, the even
/// phases high (#1003's order), no two wire lanes adjacent. A wire lane
/// serves levels `k` and `k + 2` end to end, so a cell's forward input
/// drops left of its reverse input ([`crate::place::place_dual`]).
pub const PLAN: [&str; 22] = [
    "w0o", "ph1", "w1e", "ph3", "ph5", "ph7", "w1o", "", "cl0", "cl1", "cl2", "cl3", "cl4", "cl5",
    "cl6", "w0e", "cl7", "", "ph0", "ph2", "ph4", "ph6",
];

/// Whether the cell of `level` is flipped upside down (its rails stay on
/// theirs: VSS at both edges and the middle).
pub fn flipped(level: usize) -> bool {
    level.is_multiple_of(2)
}

/// The lanes of [`PLAN`] for each of `rows` bit rows, row by row.
pub fn lanes(rows: usize) -> Vec<Lane> {
    (0..rows)
        .flat_map(|b| PLAN.iter().map(move |p| (b, p)))
        .map(|(b, p)| match p.strip_prefix('w') {
            Some(w) => {
                let (l, odd) = (u8::from(w.starts_with('1')), usize::from(w.ends_with('o')));
                let nets = (0..=LEVELS + 1)
                    .filter(|k| k % 2 == odd)
                    .map(|k| wire(&signal(b, k), l))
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

/// `x` of a cell placed at `(dx, dy)`, flipped upside down in a cell `h`
/// tall when `flip`.
pub fn place(x: &Rect, (dx, dy): (i64, i64), flip: bool, h: i64) -> Rect {
    let (y0, y1) = if flip {
        (h - x.y1, h - x.y0)
    } else {
        (x.y0, x.y1)
    };
    Rect::new(x.x0 + dx, y0 + dy, x.x1 + dx, y1 + dy)
}

/// One pin drop: its cell, net, M3 column x, the V2's y (on the port's M2
/// segment), whether that V2 is new, and its lane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drop {
    /// The cell (its stage's index in [`crate::slice::Slice::stages`]).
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
    /// Its lane's track centre.
    pub track: i64,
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
    /// The cell (bit row) height.
    pub row_h: i64,
    /// The M1 rails, every row's: (centre y, net).
    pub rails: Vec<(i64, &'static str)>,
    /// The M5 channels of the nets in several bit rows
    /// ([`crate::m5_channel`]).
    pub trunks: Vec<Trunk>,
    /// The drop windows of an irregular slice, by bit row and net (module
    /// notes); empty for a regular one, whose grid nets run the slice's
    /// width.
    pub windows: BTreeMap<(usize, String), Window>,
}

/// A stage wire's or grid net's drop window in one bit row of an
/// irregular slice ([`crate::dag_lanes`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    /// The x its drops keep within.
    pub drops: (i64, i64),
    /// Its M4, as drawn (a grid net's from its spine).
    pub m4: (i64, i64),
}

/// The track centre of lane `j` of a row, from the row's bottom.
pub fn track_y(r: &Rules, j: usize) -> i64 {
    r.m4_pitch / 2 + j as i64 * r.m4_pitch
}

/// How far an M4 runs past a V3 centre.
pub(crate) fn v3_reach(r: &Rules) -> i64 {
    r.v3_w / 2 + r.v3_m4_end
}

impl Drop {
    /// Its M3, V2 and V3.
    pub fn shapes(&self, r: &Rules) -> (Rect, Rect, Rect) {
        let yt = self.track;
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

impl Grid {
    /// The lane of `net` in bit row `row`.
    pub fn lane_of(&self, row: usize, net: &str) -> Result<usize, String> {
        (self.lanes_of(net).into_iter())
            .find(|j| j / PLAN.len() == row)
            .ok_or(format!("{net}: on no M4 lane of bit row {row}"))
    }

    /// Every lane of `net`, bottom to top (a grid net's: one per row).
    pub fn lanes_of(&self, net: &str) -> Vec<usize> {
        (0..self.lanes.len())
            .filter(|j| self.lanes[*j].nets.iter().any(|n| n == net))
            .collect()
    }

    /// The grid net of lane `j`, if it carries one (its first net).
    pub fn grid_net(&self, j: usize) -> Option<&str> {
        let l = &self.lanes[j];
        l.spine.and(l.nets.first().map(String::as_str))
    }

    /// Whether the grid nets run only as far as their drops (module
    /// notes).
    pub fn trimmed(&self) -> bool {
        !self.windows.is_empty()
    }

    /// The track centre of lane `j`.
    pub fn track(&self, r: &Rules, j: usize) -> i64 {
        (j / PLAN.len()) as i64 * self.row_h + track_y(r, j % PLAN.len())
    }

    /// The x of the spine of grid lane `j` (the same in every row: its
    /// place among the tracks of its side's grid nets in any row).
    pub fn spine_x(&self, r: &Rules, j: usize) -> Option<i64> {
        let side = self.lanes[j].spine?;
        let below = |t: usize| {
            (t..self.lanes.len())
                .step_by(PLAN.len())
                .any(|i| self.lanes[i].spine == Some(side))
        };
        let i = ((0..j % PLAN.len()).filter(|t| below(*t)).count() + 2) as i64;
        Some(match side {
            Spine::Left => -i * r.m5_pitch,
            Spine::Right => self.width + i * r.m5_pitch,
        })
    }

    /// The x-extent of the M4 of lane `j`'s net `net` (on an irregular
    /// slice its window's, where it has a drop).
    pub fn extent(&self, r: &Rules, j: usize, net: &str) -> Option<(i64, i64)> {
        let on = |d: &&Drop| d.lane == j && d.net == net;
        let xs = self.drops.iter().filter(on).map(|d| d.x);
        let reach = r.v4_w / 2 + r.v4_m4_end;
        let side = (self.lanes[j].spine, self.spine_x(r, j));
        let grid = self.grid_net(j) == Some(net);
        if self.trimmed() {
            let w = self.windows.get(&(j / PLAN.len(), net.to_string()))?;
            xs.clone().next()?;
            return Some(match side {
                (Some(Spine::Left), Some(s)) if grid => (s - reach, w.m4.1),
                (Some(Spine::Right), Some(s)) if grid => (w.m4.0, s + reach),
                _ => w.m4,
            });
        }
        if !grid {
            return self.span(r, j, net, None);
        }
        let (lo, hi) = (
            xs.clone().min().map_or(0, |x| x - v3_reach(r)),
            xs.max().map_or(self.width, |x| x + v3_reach(r)),
        );
        match side {
            (Some(Spine::Left), Some(s)) => Some((s - reach, hi.max(self.width))),
            (Some(Spine::Right), Some(s)) => Some((lo.min(0), s + reach)),
            _ => None,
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
        let (la, lb) = (g.drops[i].clone(), g.drops[k].clone());
        (g.drops[i].lane, g.drops[i].track) = (lb.lane, lb.track);
        (g.drops[k].lane, g.drops[k].track) = (la.lane, la.track);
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
            let y = self.track(r, j);
            for n in &lane.nets {
                let Some((x0, x1)) = self.extent(r, j, n) else {
                    continue;
                };
                out.push((l.m4, Rect::new(x0, y - r.m4_w / 2, x1, y + r.m4_w / 2)));
                match self.spine_x(r, j).filter(|_| self.grid_net(j) == Some(n)) {
                    Some(s) => {
                        out.push((l.v4, Rect::square(s, y, r.v4_w)));
                        if self.lanes_of(n).first() == Some(&j) {
                            let (w, h) = (r.m5_w / 2, self.height);
                            out.push((l.m5, Rect::new(s - w, 0, s + w, h)));
                            labels.push(label(l.m5_pin, s, h - r.m5_w, n));
                        }
                    }
                    None => labels.push(label(l.m4_pin, (x0 + x1) / 2, y, n)),
                }
            }
        }
        out.extend(self.trunk_shapes(r));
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
        let ls = lanes(1);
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
        // the port that rises only so far: the upright cells' `q0h` (the
        // odd levels' wire 0) on the 8 lowest tracks; the flipped cells'
        // (the even levels' wire 0) on the 8 highest
        for (k, n) in ls
            .iter()
            .enumerate()
            .flat_map(|(k, l)| l.nets.iter().map(move |n| (k, n)))
        {
            if n == "s3_0h" {
                assert!(k < 8, "{n}");
            }
            if n == "s4_0h" {
                assert!(k >= 14, "{n}");
            }
        }
        assert_eq!(r.dbu.nm(track_y(&r, 21) + r.m4_w / 2), 1044.0);
        assert_eq!(16.0 * r.dbu.nm(r.m4_pitch), 768.0);
    }

    /// Four bit rows: each row's lanes are the plan's with its own stage
    /// wires, a grid net has one lane per row on one spine x, and a row's
    /// tracks are the first row's a cell height up.
    #[test]
    fn rows_stack_the_plan() {
        let r = Rules::asap7();
        let h = 4 * r.row_height;
        let g = Grid {
            lanes: lanes(4),
            drops: Vec::new(),
            width: 0,
            height: 4 * h,
            row_h: h,
            rails: Vec::new(),
            trunks: Vec::new(),
            windows: BTreeMap::new(),
        };
        assert_eq!(g.lanes.len(), 4 * PLAN.len());
        let ph1 = g.lanes_of("ph1");
        assert_eq!(ph1.len(), 4);
        let xs: Vec<Option<i64>> = ph1.iter().map(|j| g.spine_x(&r, *j)).collect();
        assert!(xs.iter().all(|x| *x == xs[0] && x.is_some()));
        for (b, j) in ph1.iter().enumerate() {
            assert_eq!(g.lane_of(b, "ph1"), Ok(*j));
            assert_eq!(g.track(&r, *j), b as i64 * h + g.track(&r, ph1[0]));
        }
        assert_eq!(g.lanes_of(&wire(&signal(2, 4), 1)), [2 * PLAN.len() + 2]);
        assert!(g.lane_of(1, &wire(&signal(2, 4), 1)).is_err());
    }
}
