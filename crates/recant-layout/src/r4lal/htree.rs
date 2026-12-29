#![doc = "Balanced four-phase M5 H-tree with coplanar VSS shields and matched MIM ballast."]

use crate::r4lal::core::Trunk;
use crate::r4lal::tech::Tech;
use crate::rules::Layer;
use crate::shapes::Rect;

const PHASE_COLS: i64 = 6;
const SHIELDS: [i64; 5] = [-12, -6, 0, 6, 12];
const BRIDGE_ROWS: i64 = 16;
const BRANCH_START: i64 = 14;
const BALLAST_WIDTH: i64 = 1200;
const BALLAST_GAP_ROWS: i64 = 4;
const PLATE_MARGIN: i64 = 200;
pub(crate) const MIN_BALLAST_F: f64 = 122.0e-15;

const LENGTH_MARK: i64 = 20;

type Shapes = Vec<(Layer, Rect)>;

#[doc = "One drawn MIM ballast capacitor from clock `phase` to VSS under spine `spine`."]
#[derive(Clone, Copy, Debug)]
pub(crate) struct Plate {
    pub(crate) spine: usize,
    pub(crate) phase: usize,
    pub(crate) width: i64,
    pub(crate) height: i64,
}

#[doc = "Grid positions of the tree in core coordinates."]
#[derive(Clone, Debug)]
pub(crate) struct TreePlan {
    pub(crate) spines: [i64; 2],
    pub(crate) mid: i64,
    pub(crate) low: i64,
    pub(crate) high: i64,
}

fn offset(p: usize) -> i64 {
    PHASE_COLS * p as i64 - 9
}

impl TreePlan {
    pub(crate) const MIN_COLS: i64 = 66;

    pub(crate) fn new(cols: i64, trunks: &[Trunk]) -> Self {
        let low = trunks.iter().map(|t| t.row).min().unwrap_or(0);
        let high = trunks.iter().map(|t| t.row).max().unwrap_or(0);
        let span = (cols / 2).max(36);
        let left = (cols - span) / 2;
        let mid = (low + high) / 2;
        Self {
            spines: [left, left + span],
            mid,
            low: (low - 1).min(mid - BRIDGE_ROWS - 1),
            high: (high + 1).max(mid + BRIDGE_ROWS + 1),
        }
    }

    fn bridged(&self, row: i64) -> bool {
        (row - self.mid).abs() <= BRIDGE_ROWS
    }

    fn branches(&self) -> impl Iterator<Item = (usize, i64)> + '_ {
        self.spines
            .iter()
            .flat_map(|&s| (0..4).map(move |p| (p, s + offset(p))))
    }

    #[doc = "Fourth-metal grid nodes used by the crossunders and trunk taps."]
    pub(crate) fn m4_nodes(&self, trunks: &[Trunk]) -> Vec<(i64, i64)> {
        let mut out = Vec::new();
        for (p, c) in self.branches() {
            let bridge = self.mid - BRIDGE_ROWS..=self.mid + BRIDGE_ROWS;
            let taps = trunks.iter().filter(|t| t.phase == p).map(|t| t.row);
            for y in bridge.chain(taps) {
                out.extend((c - 1..=c + 1).map(|x| (x, y)));
            }
        }
        out
    }
}

pub(crate) struct Frame {
    pub(crate) dx: i64,
    pub(crate) dy: i64,
    pub(crate) ring_left: i64,
    pub(crate) ring_right: i64,
    pub(crate) ring_low: i64,
    pub(crate) ring_high: i64,
}

fn bar(t: &Tech, x: i64, y0: i64, y1: i64, half: i64) -> Rect {
    Rect::new(t.at(x) - half, t.at(y0), t.at(x) + half, t.at(y1))
}

fn flat_bar(t: &Tech, x0: i64, x1: i64, y: i64, half: i64) -> Rect {
    Rect::new(t.at(x0), t.at(y) - half, t.at(x1), t.at(y) + half)
}

fn stack(t: &Tech, l: usize, c: i64, rows: impl Iterator<Item = i64>, out: &mut Shapes) {
    for y in rows {
        out.extend((c - 1..=c + 1).map(|x| (t.via(l), t.via_rect(x, y))));
    }
}

#[doc = "Rows needed under the core for ballast plates holding `ballast_f` farads per phase."]
pub(crate) fn ballast_rows(t: &Tech, ballast_f: [f64; 4]) -> Result<i64, String> {
    let mut used = 0;
    for c in ballast_f {
        used += plate_size(t, c)?.1;
    }
    Ok((used / t.pitch) + 1 + 4 * 2 + BALLAST_GAP_ROWS + 3)
}

