#![doc = "Pairwise cross-domain clearance checks and geometric distance primitives for spatial Co-DRC."]

use super::SpatialLinkAssembly;
use super::drc::CoDrcViolation;
use super::geometry::{OpticalWdmGeometry, RoutedGeometry, segment_crossing};
use super::rules::SpatialLinkRules;
use super::types::{KeepoutBox, SpatialLinkError};

pub(crate) fn seg_point_distance(a: (f64, f64), b: (f64, f64), p: (f64, f64)) -> (f64, f64, f64) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    if len2 <= 1e-24 {
        return ((p.0 - a.0).hypot(p.1 - a.1), a.0, a.1);
    }
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0);
    let cx = a.0 + t * dx;
    let cy = a.1 + t * dy;
    ((p.0 - cx).hypot(p.1 - cy), cx, cy)
}

pub(crate) fn seg_box_distance(
    a: (f64, f64),
    b: (f64, f64),
    box_um: KeepoutBox,
) -> (f64, f64, f64) {
    let (x0, x1) = (a.0.min(b.0), a.0.max(b.0));
    let (y0, y1) = (a.1.min(b.1), a.1.max(b.1));
    let seg_box = KeepoutBox::new(box_um.tier, x0, y0, x1, y1);
    seg_box.distance_to_box(box_um)
}

pub(crate) fn ortho_seg_distance(
    a0: (f64, f64),
    a1: (f64, f64),
    b0: (f64, f64),
    b1: (f64, f64),
) -> (f64, f64, f64) {
    let ba = KeepoutBox::new(
        0,
        a0.0.min(a1.0),
        a0.1.min(a1.1),
        a0.0.max(a1.0),
        a0.1.max(a1.1),
    );
    let bb = KeepoutBox::new(
        0,
        b0.0.min(b1.0),
        b0.1.min(b1.1),
        b0.0.max(b1.0),
        b0.1.max(b1.1),
    );
    ba.distance_to_box(bb)
}

pub(crate) fn verify_manhattan_polyline(
    pts: &[(f64, f64)],
    rules: &SpatialLinkRules,
    label: &str,
) -> Result<(), SpatialLinkError> {
    if pts.len() < 2 {
        return Err(SpatialLinkError::Invalid(format!(
            "{label}: polyline has fewer than two vertices"
        )));
    }
    for &(x, y) in pts {
        if !x.is_finite()
            || !y.is_finite()
            || x < 0.0
            || x > rules.die_width_um
            || y < 0.0
            || y > rules.die_height_um
        {
            return Err(SpatialLinkError::Invalid(format!(
                "{label}: vertex ({x}, {y}) outside die bounds"
            )));
        }
    }
    let mut previous = None;
    for (i, w) in pts.windows(2).enumerate() {
        let dx = (w[1].0 - w[0].0).abs();
        let dy = (w[1].1 - w[0].1).abs();
        let horiz = dy <= 1e-12 && dx > 1e-12;
        let vert = dx <= 1e-12 && dy > 1e-12;
        if previous == Some(horiz)
            || pts[..i]
                .windows(2)
                .any(|p| ortho_seg_distance(w[0], w[1], p[0], p[1]).0 <= 1e-12)
        {
            return Err(SpatialLinkError::Invalid(format!(
                "{label}: collinear reversal or self-intersection"
            )));
        }
        previous = Some(horiz);
        if !horiz && !vert {
            return Err(SpatialLinkError::Invalid(format!(
                "{label}: zero-length or non-Manhattan segment"
            )));
        }
    }
    Ok(())
}

pub(super) fn optical_crossings(
    assembly: &SpatialLinkAssembly,
    idx: usize,
    tier: u8,
    pts: &[(f64, f64)],
) -> Vec<(f64, f64)> {
    let mut hits = Vec::new();
    for (j, other) in assembly.links.iter().enumerate() {
        if j == idx {
            continue;
        }
        let RoutedGeometry::OpticalWdm(ob) = &other.geometry else {
            continue;
        };
        if ob.tier != tier {
            continue;
        }
        for pa in pts.windows(2) {
            for pb in ob.points_um.windows(2) {
                if let Some(point) = segment_crossing(pa[0], pa[1], pb[0], pb[1]) {
                    hits.push(point);
                }
            }
        }
    }
    hits.sort_by(|u, v| u.0.total_cmp(&v.0).then_with(|| u.1.total_cmp(&v.1)));
    hits
}

