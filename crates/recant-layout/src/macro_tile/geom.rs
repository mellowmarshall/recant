//! Tapcell, filler, and translation geometry helpers for multi-row macro tiles.

use std::collections::BTreeSet;

use recant_spice::asap7::Flavor;

use super::TAP_COLUMN_CPPS;
use crate::drc_budget::is_power_rail;
use crate::rules::{Layer, Rules};
use crate::shapes::{Layout, Rect};
use crate::template::Template;
use crate::{draw, filler};

pub(super) fn translate_rect(rect: &Rect, dx: i64, dy: i64) -> Rect {
    Rect::new(rect.x0 + dx, rect.y0 + dy, rect.x1 + dx, rect.y1 + dy)
}

pub(super) fn emit_tap_column(
    r: &Rules,
    t: &Template,
    flavor: Flavor,
    x0: i64,
    y0: i64,
    seen_tap_v0: &mut BTreeSet<(i64, i64)>,
    out: &mut Vec<(Layer, Rect)>,
) {
    let l = &r.layers;
    let w = TAP_COLUMN_CPPS * r.cpp;
    let (x1, h) = (x0 + w, t.height());
    let band = |lo: i64, hi: i64| Rect::new(x0, y0 + lo, x1, y0 + hi);
    let mut lo = 0;
    for (p0, p1) in t.p_spans() {
        out.push((l.pselect, band(lo, p0)));
        out.push((l.nselect, band(p0, p1)));
        out.push((l.nwell, band(p0, p1)));
        lo = p1;
    }
    if lo < h {
        out.push((l.pselect, band(lo, h)));
    }
    if let Some(v) = draw::vt(l, flavor) {
        out.push((v, band(0, h)));
    }
    for c in [0_i64, TAP_COLUMN_CPPS - 1] {
        let xg = x0 + r.cpp / 2 + c * r.cpp;
        out.push((
            l.gate,
            Rect::new(xg - r.gate_w / 2, y0, xg + r.gate_w / 2, y0 + h),
        ));
    }
    let rails = t.rails();
    let mids = rails.windows(2).map(|pair| (pair[0].0 + pair[1].0) / 2);
    for ry in rails.iter().map(|x| x.0).chain(mids) {
        out.push((l.gcut, band(ry - r.gcut_rail, ry + r.gcut_rail)));
    }
    let xc = x0 + (TAP_COLUMN_CPPS * r.cpp) / 2;
    let active_w = (r.fin_w + 2 * r.active_fin_ext).max(r.lisd_w + 4);
    let half_w = active_w / 2;
    let (a0, a1) = (
        r.active_span(r.tap_fin).0,
        r.active_span(r.tap_fin + r.tap_fins - 1).1,
    );
    let reach = t.tie_reach();
    for (ry, _) in &rails {
        let rail_abs = y0 + ry;
        let mut active_lo: Option<i64> = None;
        let mut active_hi: Option<i64> = None;
        for (alo, ahi) in [(ry - a1, ry - a0), (ry + a0, ry + a1)] {
            if alo >= 0 && ahi <= h {
                let act = Rect::new(xc - half_w, y0 + alo, xc + half_w, y0 + ahi);
                out.push((l.active, act));
                out.push((
                    l.sdt,
                    Rect::new(xc - r.lisd_w / 2, act.y0, xc + r.lisd_w / 2, act.y1),
                ));
                active_lo = Some(active_lo.map_or(act.y0, |prev| prev.min(act.y0)));
                active_hi = Some(active_hi.map_or(act.y1, |prev| prev.max(act.y1)));
            }
        }
        if let (Some(alo), Some(ahi)) = (active_lo, active_hi) {
            let ly0 = alo.min(rail_abs - reach);
            let ly1 = ahi.max(rail_abs + reach);
            out.push((
                l.lisd,
                Rect::new(xc - r.lisd_w / 2, ly0, xc + r.lisd_w / 2, ly1),
            ));
            if seen_tap_v0.insert((xc, rail_abs)) {
                out.push((l.v0, Rect::square(xc, rail_abs, r.v0_w)));
            }
        }
    }
}

pub(super) fn emit_filler_strip(
    r: &Rules,
    t: &Template,
    flavor: Flavor,
    x0: i64,
    y0: i64,
    width: i64,
    out: &mut Vec<(Layer, Rect)>,
) {
    if width <= 0 {
        return;
    }
    let l = &r.layers;
    let fake_layout = Layout {
        width,
        height: t.height(),
        ..Layout::default()
    };
    for (layer, rect) in filler::shapes(r, t, flavor, width) {
        if layer == l.boundary || layer == l.fin {
            continue;
        }
        if layer == l.m1 && is_power_rail(&fake_layout, &rect) {
            continue;
        }
        out.push((layer, translate_rect(&rect, x0, y0)));
    }
}
