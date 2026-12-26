//! Upper-metal (`M4`/`M5`/`V4`) short, spacing, width, bounds, and via-enclosure DRC.

use super::ClockTreeSpec;
use super::geom::{ClockMetal, PhaseClockTree, to_even_du};
use super::router::RoutedClockTree;
use crate::drc_budget::{DrcViolation, DrcViolationKind};
use crate::rules::Rules;
use crate::shapes::{Rect, Spacing};

fn contains(outer: &Rect, inner: &Rect) -> bool {
    outer.x0 <= inner.x0 && outer.x1 >= inner.x1 && outer.y0 <= inner.y0 && outer.y1 >= inner.y1
}

fn covers_point(rect: &Rect, pt: (i64, i64)) -> bool {
    rect.x0 <= pt.0 && pt.0 <= rect.x1 && rect.y0 <= pt.1 && pt.1 <= rect.y1
}

fn covers_segment(rect: &Rect, start: (i64, i64), end: (i64, i64)) -> bool {
    let x0 = start.0.min(end.0);
    let x1 = start.0.max(end.0);
    let y0 = start.1.min(end.1);
    let y1 = start.1.max(end.1);
    rect.x0 <= x0 && rect.x1 >= x1 && rect.y0 <= y0 && rect.y1 >= y1
}

fn check_phase_completeness(
    ph: &PhaseClockTree,
    expected_leaves: usize,
    out: &mut Vec<DrcViolation>,
) {
    if ph.m4_rects.is_empty() {
        out.push(DrcViolation {
            kind: DrcViolationKind::ShortOrOpen,
            rule: "M4.OPEN".to_string(),
            detail: format!("phase {} has no drawn M4 rectangles", ph.name),
        });
    }
    if ph.m5_rects.is_empty() {
        out.push(DrcViolation {
            kind: DrcViolationKind::ShortOrOpen,
            rule: "M5.OPEN".to_string(),
            detail: format!("phase {} has no drawn M5 rectangles", ph.name),
        });
    }
    if ph.v4_rects.is_empty() {
        out.push(DrcViolation {
            kind: DrcViolationKind::ShortOrOpen,
            rule: "V4.OPEN".to_string(),
            detail: format!("phase {} has no drawn V4 via rectangles", ph.name),
        });
    }
    if ph.edges.is_empty() {
        out.push(DrcViolation {
            kind: DrcViolationKind::ShortOrOpen,
            rule: "CLK.OPEN".to_string(),
            detail: format!("phase {} has no routed RC edges", ph.name),
        });
    }
    if ph.leaves.len() != expected_leaves {
        out.push(DrcViolation {
            kind: DrcViolationKind::ShortOrOpen,
            rule: "CLK.OPEN".to_string(),
            detail: format!(
                "phase {} has {} leaves, expected {}",
                ph.name,
                ph.leaves.len(),
                expected_leaves
            ),
        });
    }
    for (ei, edge) in ph.edges.iter().enumerate() {
        let (metal_rects, open_rule) = match edge.metal {
            ClockMetal::M4 => (&ph.m4_rects, "M4.OPEN"),
            ClockMetal::M5 => (&ph.m5_rects, "M5.OPEN"),
        };
        if !metal_rects
            .iter()
            .any(|rc| covers_segment(rc, edge.start_du, edge.end_du))
        {
            out.push(DrcViolation {
                kind: DrcViolationKind::ShortOrOpen,
                rule: open_rule.to_string(),
                detail: format!(
                    "phase {} edge {ei} ({:?} -> {:?}) lacks backing {} metal",
                    ph.name,
                    edge.start_du,
                    edge.end_du,
                    edge.metal.as_str()
                ),
            });
        }
        if edge.downstream_via && !ph.v4_rects.iter().any(|vc| covers_point(vc, edge.end_du)) {
            out.push(DrcViolation {
                kind: DrcViolationKind::ShortOrOpen,
                rule: "V4.OPEN".to_string(),
                detail: format!(
                    "phase {} edge {ei} downstream via at {:?} lacks backing V4 rect",
                    ph.name, edge.end_du
                ),
            });
        }
    }
    for leaf in &ph.leaves {
        let covered = ph
            .m4_rects
            .iter()
            .chain(&ph.m5_rects)
            .any(|rc| covers_point(rc, leaf.pos_du));
        if !covered {
            out.push(DrcViolation {
                kind: DrcViolationKind::ShortOrOpen,
                rule: "CLK.LEAF.OPEN".to_string(),
                detail: format!(
                    "phase {} leaf r{}c{} at {:?} lacks backing M4/M5 metal",
                    ph.name, leaf.row, leaf.col, leaf.pos_du
                ),
            });
        }
    }
}