#[doc = "Narrowest plate `(width, height)` for half of one phase's ballast inside the largest allowed MIM side."]
fn plate_size(t: &Tech, ballast_f: f64) -> Result<(i64, i64), String> {
    let um2 = 0.5 * ballast_f * 1e15 / t.rules.mim_cap_ff_per_um2;
    let height = |width: i64| {
        let half = (um2 / t.rules.um(width) / t.rules.um(1) / 2.0).round();
        (2.0 * half) as i64
    };
    let sides = t.rules.mim_min_side..=t.rules.mim_max_side;
    (1..)
        .map(|k| k * BALLAST_WIDTH)
        .take_while(|w| sides.contains(w))
        .map(|w| (w, height(w)))
        .find(|(_, h)| sides.contains(h))
        .ok_or_else(|| {
            let [low, high] = [*sides.start(), *sides.end()].map(|s| t.rules.um(s));
            format!("no {um2:.1} um2 MIM ballast plate has both sides within {low}..{high} um")
        })
}

fn draw_ballast(
    t: &Tech,
    plan: &TreePlan,
    f: &Frame,
    ballast_f: [f64; 4],
    out: &mut Shapes,
) -> Result<([i64; 4], Vec<Plate>), String> {
    let y = &t.rules.layers;
    let half = t.rules.htree_m5_w / 2;
    let top = t.at(f.dy - BALLAST_GAP_ROWS);
    let mut ends = [0; 4];
    let mut plates = Vec::new();
    let mut limit = t.at(f.ring_left) + half;
    for (spine, s) in plan.spines.into_iter().enumerate() {
        let mut y1 = top;
        let (mut low_x, mut high_x) = (i64::MAX, i64::MIN);
        for (p, &c) in ballast_f.iter().enumerate() {
            let col = s + offset(p) + f.dx;
            let x1 = t.at(col) + half;
            let (w, h) = plate_size(t, c)?;
            let plate = Rect::new(x1 - w, y1 - h, x1, y1);
            out.push((y.fusetop, plate));
            let mark = PLATE_MARGIN / 2;
            let grown = Rect::new(
                plate.x0 - mark,
                plate.y0 - mark,
                plate.x1 + mark,
                plate.y1 + mark,
            );
            out.push((y.cap_mk, grown));
            let edge = Rect::new(plate.x0, plate.y0, plate.x1, plate.y0 + LENGTH_MARK);
            out.push((y.mim_l_mk, edge));
            plates.push(Plate {
                spine,
                phase: p,
                width: plate.w(),
                height: plate.h(),
            });
            let keep = t.via_half + t.rules.mim_via_enc;
            let fits = |r: &i64| t.at(*r) - keep >= plate.y0 && t.at(*r) + keep <= plate.y1;
            let lowest = plate.y0.div_euclid(t.pitch);
            let rows = (lowest..=plate.y1.div_euclid(t.pitch))
                .filter(fits)
                .step_by(2);
            out.extend(rows.map(|r| (y.v4, t.via_rect(col, r))));
            ends[p] = plate.y0;
            low_x = low_x.min(plate.x0);
            high_x = high_x.max(plate.x1);
            y1 = plate.y0 - 2 * t.pitch;
        }
        let ring = t.at(f.ring_low);
        let base = Rect::new(
            low_x - PLATE_MARGIN,
            ring - half,
            high_x + PLATE_MARGIN,
            top + PLATE_MARGIN,
        );
        if base.x0 < limit {
            return Err(format!(
                "MIM ballast under spine {spine} starts at {:.2} um, left of its limit {:.2} um",
                t.rules.um(base.x0),
                t.rules.um(limit)
            ));
        }
        limit = base.x1 + t.rules.mim_space;
        out.push((y.m4, base));
        let inner = t.rules.mim_via_enc + t.via_half;
        let cols = (0..)
            .map(|k| base.x0.div_euclid(t.pitch) + 1 + 2 * k)
            .take_while(|&c| t.at(c) + inner <= base.x1)
            .filter(|&c| t.at(c) - inner >= base.x0);
        out.extend(cols.map(|c| (y.v4, t.via_rect(c, f.ring_low))));
    }
    Ok((ends, plates))
}

