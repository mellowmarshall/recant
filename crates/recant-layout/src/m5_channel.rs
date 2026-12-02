//! The vertical M5 signal channels of a slice (issue #1086, #39 slice 8):
//! a signal net in several bit rows (the select one mux a row reads, as
//! the broadcast-select kernel's; the wire from a stage to the stage of
//! another row that reads it, as the rotated Toffoli's AND outputs) is
//! one net through one M5 trunk.
//!
//! - **Lanes.** The net has an M4 lane of its own in each of its rows
//!   ([`crate::lane_plan`]): no other wire on that track runs into its
//!   way when its M4 runs on to the trunk.
//! - **Trunk.** One vertical M5 bar at `x` inside the cells' width (the
//!   clock spines stand outside it, [`Grid::spine_x`]), on the M5 pitch:
//!   the pitch point nearest the middle of the net's M4 runs (the median
//!   of their ends, so where the runs overlap no M4 is added), at least two
//!   M5 pitches from every other trunk, which keeps their V4s apart at any
//!   height (V4.S.1-2-3, 33 nm) and their bars (M5.S.1) ([`plan`]: the
//!   nets by name, each the nearest free point).
//! - **Shapes.** A V4 on the net's track in each of its rows, as wide as
//!   the M5 (V4.M5.AUX.2), the M4 there run on past it by `v4_m4_end`
//!   (V4.M4.EN.1, [`Grid::span`], so the router keeps its neighbours'
//!   M4 rules against the whole run); and the bar from the lowest V4 to
//!   the highest, its ends on the 24 nm grid (M5.AUX.1) ([`Grid::trunk_y`]).
//!   The net's M4 labels name it in every row; LVS joins the rows through
//!   the trunk alone.
//! - **RC.** The trunk's M5 and V4s are part of the net's wire
//!   ([`crate::ladder::wire_rc`]): its C in the post-layout deck and the
//!   lumped prediction, its R in the net's.

use std::collections::BTreeSet;

use crate::grid::{Grid, PLAN};
use crate::rules::{Layer, Rules};
use crate::shapes::Rect;

/// A net's M5 channel: its trunk's x.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trunk {
    /// The net.
    pub net: String,
    /// The trunk's centre x.
    pub x: i64,
}

/// The signal nets of `g` on lanes of several bit rows, by name.
pub fn cross_nets(g: &Grid) -> Vec<String> {
    let row = |j: usize| j / PLAN.len();
    let mut out = BTreeSet::new();
    for (j, l) in g.lanes.iter().enumerate() {
        for n in l.nets.iter().filter(|n| g.grid_net(j) != Some(n.as_str())) {
            let rows: BTreeSet<usize> = g.lanes_of(n).into_iter().map(row).collect();
            if rows.len() > 1 {
                out.insert(n.clone());
            }
        }
    }
    out.into_iter().collect()
}

/// The trunks of the nets of `g` in several bit rows, from its drops
/// (module notes).
pub fn plan(r: &Rules, g: &Grid) -> Result<Vec<Trunk>, String> {
    let p = r.m5_pitch;
    let mut out: Vec<Trunk> = Vec::new();
    for net in cross_nets(g) {
        let mut ends = Vec::new();
        for j in g.lanes_of(&net) {
            let (lo, hi) = (g.span(r, j, &net, None))
                .ok_or(format!("{net}: no drop in bit row {}", j / PLAN.len()))?;
            ends.extend([lo, hi]);
        }
        ends.sort();
        let mid = (ends[ends.len() / 2 - 1] + ends[ends.len() / 2]) / 2;
        let x0 = (mid + p / 2).div_euclid(p) * p;
        let free = |x: i64| {
            (2 * p..=g.width - 2 * p).contains(&x) && out.iter().all(|t| (t.x - x).abs() >= 2 * p)
        };
        let x = (0..=g.width / p)
            .flat_map(|k| [x0 + k * p, x0 - k * p])
            .find(|x| free(*x))
            .ok_or(format!(
                "{net}: no free M5 track in {} nm",
                r.dbu.nm(g.width)
            ))?;
        out.push(Trunk { net, x });
    }
    Ok(out)
}

impl Grid {
    /// The x of `net`'s trunk, if it has one.
    pub fn trunk(&self, net: &str) -> Option<i64> {
        self.trunks.iter().find(|t| t.net == net).map(|t| t.x)
    }

    /// The y extent of `net`'s trunk: its lowest V4 to its highest, the
    /// ends on the 24 nm grid.
    pub fn trunk_y(&self, r: &Rules, net: &str) -> Option<(i64, i64)> {
        self.trunk(net)?;
        let ys: Vec<i64> = (self.lanes_of(net).into_iter())
            .map(|j| self.track(r, j))
            .collect();
        let step = r.du(24.0);
        let lo = (ys.iter().min()? - r.v4_w / 2).div_euclid(step) * step;
        let hi = -((-(ys.iter().max()? + r.v4_w / 2)).div_euclid(step) * step);
        Some((lo, hi))
    }