/// Run upper-metal (`M4`/`M5`/`V4`) short, spacing, width, bounds, and via-enclosure DRC.
pub fn check_clock_tree_drc(
    tree: &RoutedClockTree,
    spec: &ClockTreeSpec,
    r: &Rules,
) -> Vec<DrcViolation> {
    let mut out = Vec::new();
    let min_w_m4 = to_even_du(r, spec.wire_width_nm).max(r.m4_w);
    let min_w_m5 = to_even_du(r, spec.wire_width_nm).max(r.m5_w);
    let sp_m4_val = r.du(spec.wire_spacing_nm).max(r.m4_space);
    let sp_m5_val = r.du(spec.wire_spacing_nm).max(r.m5_space);
    let m4_sp = Spacing {
        space: sp_m4_val,
        tip_side: sp_m4_val,
        tip: sp_m4_val.max(r.m4_tip_space),
        corner: sp_m4_val,
        long: r.m4_run,
    };
    let m5_sp = Spacing {
        space: sp_m5_val,
        tip_side: sp_m5_val,
        tip: sp_m5_val,
        corner: sp_m5_val,
        long: 0,
    };
    let v4_sp = Spacing::via(r.v4_space, r.v4_space);

    let mut all_m4: Vec<(usize, Rect)> = Vec::new();
    let mut all_m5: Vec<(usize, Rect)> = Vec::new();
    let mut all_v4: Vec<(usize, Rect)> = Vec::new();

    if tree.family != spec.family || tree.rows != spec.rows || tree.cols != spec.cols {
        out.push(DrcViolation {
            kind: DrcViolationKind::ShortOrOpen,
            rule: "CLK.SPEC".to_string(),
            detail: format!(
                "tree ({} {}x{}) does not match spec ({} {}x{})",
                tree.family.as_str(),
                tree.rows,
                tree.cols,
                spec.family.as_str(),
                spec.rows,
                spec.cols
            ),
        });
    }
    let expected_phases = spec.family.phase_count();
    if tree.phases.is_empty() || tree.phases.len() != expected_phases {
        out.push(DrcViolation {
            kind: DrcViolationKind::ShortOrOpen,
            rule: "CLK.EMPTY".to_string(),
            detail: format!(
                "tree has {} phases, expected {}",
                tree.phases.len(),
                expected_phases
            ),
        });
    }
    let expected_leaves = spec.rows.saturating_mul(spec.cols);

    for ph in &tree.phases {
        check_phase_completeness(ph, expected_leaves, &mut out);
        for &rc in &ph.m4_rects {
            all_m4.push((ph.phase_index, rc));
            if rc.w() <= 0 || rc.h() <= 0 || rc.w().min(rc.h()) < min_w_m4 {
                out.push(DrcViolation {
                    kind: DrcViolationKind::MinWidth,
                    rule: "M4.W.1".to_string(),
                    detail: format!(
                        "phase {} M4 {rc:?} violates min width {min_w_m4} du",
                        ph.name
                    ),
                });
            }
            if rc.x0 < 0 || rc.x1 > tree.width_du || rc.y0 < 0 || rc.y1 > tree.height_du {
                out.push(DrcViolation {
                    kind: DrcViolationKind::OutOfBounds,
                    rule: "M4.BOUNDS".to_string(),
                    detail: format!("phase {} M4 {rc:?} exceeds floorplan bounds", ph.name),
                });
            }
        }
        for &rc in &ph.m5_rects {
            all_m5.push((ph.phase_index, rc));
            if rc.w() <= 0 || rc.h() <= 0 || rc.w().min(rc.h()) < min_w_m5 {
                out.push(DrcViolation {
                    kind: DrcViolationKind::MinWidth,
                    rule: "M5.W.1".to_string(),
                    detail: format!(
                        "phase {} M5 {rc:?} violates min width {min_w_m5} du",
                        ph.name
                    ),
                });
            }
            if rc.x0 < 0 || rc.x1 > tree.width_du || rc.y0 < 0 || rc.y1 > tree.height_du {
                out.push(DrcViolation {
                    kind: DrcViolationKind::OutOfBounds,
                    rule: "M5.BOUNDS".to_string(),
                    detail: format!("phase {} M5 {rc:?} exceeds floorplan bounds", ph.name),
                });
            }
        }
        for &vc in &ph.v4_rects {
            all_v4.push((ph.phase_index, vc));
            if vc.w() != r.v4_w || vc.h() != r.v4_w {
                out.push(DrcViolation {
                    kind: DrcViolationKind::MinWidth,
                    rule: "V4.W.1".to_string(),
                    detail: format!(
                        "phase {} V4 {vc:?} violates exact size {} du",
                        ph.name, r.v4_w
                    ),
                });
            }
            if vc.x0 < 0 || vc.x1 > tree.width_du || vc.y0 < 0 || vc.y1 > tree.height_du {
                out.push(DrcViolation {
                    kind: DrcViolationKind::OutOfBounds,
                    rule: "V4.BOUNDS".to_string(),
                    detail: format!("phase {} V4 {vc:?} exceeds floorplan bounds", ph.name),
                });
            }
            let m4_ok = ph.m4_rects.iter().any(|m| {
                contains(m, &vc)
                    && ((vc.x0 - m.x0).min(m.x1 - vc.x1) >= r.v4_m4_end
                        || (vc.y0 - m.y0).min(m.y1 - vc.y1) >= r.v4_m4_end)
            });
            if !m4_ok {
                out.push(DrcViolation {
                    kind: DrcViolationKind::MinEnclosure,
                    rule: "V4.M4.EN.1".to_string(),
                    detail: format!(
                        "phase {} V4 {vc:?} lacks enclosing M4 end-cap {} du",
                        ph.name, r.v4_m4_end
                    ),
                });
            }
            if !ph.m5_rects.iter().any(|m| contains(m, &vc)) {
                out.push(DrcViolation {
                    kind: DrcViolationKind::MinEnclosure,
                    rule: "V4.M5.EN.1".to_string(),
                    detail: format!(
                        "phase {} V4 {vc:?} is not enclosed by same-phase M5",
                        ph.name
                    ),
                });
            }
        }
    }

    check_layer_pairs(&all_m4, &m4_sp, "M4.SHORT", "M4.S.1", &mut out);
    check_layer_pairs(&all_m5, &m5_sp, "M5.SHORT", "M5.S.1", &mut out);
    check_layer_pairs(&all_v4, &v4_sp, "V4.SHORT", "V4.S.1", &mut out);

    for &(vp, vc) in &all_v4 {
        for &(mp, mc) in &all_m4 {
            if vp != mp && vc.touches(&mc) {
                out.push(DrcViolation {
                    kind: DrcViolationKind::ShortOrOpen,
                    rule: "V4.PHASE.SHORT".to_string(),
                    detail: format!("V4 phase {vp} {vc:?} shorts to M4 phase {mp} {mc:?}"),
                });
            }
        }
        for &(mp, mc) in &all_m5 {
            if vp != mp && vc.touches(&mc) {
                out.push(DrcViolation {
                    kind: DrcViolationKind::ShortOrOpen,
                    rule: "V4.PHASE.SHORT".to_string(),
                    detail: format!("V4 phase {vp} {vc:?} shorts to M5 phase {mp} {mc:?}"),
                });
            }
        }
    }

    out.sort();
    out.dedup();
    out
}

fn check_layer_pairs(
    shapes: &[(usize, Rect)],
    sp: &Spacing,
    short_rule: &str,
    space_rule: &str,
    out: &mut Vec<DrcViolation>,
) {
    for (i, &(pa, a)) in shapes.iter().enumerate() {
        for &(pb, b) in &shapes[i + 1..] {
            if a.touches(&b) {
                out.push(DrcViolation {
                    kind: DrcViolationKind::ShortOrOpen,
                    rule: short_rule.to_string(),
                    detail: format!("touching shapes (phase {pa} {a:?} vs phase {pb} {b:?})"),
                });
            } else if sp.clash(&a, &b) {
                out.push(DrcViolation {
                    kind: DrcViolationKind::MinSpacing,
                    rule: space_rule.to_string(),
                    detail: format!("spacing clash (phase {pa} {a:?} vs phase {pb} {b:?})"),
                });
            }
        }
    }
}