#[doc = "Draw the four phase trees, their shields, the VSS ring, and the ballast plates."]
pub(crate) fn draw_tree(
    t: &Tech,
    plan: &TreePlan,
    trunks: &[Trunk],
    f: &Frame,
    ballast_f: [f64; 4],
) -> Result<(Shapes, Vec<Plate>), String> {
    let mut out = Shapes::new();
    let (m4, m5) = (t.metal(3), t.metal(4));
    let half = t.rules.htree_m5_w / 2;
    let shield = t.rules.htree_shield_w / 2;
    let wide = t.pitch + t.wire_half;
    let mid = plan.mid + f.dy;
    let (ends, plates) = draw_ballast(t, plan, f, ballast_f, &mut out)?;
    for p in 0..4 {
        let y = mid + offset(p);
        let [a, b] = plan.spines.map(|s| s + offset(p) + f.dx);
        let mut arm = flat_bar(t, a, b, y, half);
        (arm.x0, arm.x1) = (arm.x0 - half, arm.x1 + half);
        out.push((m5, arm));
    }
    for (p, c) in plan.branches() {
        let c = c + f.dx;
        let bridge = bar(t, c, mid - BRIDGE_ROWS, mid + BRIDGE_ROWS, wide);
        let ext = t.wire_half;
        out.push((
            m4,
            Rect::new(bridge.x0, bridge.y0 - ext, bridge.x1, bridge.y1 + ext),
        ));
        let arm = mid + offset(p);
        stack(t, 3, c, arm - 1..=arm + 1, &mut out);
        for (a, b) in [
            (mid + BRANCH_START, mid + BRIDGE_ROWS),
            (mid - BRIDGE_ROWS, mid - BRANCH_START),
        ] {
            stack(t, 3, c, a..=b, &mut out);
        }
        let inset = t.wire_half;
        let upper = Rect::new(
            t.at(c) - half,
            t.at(mid + BRANCH_START) - inset,
            t.at(c) + half,
            t.at(plan.high + f.dy) + inset,
        );
        let lower = Rect::new(
            t.at(c) - half,
            ends[p],
            t.at(c) + half,
            t.at(mid - BRANCH_START) + inset,
        );
        out.extend([(m5, upper), (m5, lower)]);
        for tap in trunks.iter().filter(|k| k.phase == p) {
            let y = tap.row + f.dy;
            stack(t, 2, c, y..=y, &mut out);
            if !plan.bridged(tap.row) {
                stack(t, 3, c, y..=y, &mut out);
                out.push((m4, t.wire((c - 1, y), (c + 1, y))));
            }
        }
    }
    for k in SHIELDS {
        out.push((m5, flat_bar(t, f.ring_left, f.ring_right, mid + k, shield)));
        for s in plan.spines {
            let x = s + k + f.dx;
            let up = (mid + SHIELDS[4], f.ring_high);
            let down = (plan.low + f.dy, mid + SHIELDS[0]);
            out.push((m5, bar(t, x, up.0, up.1, shield)));
            out.push((m5, bar(t, x, down.0, down.1, shield)));
        }
    }
    for x in [f.ring_left, f.ring_right] {
        out.push((m5, bar(t, x, f.ring_low, f.ring_high, half)));
    }
    for y in [f.ring_low, f.ring_high] {
        let r = flat_bar(t, f.ring_left, f.ring_right, y, half);
        out.push((m5, Rect::new(r.x0 - half, r.y0, r.x1 + half, r.y1)));
    }
    Ok((out, plates))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gf180_rules::Gf180Rules;

    #[test]
    fn ballast_plates_hold_their_capacitance_inside_the_side_limits() {
        let t = Tech::new(Gf180Rules::gf180mcu_5lm_9k()).unwrap();
        for k in 0..80 {
            let want = MIN_BALLAST_F + f64::from(k) * 100.0e-15;
            let (w, h) = plate_size(&t, want).unwrap();
            assert!(w.min(h) >= t.rules.mim_min_side && w.max(h) <= t.rules.mim_max_side);
            let got = 2e-15 * t.um2(w * h) * t.rules.mim_cap_ff_per_um2;
            assert!((got / want - 1.0).abs() < 2e-3, "{want:e} -> {got:e}");
        }
    }

    #[test]
    fn ballast_that_cannot_fit_is_a_geometry_error() {
        let t = Tech::new(Gf180Rules::gf180mcu_5lm_9k()).unwrap();
        for bad in [0.0, -1e-12, 1e-9, f64::INFINITY, f64::NAN] {
            let e = plate_size(&t, bad).unwrap_err();
            assert!(e.contains("both sides within"), "{bad}: {e}");
            assert_eq!(ballast_rows(&t, [MIN_BALLAST_F, bad, 0.0, 0.0]), Err(e));
        }
        let place = |spines, ballast_f| {
            let plan = TreePlan {
                spines,
                ..TreePlan::new(TreePlan::MIN_COLS, &[])
            };
            let dy = ballast_rows(&t, ballast_f).unwrap();
            let f = Frame {
                dx: 9,
                dy,
                ring_left: 2,
                ring_right: 80,
                ring_low: 2,
                ring_high: dy + 40,
            };
            draw_tree(&t, &plan, &[], &f, ballast_f).map(|(_, plates)| plates.len())
        };
        let (thin, wide) = ([2.0e-12; 4], [3.0e-12; 4]);
        let narrow = TreePlan::new(TreePlan::MIN_COLS, &[]).spines;
        assert_eq!(place(narrow, thin), Ok(8));
        let ring_inner = format!(
            "limit {:.2} um",
            t.rules.um(t.at(2) + t.rules.htree_m5_w / 2)
        );
        assert_eq!(ring_inner, "limit 2.65 um");
        let e = place(narrow, wide).unwrap_err();
        assert!(e.contains("spine 0") && e.contains(&ring_inner), "{e}");
        let under_ring = place([21, 81], wide).unwrap_err();
        assert!(
            under_ring.contains("spine 0")
                && under_ring.contains("starts at 2.19 um")
                && under_ring.contains(&ring_inner),
            "{under_ring}"
        );
        assert_eq!(place([22, 82], wide), Ok(8));
        assert_eq!(place([100, 160], wide), Ok(8));
        let e = place([100, 136], wide).unwrap_err();
        assert!(e.contains("spine 1"), "{e}");
    }
}
