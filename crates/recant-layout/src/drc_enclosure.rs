#![doc = "Pure-Rust via-enclosure and cell-bounds DRC checks backing [`crate::drc_checks`]."]

use crate::drc_budget::{DrcViolation, DrcViolationKind};
use crate::rules::Rules;
use crate::shapes::{Layout, Rect};

fn push_v(out: &mut Vec<DrcViolation>, kind: DrcViolationKind, rule: &str, detail: String) {
    out.push(DrcViolation {
        kind,
        rule: rule.to_string(),
        detail,
    });
}

fn contains(outer: &Rect, inner: &Rect) -> bool {
    outer.x0 <= inner.x0 && outer.x1 >= inner.x1 && outer.y0 <= inner.y0 && outer.y1 >= inner.y1
}

fn enc_xy(outer: &Rect, inner: &Rect) -> (i64, i64) {
    let ex = (inner.x0 - outer.x0).min(outer.x1 - inner.x1);
    let ey = (inner.y0 - outer.y0).min(outer.y1 - inner.y1);
    (ex, ey)
}

fn has_endcap(metals: &[&Rect], via: &Rect, endcap: i64) -> bool {
    metals.iter().any(|m| {
        if !contains(m, via) {
            return false;
        }
        let (ex, ey) = enc_xy(m, via);
        ex >= endcap || ey >= endcap
    })
}

pub(crate) fn check_via_enclosures(layout: &Layout, r: &Rules, out: &mut Vec<DrcViolation>) {
    let l = &r.layers;
    let m1s: Vec<&Rect> = layout.on(l.m1).collect();
    let m2s: Vec<&Rect> = layout.on(l.m2).collect();
    let m3s: Vec<&Rect> = layout.on(l.m3).collect();
    let lisds: Vec<&Rect> = layout.on(l.lisd).collect();
    let ligs: Vec<&Rect> = layout.on(l.lig).collect();

    for v0 in layout.on(l.v0) {
        if !has_endcap(&m1s, v0, r.v0_m1_end) {
            push_v(
                out,
                DrcViolationKind::MinEnclosure,
                "V0.M1.EN.1",
                format!(
                    "V0 {v0:?} lacks enclosing M1 with {} du end-cap",
                    r.v0_m1_end
                ),
            );
        }
        let on_lisd = lisds.iter().any(|s| {
            if !contains(s, v0) {
                return false;
            }
            let (ex, ey) = enc_xy(s, v0);
            ex >= r.v0_lisd_enc && ey >= r.v0_lisd_enc
        });
        let on_lig = ligs.iter().any(|g| {
            g.x0 <= v0.x0
                && g.x1 >= v0.x1
                && g.y0 <= v0.y0 + r.lig_v0_inset
                && g.y1 >= v0.y1 - r.lig_v0_inset
        });
        if !on_lisd && !on_lig {
            push_v(
                out,
                DrcViolationKind::MinEnclosure,
                "V0.LISD.EN.2",
                format!("V0 {v0:?} lacks legal LISD or LIG enclosure"),
            );
        }
    }

    for v1 in layout.on(l.v1) {
        let m1_ok = m1s.iter().any(|m| {
            if !contains(m, v1) {
                return false;
            }
            let (l_x, r_x) = (v1.x0 - m.x0, m.x1 - v1.x1);
            let (b_y, t_y) = (v1.y0 - m.y0, m.y1 - v1.y1);
            let y_ok = b_y.min(t_y) >= r.v1_m1_end_short && b_y.max(t_y) >= r.v1_m1_end;
            let x_ok = l_x.min(r_x) >= r.v1_m1_end_short && l_x.max(r_x) >= r.v1_m1_end;
            x_ok || y_ok
        });
        if !m1_ok {
            push_v(
                out,
                DrcViolationKind::MinEnclosure,
                "V1.M1.EN.1",
                format!("V1 {v1:?} lacks legal M1 enclosure"),
            );
        }
        if !has_endcap(&m2s, v1, r.v1_m2_end) {
            push_v(
                out,
                DrcViolationKind::MinEnclosure,
                "V1.M2.EN.2",
                format!(
                    "V1 {v1:?} lacks enclosing M2 with {} du end-cap",
                    r.v1_m2_end
                ),
            );
        }
    }

    for v2 in layout.on(l.v2) {
        if !has_endcap(&m2s, v2, r.v2_m2_end) {
            push_v(
                out,
                DrcViolationKind::MinEnclosure,
                "V2.M2.EN.1",
                format!(
                    "V2 {v2:?} lacks enclosing M2 with {} du end-cap",
                    r.v2_m2_end
                ),
            );
        }
        if !has_endcap(&m3s, v2, r.v2_m3_end) {
            push_v(
                out,
                DrcViolationKind::MinEnclosure,
                "V2.M3.EN.2",
                format!(
                    "V2 {v2:?} lacks enclosing M3 with {} du end-cap",
                    r.v2_m3_end
                ),
            );
        }
    }
}

pub(crate) fn check_bounds(layout: &Layout, r: &Rules, out: &mut Vec<DrcViolation>) {
    if layout.width <= 0 || layout.height <= 0 {
        push_v(
            out,
            DrcViolationKind::OutOfBounds,
            "CELL.BOUNDS.SIZE",
            format!(
                "non-positive cell dimensions {}x{}",
                layout.width, layout.height
            ),
        );
        return;
    }
    let l = &r.layers;
    for &(layer, rect) in &layout.rects {
        if rect.x0 < 0 || rect.x1 > layout.width {
            push_v(
                out,
                DrcViolationKind::OutOfBounds,
                "CELL.BOUNDS.X",
                format!(
                    "layer {:?} rect {rect:?} exceeds cell x-span [0, {}]",
                    layer, layout.width
                ),
            );
        }
        let interior_y = layer == l.m2
            || layer == l.m3
            || layer == l.v1
            || layer == l.v2
            || layer == l.lig
            || layer == l.active
            || layer == l.fin
            || layer == l.gate;
        if interior_y && (rect.y0 < 0 || rect.y1 > layout.height) {
            push_v(
                out,
                DrcViolationKind::OutOfBounds,
                "CELL.BOUNDS.Y",
                format!(
                    "layer {:?} rect {rect:?} exceeds cell y-span [0, {}]",
                    layer, layout.height
                ),
            );
        }
    }
}
