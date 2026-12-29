#![doc = "Front-end GF180MCU 3.3 V checks: gates, contacts, implants, wells, and tap distance."]

use crate::drc_budget::DrcViolationKind as Kind;
use crate::r4lal::drc::{Findings, cuts_check};
use crate::r4lal::extract::layer_rects;
use crate::r4lal::gds_in::GdsStruct;
use crate::r4lal::region::{BoolOp, RectIndex, boolean, covers, grow, overlaps};
use crate::r4lal::tech::{
    COMP_PAST_GATE_NM, FIELD_POLY_TO_COMP_NM, MAX_TAP_DISTANCE_NM, NWELL_TO_NCOMP_NM,
    POLY_CONTACT_TO_COMP_NM, TAP_IMPLANT_ENC_NM, Tech,
};
use crate::shapes::Rect;

const NWELL_TO_TAP_NM: f64 = 120.0;

struct Front {
    comp: Vec<Rect>,
    poly: Vec<Rect>,
    nplus: Vec<Rect>,
    pplus: Vec<Rect>,
    nwell: Vec<Rect>,
    contact: Vec<Rect>,
    gates: Vec<Rect>,
}

fn stretch(r: &Rect, dx: i64, dy: i64) -> Rect {
    Rect::new(r.x0 - dx, r.y0 - dy, r.x1 + dx, r.y1 + dy)
}

fn gate_checks(t: &Tech, f: &Front, out: &mut Findings) {
    let r = &t.rules;
    let (comp, poly) = (RectIndex::new(&f.comp), RectIndex::new(&f.poly));
    let (np, pp) = (RectIndex::new(&f.nplus), RectIndex::new(&f.pplus));
    let past = t.nm(COMP_PAST_GATE_NM);
    for g in &f.gates {
        let holds = |ix: &RectIndex, need: Rect| covers(&ix.rects_near(&need), &need);
        let upright = holds(&comp, stretch(g, past, 0)) && holds(&poly, stretch(g, 0, r.poly_ext));
        let turned = holds(&comp, stretch(g, 0, past)) && holds(&poly, stretch(g, r.poly_ext, 0));
        if !upright && !turned {
            let d = format!("gate {g:?} lacks end cap or source/drain overhang");
            out.add(Kind::MinEnclosure, "PL.4/DF.6", d);
        }
        let length = if upright { g.w() } else { g.h() };
        if length < r.poly_w {
            out.add(Kind::MinWidth, "PL.2", format!("channel length at {g:?}"));
        }
        let need = grow(g, r.implant_enc);
        if holds(&np, need) == holds(&pp, need) {
            let d = format!("gate {g:?} is not enclosed by exactly one implant");
            out.add(Kind::MinEnclosure, "NP.5a/PP.5a", d);
        }
    }
}

fn contact_checks(t: &Tech, f: &Front, m1: &[Rect], out: &mut Findings) {
    let r = &t.rules;
    let (comp, poly) = (RectIndex::new(&f.comp), RectIndex::new(&f.poly));
    let gates = RectIndex::new(&f.gates);
    let (mut on_comp, mut on_poly) = (Vec::new(), Vec::new());
    for c in &f.contact {
        let hits = |ix: &RectIndex| ix.rects_near(c).iter().any(|q| overlaps(q, c));
        match (hits(&comp), hits(&poly)) {
            (true, false) => on_comp.push(*c),
            (false, true) => on_poly.push(*c),
            _ => out.add(
                Kind::ShortOrOpen,
                "CO.10/CO.11",
                format!("contact {c:?} is on a gate or on field"),
            ),
        }
    }
    for c in &on_comp {
        let clash = |g: &Rect| overlaps(g, &grow(c, r.co_poly_space));
        if gates
            .rects_near(&grow(c, r.co_poly_space))
            .iter()
            .any(clash)
        {
            out.add(Kind::MinSpacing, "CO.7", format!("contact {c:?} to gate"));
        }
    }
    let keep = t.nm(POLY_CONTACT_TO_COMP_NM);
    for c in &on_poly {
        let zone = grow(c, keep);
        if comp.rects_near(&zone).iter().any(|q| overlaps(q, &zone)) {
            out.add(Kind::MinSpacing, "CO.8", format!("poly contact {c:?}"));
        }
    }
    let (w, s) = (r.contact_w, r.contact_space);
    let m1e = r.contact_m1_enc;
    let on = [(&f.comp[..], r.contact_comp_enc), (m1, m1e)];
    cuts_check(&on_comp, w, s, &on, "CO.4/CO.6", out);
    let on = [(&f.poly[..], r.contact_poly_enc), (m1, m1e)];
    cuts_check(&on_poly, w, s, &on, "CO.3/CO.6", out);
    cuts_check(&f.contact, w, s, &[], "CO.2a", out);
}

