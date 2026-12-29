#![doc = "GF180MCU option-B MIM checks: plate overlap, plate vias, area, and clearance."]

use crate::drc_budget::DrcViolationKind as Kind;
use crate::r4lal::drc::{Findings, cuts_check};
use crate::r4lal::extract::layer_rects;
use crate::r4lal::gds_in::GdsStruct;
use crate::r4lal::region::{
    BoolOp, RectIndex, UnionFind, boolean, covers, grow, join_touching, overlaps,
};
use crate::r4lal::tech::{FUSETOP_VIA_SPACE_NM, Tech};
use crate::shapes::Rect;

const MIN_MIM_UM2: f64 = 25.0;
const MAX_MIM_UM2: f64 = 10_000.0;

pub(crate) fn check_mim(t: &Tech, flat: &GdsStruct, out: &mut Findings) {
    let r = &t.rules;
    let y = &r.layers;
    let get = |l| layer_rects(flat, l);
    let (tops, m4, mark) = (get(y.fusetop), get(y.m4), get(y.cap_mk));
    if tops.is_empty() {
        return;
    }
    let mut uf = UnionFind::new(m4.len());
    join_touching(&m4, 0, &mut uf);
    let mix = RectIndex::new(&m4);
    let mut plates = std::collections::BTreeSet::new();
    for c in &tops {
        let um2 = t.um2(c.w() * c.h());
        if !(MIN_MIM_UM2..=MAX_MIM_UM2).contains(&um2) || c.w().max(c.h()) > r.mim_max_side {
            out.add(Kind::BudgetExceeded, "MIMTM.8", format!("MIM {um2:.2} um2"));
        }
        let need = grow(c, r.mim_bottom_enc);
        if !covers(&mix.rects_near(&need), &need) {
            out.add(Kind::MinEnclosure, "MIMTM.3", format!("plate under {c:?}"));
        }
        if !covers(&mark, c) {
            out.add(Kind::MinEnclosure, "MIMTM.7", format!("CAP_MK over {c:?}"));
        }
        let under = mix.near(c).into_iter().filter(|&i| overlaps(&m4[i], c));
        plates.extend(under.map(|i| uf.find(i)));
    }
    let group: Vec<usize> = (0..m4.len()).map(|i| uf.find(i)).collect();
    let on_plate = |i: usize| plates.contains(&group[i]);
    for (i, p) in m4.iter().enumerate().filter(|(i, _)| on_plate(*i)) {
        let zone = grow(p, r.mim_space);
        for j in mix.near(&zone) {
            if group[j] != group[i] && overlaps(&m4[j], &zone) {
                out.add(Kind::MinSpacing, "MIMTM.1", format!("metal near {p:?}"));
            }
        }
    }
    let bottom: Vec<Rect> = (0..m4.len())
        .filter(|&i| on_plate(i))
        .map(|i| m4[i])
        .collect();
    if !boolean(&get(y.v3), &bottom, BoolOp::And).is_empty() {
        let d = "via3 touches a MIM bottom plate".to_string();
        out.add(Kind::ShortOrOpen, "MIMTM.10", d);
    }
    let v4 = get(y.v4);
    let tix = RectIndex::new(&tops);
    let (on_top, others): (Vec<Rect>, Vec<Rect>) = v4
        .iter()
        .partition(|v| tix.rects_near(v).iter().any(|c| overlaps(c, v)));
    let space = t.nm(FUSETOP_VIA_SPACE_NM);
    let around = [(&tops[..], r.mim_via_enc)];
    cuts_check(&on_top, r.v4_w, space, &around, "MIMTM.4/9", out);
    let around = [(&bottom[..], r.mim_via_enc)];
    let landed: Vec<Rect> = others
        .into_iter()
        .filter(|v| bottom.iter().any(|b| overlaps(b, v)))
        .collect();
    cuts_check(&landed, r.v4_w, r.v4_space, &around, "MIMTM.2", out);
    for v in &landed {
        let zone = grow(v, r.mim_via_enc);
        if tix.rects_near(&zone).iter().any(|c| overlaps(c, &zone)) {
            out.add(Kind::MinSpacing, "MIMTM.5", format!("via {v:?} to plate"));
        }
    }
}
