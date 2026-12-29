#![doc = "Polygon design-rule checks for GF180MCU metals, vias, spacing, width, and area."]

use std::collections::BTreeMap;

use crate::drc_budget::{DrcViolation, DrcViolationKind as Kind};
use crate::r4lal::drc_device::check_devices;
use crate::r4lal::drc_mim::check_mim;
use crate::r4lal::extract::layer_rects;
use crate::r4lal::gds_in::GdsStruct;
use crate::r4lal::region::{
    RectIndex, UnionFind, area, covers, grow, join_touching, overlaps, slabs, transpose,
};
use crate::r4lal::tech::{
    FUSETOP_SPACE_NM, IMPLANT_MIN_NM, MIN_COMP_AREA_UM2, MIN_METAL_AREA_UM2, NWELL_SPACE_NM,
    NWELL_WIDTH_NM, Tech,
};
use crate::shapes::Rect;

const MIN_TOP_METAL_AREA_UM2: f64 = 0.5625;
const MIN_IMPLANT_AREA_UM2: f64 = 0.35;

#[derive(Default)]
pub(crate) struct Findings(pub(crate) Vec<DrcViolation>);

impl Findings {
    pub(crate) fn add(&mut self, kind: Kind, rule: &str, detail: String) {
        self.0.push(DrcViolation {
            kind,
            rule: format!("GF180.{rule}"),
            detail,
        });
    }
}

fn runs_check(rects: &[Rect], width: i64, space: i64, rule: &str, axis: &str, out: &mut Findings) {
    for s in slabs(rects) {
        for r in &s.runs {
            if r.1 - r.0 < width {
                let d = format!("{axis} width {} < {width} at {r:?} y {}", r.1 - r.0, s.y0);
                out.add(Kind::MinWidth, rule, d);
            }
        }
        for w in s.runs.windows(2) {
            if w[1].0 - w[0].1 < space {
                let gap = w[1].0 - w[0].1;
                let d = format!("{axis} space {gap} < {space} at {} y {}", w[0].1, s.y0);
                out.add(Kind::MinSpacing, rule, d);
            }
        }
    }
}

fn gap_box(a: &Rect, b: &Rect) -> Option<(Rect, i64, i64)> {
    let gx = (b.x0 - a.x1).max(a.x0 - b.x1);
    let gy = (b.y0 - a.y1).max(a.y0 - b.y1);
    (gx >= 0 && gy >= 0 && gx + gy > 0).then(|| {
        let x = if b.x0 >= a.x1 {
            (a.x1, b.x0)
        } else {
            (b.x1, a.x0)
        };
        let y = if b.y0 >= a.y1 {
            (a.y1, b.y0)
        } else {
            (b.y1, a.y0)
        };
        (Rect::new(x.0, y.0, x.1, y.1), gx, gy)
    })
}

pub(crate) fn corner_check(rects: &[Rect], space: i64, rule: &str, out: &mut Findings) {
    let ix = RectIndex::new(rects);
    for (i, a) in rects.iter().enumerate() {
        let reach = grow(a, space);
        let near = ix.near(&reach);
        for &j in near.iter().filter(|&&j| j > i) {
            let Some((gap, gx, gy)) = gap_box(a, &rects[j]) else {
                continue;
            };
            let blocked = || near.iter().any(|&k| k != j && overlaps(&rects[k], &gap));
            if gx > 0 && gy > 0 && gx * gx + gy * gy < space * space && !blocked() {
                let d = format!("corner space ({gx},{gy}) < {space} at {a:?}");
                out.add(Kind::MinSpacing, rule, d);
            }
        }
    }
}

fn area_check(rects: &[Rect], min_um2: f64, t: &Tech, rule: &str, out: &mut Findings) {
    let mut uf = UnionFind::new(rects.len());
    join_touching(rects, 0, &mut uf);
    let mut groups: BTreeMap<usize, Vec<Rect>> = BTreeMap::new();
    for (i, r) in rects.iter().enumerate() {
        groups.entry(uf.find(i)).or_default().push(*r);
    }
    for g in groups.values() {
        let largest = g.iter().map(|r| t.um2(r.w() * r.h())).fold(0.0, f64::max);
        if largest < min_um2 - 1e-9 && t.um2(area(g)) < min_um2 - 1e-9 {
            let d = format!("area {:.4} < {min_um2} um2 at {:?}", t.um2(area(g)), g[0]);
            out.add(Kind::MinWidth, rule, d);
        }
    }
}

pub(crate) fn cuts_check(
    cuts: &[Rect],
    size: i64,
    space: i64,
    enclosing: &[(&[Rect], i64)],
    rule: &str,
    out: &mut Findings,
) {
    let ix = RectIndex::new(cuts);
    let around: Vec<(RectIndex, i64)> = enclosing
        .iter()
        .map(|(r, e)| (RectIndex::new(r), *e))
        .collect();
    for (i, c) in cuts.iter().enumerate() {
        if c.w() != size || c.h() != size {
            out.add(Kind::MinWidth, rule, format!("cut {c:?} is not {size} du"));
        }
        for j in ix.near(&grow(c, space - 1)) {
            if j > i {
                let near = format!("cut space < {space} at {c:?}");
                out.add(Kind::MinSpacing, rule, near);
            }
        }
        for (metal, enc) in &around {
            let need = grow(c, *enc);
            if !covers(&metal.rects_near(&need), &need) {
                let d = format!("cut {c:?} not enclosed by {enc} du");
                out.add(Kind::MinEnclosure, rule, d);
            }
        }
    }
}