fn poly_checks(t: &Tech, f: &Front, out: &mut Findings) {
    let keep = t.nm(FIELD_POLY_TO_COMP_NM);
    let field = boolean(&f.poly, &f.comp, BoolOp::AndNot);
    let comp = RectIndex::new(&f.comp);
    let gates = RectIndex::new(&f.gates);
    for p in &field {
        let zone = grow(p, keep);
        for c in comp.rects_near(&zone) {
            let crossing = gates
                .rects_near(&zone)
                .iter()
                .any(|g| g.touches(p) && g.touches(&c));
            if overlaps(&c, &zone) && !crossing {
                out.add(
                    Kind::MinSpacing,
                    "PL.5",
                    format!("field poly {p:?} to COMP"),
                );
            }
        }
    }
}

fn well_checks(t: &Tech, f: &Front, out: &mut Findings) {
    let r = &t.rules;
    let implants: Vec<Rect> = f.nplus.iter().chain(&f.pplus).copied().collect();
    if !boolean(&f.nplus, &f.pplus, BoolOp::And).is_empty() {
        out.add(Kind::ShortOrOpen, "NP/PP", "implants overlap".into());
    }
    if !boolean(&f.comp, &implants, BoolOp::AndNot).is_empty() {
        out.add(
            Kind::MinEnclosure,
            "DF.12",
            "COMP without an implant".into(),
        );
    }
    let wells = RectIndex::new(&f.nwell);
    let near_tap = t.nm(NWELL_TO_TAP_NM);
    let far = t.nm(NWELL_TO_NCOMP_NM);
    let source = t.nm(TAP_IMPLANT_ENC_NM);
    for (implant, is_p) in [(&f.nplus, false), (&f.pplus, true)] {
        let ix = RectIndex::new(implant);
        for c in boolean(&f.comp, implant, BoolOp::And) {
            let hit = |z: &Rect| wells.rects_near(z).iter().any(|w| overlaps(w, z));
            let (rule, margin) = match (hit(&c), is_p) {
                (true, true) => ("DF.4c", r.nwell_enc),
                (true, false) => ("DF.4d", near_tap),
                (false, true) => ("DF.17", near_tap),
                (false, false) => ("DF.16", far),
            };
            let zone = grow(&c, margin);
            let good = if hit(&c) {
                covers(&wells.rects_near(&zone), &zone)
            } else {
                !hit(&zone)
            };
            if !good {
                out.add(Kind::MinEnclosure, rule, format!("N-well margin at {c:?}"));
            }
            let zone = grow(&c, source);
            if !covers(&ix.rects_near(&zone), &zone) {
                out.add(Kind::MinEnclosure, "NP.5/PP.5", format!("implant at {c:?}"));
            }
        }
    }
}

fn tap_checks(t: &Tech, f: &Front, out: &mut Findings) {
    let reach = t.nm(MAX_TAP_DISTANCE_NM);
    let bare = |implant: &[Rect], inside: bool| -> Vec<Rect> {
        let op = if inside { BoolOp::And } else { BoolOp::AndNot };
        boolean(&boolean(&f.comp, implant, BoolOp::And), &f.nwell, op)
    };
    let (nt, pt) = (bare(&f.nplus, true), bare(&f.pplus, false));
    let (nt, pt) = (RectIndex::new(&nt), RectIndex::new(&pt));
    let pp = RectIndex::new(&f.pplus);
    for g in &f.gates {
        let taps = if pp.near(g).is_empty() { &pt } else { &nt };
        if taps.near(&grow(g, reach)).is_empty() {
            let d = format!("no well or substrate tap within 20 um of {g:?}");
            out.add(Kind::MinSpacing, "DF.13/DF.14", d);
        }
    }
}

pub(crate) fn check_devices(t: &Tech, flat: &GdsStruct, out: &mut Findings) {
    let y = &t.rules.layers;
    let get = |l| layer_rects(flat, l);
    let (comp, poly) = (get(y.comp), get(y.poly2));
    let gates = boolean(&poly, &comp, BoolOp::And);
    let f = Front {
        nplus: get(y.nplus),
        pplus: get(y.pplus),
        nwell: get(y.nwell),
        contact: get(y.contact),
        comp,
        poly,
        gates,
    };
    gate_checks(t, &f, out);
    contact_checks(t, &f, &get(y.m1), out);
    poly_checks(t, &f, out);
    well_checks(t, &f, out);
    tap_checks(t, &f, out);
}
