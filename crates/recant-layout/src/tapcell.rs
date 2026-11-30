//! The slice's tap column (issue #1009): the substrate and well taps the
//! ORFS deck's latch-up rule `ACTIVE.LUP.1` asks for within 30 µm of every
//! device, drawn from the rules as `TAPCELL_ASAP7_75t_SRAM` draws one row,
//! two gate pitches wide, beside a placed cell's rows.
//!
//! **Taps.** Each rail gets a tap active on either side of it inside the
//! cell's height, on fins `tap_fin … tap_fin + tap_fins − 1` counted from
//! the rail: P+ on a VSS rail (PSELECT, outside the well), N+ on a VDD rail
//! (NSELECT, inside the well). The well is the cell's own, so it joins
//! theirs; the selects are theirs swapped. The active sits between two
//! dummy gates at `gate_active_space` from each (GATE.ACTIVE.S.4); its
//! LISD reaches the rail's V0, as a cell's rail tie does.
//!
//! **Gates.** The two gate stripes run the cell's height, cut at every
//! rail and half way between rails (where the selects meet): no gate
//! crosses an active, so the column holds no device, and its taps are
//! rail shapes to LVS.

use recant_spice::asap7::Flavor;

use crate::draw;
use crate::rules::{Layer, Rules};
use crate::shapes::Rect;
use crate::template::Template;

/// The column's width: two gate pitches.
pub fn width(r: &Rules) -> i64 {
    2 * r.cpp
}

/// One tap: its rail (centre y, net) and its active.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tap {
    /// The rail's centre y.
    pub rail: i64,
    /// The rail's net.
    pub net: &'static str,
    /// The active.
    pub active: Rect,
}

/// The taps of a column at `(x0, y0)` beside cells of template `t`.
pub fn taps(r: &Rules, t: &Template, x0: i64, y0: i64) -> Vec<Tap> {
    let (a0, a1) = (
        r.active_span(r.tap_fin).0,
        r.active_span(r.tap_fin + r.tap_fins - 1).1,
    );
    let xc = x0 + r.cpp;
    let hw = r.cpp / 2 - r.gate_w / 2 - r.gate_active_space;
    let mut out = Vec::new();
    for (y, net) in t.rails() {
        for (lo, hi) in [(y - a1, y - a0), (y + a0, y + a1)] {
            if lo >= 0 && hi <= t.height() {
                out.push(Tap {
                    rail: y0 + y,
                    net,
                    active: Rect::new(xc - hw, y0 + lo, xc + hw, y0 + hi),
                });
            }
        }
    }
    out
}

/// The column's shapes at `(x0, y0)` beside cells of template `t` and
/// `flavor` (module notes).
pub fn column(r: &Rules, t: &Template, flavor: Flavor, x0: i64, y0: i64) -> Vec<(Layer, Rect)> {
    let l = &r.layers;
    let (x1, h) = (x0 + width(r), t.height());
    let band = |lo: i64, hi: i64| Rect::new(x0, y0 + lo, x1, y0 + hi);
    let mut out = Vec::new();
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
    let mut y = r.fin_y0;
    while y + r.fin_w <= h {
        out.push((l.fin, band(y, y + r.fin_w)));
        y += r.fin_pitch;
    }
    for c in 0..2 {
        let x = x0 + r.cpp / 2 + c * r.cpp;
        out.push((
            l.gate,
            Rect::new(x - r.gate_w / 2, y0, x + r.gate_w / 2, y0 + h),
        ));
    }
    let rails = t.rails();
    let mids = rails.windows(2).map(|w| (w[0].0 + w[1].0) / 2);
    for y in rails.iter().map(|x| x.0).chain(mids) {
        out.push((l.gcut, band(y - r.gcut_rail, y + r.gcut_rail)));
    }
    let xc = x0 + r.cpp;
    let reach = t.tie_reach();
    let mut vias: Vec<i64> = Vec::new();
    for tap in taps(r, t, x0, y0) {
        let a = tap.active;
        let (ly0, ly1) = (a.y0.min(tap.rail - reach), a.y1.max(tap.rail + reach));
        out.push((l.active, a));
        out.push((
            l.lisd,
            Rect::new(xc - r.lisd_w / 2, ly0, xc + r.lisd_w / 2, ly1),
        ));
        out.push((
            l.sdt,
            Rect::new(xc - r.lisd_w / 2, a.y0, xc + r.lisd_w / 2, a.y1),
        ));
        if !vias.contains(&tap.rail) {
            vias.push(tap.rail);
            out.push((l.v0, Rect::square(xc, tap.rail, r.v0_w)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schematic::{VDD, VSS};

    /// The 4-row placed cell's column: a tap on each side of every inner
    /// rail and inside the edges, the official cell's actives (3 fins,
    /// 16 nm wide, 27 nm from the rail, 9 nm from both dummy gates), each
    /// N+ tap inside the well and every P+ tap outside it, and one V0 per
    /// rail.
    #[test]
    fn column_draws_the_official_taps() {
        let r = Rules::asap7();
        let t = Template::placed(&r, 4);
        let nm = |v: i64| r.dbu.nm(v);
        let taps = taps(&r, &t, -width(&r), 0);
        assert_eq!(taps.len(), 8);
        assert_eq!(nm(width(&r)), 108.0);
        let first = &taps[0];
        assert_eq!((first.net, nm(first.rail)), (VSS, 0.0));
        let a = first.active;
        assert_eq!(
            [a.x0, a.y0, a.x1, a.y1].map(nm),
            [-62.0, 27.0, -46.0, 108.0]
        );
        let shapes = column(&r, &t, Flavor::Sram, -width(&r), 0);
        let on = |layer: Layer| -> Vec<Rect> {
            shapes
                .iter()
                .filter(|(l, _)| *l == layer)
                .map(|(_, x)| *x)
                .collect()
        };
        let l = &r.layers;
        let inside = |x: &Rect, ys: &[Rect]| ys.iter().any(|w| w.y0 <= x.y0 && x.y1 <= w.y1);
        for tap in &taps {
            assert_eq!(
                inside(&tap.active, &on(l.nwell)),
                (tap.net == VDD),
                "{tap:?}"
            );
            let sel = if tap.net == VDD { l.nselect } else { l.pselect };
            assert!(inside(&tap.active, &on(sel)), "{tap:?}");
            for g in on(l.gate) {
                let gap = (tap.active.x0 - g.x1).max(g.x0 - tap.active.x1);
                assert!(gap >= r.gate_active_space, "{tap:?}");
            }
        }
        assert_eq!(on(l.v0).len(), t.rails().len());
        assert_eq!(on(l.sram).len(), 1);
    }
}