struct LayerRule {
    rects: Vec<Rect>,
    width: i64,
    space: i64,
    area_um2: f64,
    name: &'static str,
}

fn layer_rules(t: &Tech, flat: &GdsStruct) -> Vec<LayerRule> {
    let r = &t.rules;
    let y = &r.layers;
    let rule = |layer, width, space, area_um2, name| LayerRule {
        rects: layer_rects(flat, layer),
        width,
        space,
        area_um2,
        name,
    };
    let implant = t.nm(IMPLANT_MIN_NM);
    let metal = MIN_METAL_AREA_UM2;
    let (nw_w, nw_s) = (t.nm(NWELL_WIDTH_NM), t.nm(NWELL_SPACE_NM));
    vec![
        rule(y.nwell, nw_w, nw_s, 0.0, "NW"),
        rule(y.comp, r.comp_w, r.comp_space, MIN_COMP_AREA_UM2, "DF"),
        rule(y.poly2, r.poly_w, r.poly_space, 0.0, "PL"),
        rule(y.nplus, implant, implant, MIN_IMPLANT_AREA_UM2, "NP"),
        rule(y.pplus, implant, implant, MIN_IMPLANT_AREA_UM2, "PP"),
        rule(y.m1, r.m1_w, r.m1_space, metal, "M1"),
        rule(y.m2, r.m2_w, r.m2_space, metal, "M2"),
        rule(y.m3, r.m3_w, r.m3_space, metal, "M3"),
        rule(y.m4, r.m4_w, r.m4_space, metal, "M4"),
        rule(y.m5, r.m5_w, r.m5_space, MIN_TOP_METAL_AREA_UM2, "MT"),
        rule(
            y.fusetop,
            r.mim_min_side,
            t.nm(FUSETOP_SPACE_NM),
            0.0,
            "MIM",
        ),
    ]
}

#[doc = "Check one flattened structure against the GF180MCU 3.3 V rules used by this flow."]
pub(crate) fn check(t: &Tech, flat: &GdsStruct) -> Vec<DrcViolation> {
    let mut out = Findings::default();
    let r = &t.rules;
    let y = &r.layers;
    for l in layer_rules(t, flat) {
        runs_check(&l.rects, l.width, l.space, l.name, "x", &mut out);
        let turned = transpose(&l.rects);
        runs_check(&turned, l.width, l.space, l.name, "y", &mut out);
        corner_check(&l.rects, l.space, l.name, &mut out);
        area_check(&l.rects, l.area_um2, t, l.name, &mut out);
    }
    let get = |l| layer_rects(flat, l);
    let m = [get(y.m1), get(y.m2), get(y.m3), get(y.m4), get(y.m5)];
    let vias = [
        (y.v1, r.v1_w, r.v1_space, r.v1_m1_enc, r.v1_m2_enc, "V1"),
        (y.v2, r.v2_w, r.v2_space, r.v2_m2_enc, r.v2_m3_enc, "V2"),
        (y.v3, r.v3_w, r.v3_space, r.v3_m3_enc, r.v3_m4_enc, "V3"),
        (y.v4, r.v4_w, r.v4_space, r.v4_m4_enc, r.v4_m5_enc, "V4"),
    ];
    for (l, (layer, w, s, lo, hi, name)) in vias.into_iter().enumerate() {
        let around: [(&[Rect], i64); 2] = [(&m[l], lo), (&m[l + 1], hi)];
        cuts_check(&get(layer), w, s, &around, name, &mut out);
    }
    check_devices(t, flat, &mut out);
    check_mim(t, flat, &mut out);
    let mut v = out.0;
    v.sort();
    v.dedup();
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gf180_rules::Gf180Rules;

    fn rules_hit(rects: Vec<(crate::rules::Layer, Rect)>) -> Vec<String> {
        let t = Tech::new(Gf180Rules::gf180mcu_5lm_9k()).unwrap();
        let flat = GdsStruct {
            rects,
            ..GdsStruct::default()
        };
        let mut v: Vec<String> = check(&t, &flat).into_iter().map(|v| v.rule).collect();
        v.dedup();
        v
    }

    #[test]
    fn metal_rules_catch_width_space_corner_area_and_enclosure() {
        let t = Tech::new(Gf180Rules::gf180mcu_5lm_9k()).unwrap();
        let (m1, m2, v1) = (t.metal(0), t.metal(1), t.via(0));
        let pad = Rect::new(0, 0, 76, 76);
        assert!(rules_hit(vec![(m2, pad)]).is_empty());
        assert_eq!(
            rules_hit(vec![(m2, Rect::new(0, 0, 50, 200))]),
            ["GF180.M2"]
        );
        assert_eq!(rules_hit(vec![(m2, Rect::new(0, 0, 60, 60))]), ["GF180.M2"]);
        let shifted = |dx, dy| Rect::new(dx, dy, dx + 76, dy + 76);
        assert_eq!(
            rules_hit(vec![(m2, pad), (m2, shifted(130, 0))]),
            ["GF180.M2"]
        );
        assert_eq!(
            rules_hit(vec![(m2, pad), (m2, shifted(110, 110))]),
            ["GF180.M2"]
        );
        assert!(rules_hit(vec![(m2, pad), (m2, shifted(132, 132))]).is_empty());
        let cut = Rect::square(38, 38, 52);
        assert!(rules_hit(vec![(m1, pad), (m2, pad), (v1, cut)]).is_empty());
        let off = Rect::square(40, 38, 52);
        assert_eq!(
            rules_hit(vec![(m1, pad), (m2, pad), (v1, off)]),
            ["GF180.V1"]
        );
    }
}