    /// The trunks' M5 bars and V4s.
    pub fn trunk_shapes(&self, r: &Rules) -> Vec<(Layer, Rect)> {
        let l = &r.layers;
        let mut out = Vec::new();
        for t in &self.trunks {
            let Some((y0, y1)) = self.trunk_y(r, &t.net) else {
                continue;
            };
            out.push((l.m5, Rect::new(t.x - r.m5_w / 2, y0, t.x + r.m5_w / 2, y1)));
            for j in self.lanes_of(&t.net) {
                out.push((l.v4, Rect::square(t.x, self.track(r, j), r.v4_w)));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::{Drop, Lane};

    /// A grid of 4 bit rows with `net` on lane `j` of each row in `rows`,
    /// one drop at `x[i]` in row `rows[i]`, `width` wide.
    fn grid(r: &Rules, nets: &[(&str, usize, &[usize], &[i64])], width: i64) -> Grid {
        let h = 4 * r.row_height;
        let mut g = Grid {
            lanes: (0..4 * PLAN.len())
                .map(|_| Lane {
                    nets: Vec::new(),
                    spine: None,
                })
                .collect(),
            drops: Vec::new(),
            width,
            height: 4 * h,
            row_h: h,
            rails: Vec::new(),
            trunks: Vec::new(),
            windows: Default::default(),
        };
        for (net, j, rows, xs) in nets {
            for (b, x) in rows.iter().zip(*xs) {
                let lane = b * PLAN.len() + j;
                g.lanes[lane].nets.push(net.to_string());
                g.drops.push(Drop {
                    cell: *b,
                    net: net.to_string(),
                    x: *x,
                    y: 0,
                    new_v2: true,
                    lane,
                    track: g.track(r, lane),
                });
            }
        }
        g
    }

    /// Nets in one bit row have no channel; a net in two rows whose M4
    /// runs do not overlap gets its trunk between them on the M5 pitch, a
    /// broadcast net in four rows inside their overlap; trunks keep two
    /// pitches apart; each row's M4 runs on past its V4 by `v4_m4_end`,
    /// and the bar's ends sit on the 24 nm grid around the lowest and the
    /// highest V4.
    #[test]
    fn trunks_join_the_rows_of_a_net() {
        let r = Rules::asap7();
        let um = |x: f64| r.du(x * 1000.0);
        let s: &[usize] = &[0, 1, 2, 3];
        let xs = [um(2.0), um(2.05), um(1.95), um(2.0)];
        let mut g = grid(
            &r,
            &[
                ("own_0h", 1, &[0], &[um(1.0)]),
                ("g_0h", 3, &[3, 0], &[um(0.5), um(3.0)]),
                ("s_0h", 5, s, &xs),
                ("s_1h", 7, s, &xs),
            ],
            um(5.0),
        );
        assert_eq!(cross_nets(&g), ["g_0h", "s_0h", "s_1h"]);
        let t = plan(&r, &g).expect("plan");
        let p = r.m5_pitch;
        assert!(t.iter().all(|t| t.x % p == 0));
        assert!((um(0.5)..um(3.0)).contains(&t[0].x), "{t:?}");
        assert!((um(1.95)..=um(2.05)).contains(&t[1].x), "{t:?}");
        assert!((t[2].x - t[1].x).abs() >= 2 * p);
        g.trunks = t;
        let v4 = r.v4_w / 2 + r.v4_m4_end;
        for j in g.lanes_of("g_0h") {
            let (lo, hi) = g.extent(&r, j, "g_0h").expect("m4");
            assert!(lo <= g.trunks[0].x - v4 && g.trunks[0].x + v4 <= hi, "{j}");
        }
        let (y0, y1) = g.trunk_y(&r, "g_0h").expect("trunk");
        let (lo, hi) = (g.track(&r, 3), g.track(&r, 3 * PLAN.len() + 3));
        assert_eq!((y0 % r.du(24.0), y1 % r.du(24.0)), (0, 0));
        assert!(y0 <= lo - r.v4_w / 2 && hi + r.v4_w / 2 <= y1);
        assert!(y0 > lo - r.v4_w / 2 - r.du(24.0));
        let shapes = g.trunk_shapes(&r);
        let count = |l: Layer| shapes.iter().filter(|s| s.0 == l).count();
        assert_eq!((count(r.layers.m5), count(r.layers.v4)), (3, 2 + 4 + 4));
        let narrow = grid(&r, &[("g_0h", 3, &[3, 0], &[0, 0])], 3 * p);
        assert!(plan(&r, &narrow).unwrap_err().contains("no free M5 track"));
    }
}