fn check_mrr(
    name: &str,
    guide: &OpticalWdmGeometry,
    other_name: &str,
    other: &OpticalWdmGeometry,
    out: &mut Vec<CoDrcViolation>,
) {
    let pts = &guide.points_um;
    let others = &other.points_um;
    for end in [pts[0], pts[pts.len() - 1]] {
        let mut check = |actual: f64, required: f64, target: &str| {
            if actual < required - 1e-9 {
                out.push(CoDrcViolation {
                    rule_id: "WDM.MRR.KEEPOUT",
                    link_name: name.into(),
                    tier: guide.tier,
                    x_um: end.0,
                    y_um: end.1,
                    required,
                    actual,
                    detail: format!("MRR halo infringes {target} on {other_name}"),
                });
            }
        };
        for w in others.windows(2) {
            check(
                seg_point_distance(w[0], w[1], end).0,
                guide.mrr_keepout_um,
                "waveguide",
            );
        }
        if name < other_name {
            for p in [others[0], others[others.len() - 1]] {
                check(
                    (end.0 - p.0).hypot(end.1 - p.1),
                    guide.mrr_keepout_um + other.mrr_keepout_um,
                    "MRR",
                );
            }
        }
    }
}

fn check_crossing(
    assembly: &SpatialLinkAssembly,
    tier: u8,
    (x, y): (f64, f64),
    out: &mut Vec<CoDrcViolation>,
) {
    for link in &assembly.links {
        let RoutedGeometry::OpticalWdm(g) = &link.geometry else {
            continue;
        };
        if g.tier != tier {
            continue;
        }
        for (idx, &(u, v)) in g.points_um.iter().enumerate() {
            let end = idx == 0 || idx + 1 == g.points_um.len();
            let (rule_id, required) = if end {
                ("WDM.CROSSING.MRR", g.mrr_keepout_um)
            } else {
                ("WDM.CROSSING.BEND", g.bend_radius_um)
            };
            let actual = (x - u).hypot(y - v);
            if actual < required - 1e-9 {
                out.push(CoDrcViolation {
                    rule_id,
                    link_name: link.spec.name.clone(),
                    tier,
                    x_um: x,
                    y_um: y,
                    required,
                    actual,
                    detail: format!("crossing too close to vertex {idx}"),
                });
            }
        }
    }
}

pub(crate) fn check_pairwise_links(assembly: &SpatialLinkAssembly, out: &mut Vec<CoDrcViolation>) {
    let rules = &assembly.rules;
    for (i, a) in assembly.links.iter().enumerate() {
        for b in &assembly.links[i + 1..] {
            match (&a.geometry, &b.geometry) {
                (RoutedGeometry::OpticalWdm(oa), RoutedGeometry::OpticalWdm(ob))
                    if oa.tier == ob.tier =>
                {
                    check_mrr(&a.spec.name, oa, &b.spec.name, ob, out);
                    check_mrr(&b.spec.name, ob, &a.spec.name, oa, out);
                    for pa in oa.points_um.windows(2) {
                        for pb in ob.points_um.windows(2) {
                            if let Some(point) = segment_crossing(pa[0], pa[1], pb[0], pb[1]) {
                                check_crossing(assembly, oa.tier, point, out);
                                continue;
                            }
                            let (d, x_um, y_um) = ortho_seg_distance(pa[0], pa[1], pb[0], pb[1]);
                            if d < rules.wdm_min_waveguide_spacing_um - 1e-9 {
                                let perpendicular = ((pa[0].1 - pa[1].1).abs() <= 1e-12)
                                    != ((pb[0].1 - pb[1].1).abs() <= 1e-12);
                                out.push(CoDrcViolation {
                                    rule_id: if perpendicular {
                                        "WDM.CROSSING.CORNER"
                                    } else {
                                        "WDM.SPACING"
                                    },
                                    link_name: a.spec.name.clone(),
                                    tier: oa.tier,
                                    x_um,
                                    y_um,
                                    required: rules.wdm_min_waveguide_spacing_um,
                                    actual: d,
                                    detail: format!(
                                        "insufficient waveguide spacing to {}",
                                        b.spec.name
                                    ),
                                });
                            }
                        }
                    }
                }
                (RoutedGeometry::HybridBond(ha), RoutedGeometry::HybridBond(hb))
                    if ha.tier_low <= hb.tier_high && hb.tier_low <= ha.tier_high =>
                {
                    let (d, wx, wy) = ha.array_bbox_um.distance_to_box(hb.array_bbox_um);
                    let req = ha.koz_um.max(hb.koz_um).max(rules.hybrid_koz_um);
                    if d < req - 1e-9 {
                        out.push(CoDrcViolation {
                            rule_id: "HYBRID.TSV.KOZ.STACK",
                            link_name: a.spec.name.clone(),
                            tier: ha.tier_low.max(hb.tier_low),
                            x_um: wx,
                            y_um: wy,
                            required: req,
                            actual: d,
                            detail: format!("HybridBond stack KOZ infringes {}", b.spec.name),
                        });
                    }
                }
                _ => {}
            }
        }
    }
}
