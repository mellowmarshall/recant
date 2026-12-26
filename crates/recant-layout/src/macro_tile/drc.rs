//! Upper-metal (`M4`/`M5`/`V4`) DRC and grid/clock-spine alignment checks.

use super::{AssembledMacroTile, CLOCK_SPINE_PHASES};
use crate::drc_budget::{DrcViolation, DrcViolationKind};
use crate::rules::Rules;
use crate::shapes::{Layout, Rect, Spacing};

fn contains(outer: &Rect, inner: &Rect) -> bool {
    outer.x0 <= inner.x0 && outer.x1 >= inner.x1 && outer.y0 <= inner.y0 && outer.y1 >= inner.y1
}

pub(super) fn check_upper_metal_drc(layout: &Layout, r: &Rules, out: &mut Vec<DrcViolation>) {
    let l = &r.layers;
    let m4s: Vec<&Rect> = layout.on(l.m4).collect();
    let m5s: Vec<&Rect> = layout.on(l.m5).collect();
    let v4s: Vec<&Rect> = layout.on(l.v4).collect();

    for rect in &m4s {
        if rect.w() <= 0 || rect.h() <= 0 || rect.w().min(rect.h()) < r.m4_w {
            out.push(DrcViolation {
                kind: DrcViolationKind::MinWidth,
                rule: "M4.W.1".to_string(),
                detail: format!("M4 rect {rect:?} violates min width {} du", r.m4_w),
            });
        }
        if rect.x0 < 0 || rect.x1 > layout.width || rect.y0 < 0 || rect.y1 > layout.height {
            out.push(DrcViolation {
                kind: DrcViolationKind::OutOfBounds,
                rule: "M4.BOUNDS".to_string(),
                detail: format!("M4 rect {rect:?} exceeds tile bounds"),
            });
        }
    }
    for rect in &m5s {
        if rect.w() <= 0 || rect.h() <= 0 || rect.w().min(rect.h()) < r.m5_w {
            out.push(DrcViolation {
                kind: DrcViolationKind::MinWidth,
                rule: "M5.W.1".to_string(),
                detail: format!("M5 rect {rect:?} violates min width {} du", r.m5_w),
            });
        }
        if rect.x0 < 0 || rect.x1 > layout.width || rect.y0 < 0 || rect.y1 > layout.height {
            out.push(DrcViolation {
                kind: DrcViolationKind::OutOfBounds,
                rule: "M5.BOUNDS".to_string(),
                detail: format!("M5 rect {rect:?} exceeds tile bounds"),
            });
        }
    }
    for rect in &v4s {
        if rect.w() != r.v4_w || rect.h() != r.v4_w {
            out.push(DrcViolation {
                kind: DrcViolationKind::MinWidth,
                rule: "V4.W.1".to_string(),
                detail: format!("V4 rect {rect:?} violates exact size {} du", r.v4_w),
            });
        }
        if rect.x0 < 0 || rect.x1 > layout.width || rect.y0 < 0 || rect.y1 > layout.height {
            out.push(DrcViolation {
                kind: DrcViolationKind::OutOfBounds,
                rule: "V4.BOUNDS".to_string(),
                detail: format!("V4 rect {rect:?} exceeds tile bounds"),
            });
        }
        let m4_ok = m4s.iter().any(|m| {
            contains(m, rect)
                && ((rect.x0 - m.x0).min(m.x1 - rect.x1) >= r.v4_m4_end
                    || (rect.y0 - m.y0).min(m.y1 - rect.y1) >= r.v4_m4_end)
        });
        if !m4_ok {
            out.push(DrcViolation {
                kind: DrcViolationKind::MinEnclosure,
                rule: "V4.M4.EN.1".to_string(),
                detail: format!("V4 {rect:?} lacks enclosing M4 end-cap {} du", r.v4_m4_end),
            });
        }
        if !m5s.iter().any(|m| contains(m, rect)) {
            out.push(DrcViolation {
                kind: DrcViolationKind::MinEnclosure,
                rule: "V4.M5.EN.1".to_string(),
                detail: format!("V4 {rect:?} is not enclosed by M5 spine"),
            });
        }
    }

    let m4_sp = Spacing {
        space: r.m4_space,
        tip_side: r.m4_space,
        tip: r.m4_tip_space,
        corner: r.m4_space,
        long: r.m4_run,
    };
    for (a, b) in layout.clashes(l.m4, &m4_sp) {
        out.push(DrcViolation {
            kind: DrcViolationKind::MinSpacing,
            rule: "M4.S.1".to_string(),
            detail: format!("M4 shapes {a:?} and {b:?} violate spacing"),
        });
    }
    for (i, a) in m4s.iter().enumerate() {
        for b in &m4s[i + 1..] {
            if a.touches(b) {
                out.push(DrcViolation {
                    kind: DrcViolationKind::ShortOrOpen,
                    rule: "M4.SHORT".to_string(),
                    detail: format!("touching or overlapping M4 shapes {a:?} and {b:?}"),
                });
            }
        }
    }
    let m5_sp = Spacing {
        space: r.m5_space,
        tip_side: r.m5_space,
        tip: r.m5_space,
        corner: r.m5_space,
        long: 0,
    };
    for (a, b) in layout.clashes(l.m5, &m5_sp) {
        out.push(DrcViolation {
            kind: DrcViolationKind::MinSpacing,
            rule: "M5.S.1".to_string(),
            detail: format!("M5 shapes {a:?} and {b:?} violate spacing"),
        });
    }
    for (i, a) in m5s.iter().enumerate() {
        for b in &m5s[i + 1..] {
            if a.touches(b) {
                out.push(DrcViolation {
                    kind: DrcViolationKind::ShortOrOpen,
                    rule: "M5.SHORT".to_string(),
                    detail: format!("touching or overlapping M5 shapes {a:?} and {b:?}"),
                });
            }
        }
    }
    let v4_sp = Spacing::via(r.v4_space, r.v4_space);
    for (a, b) in layout.clashes(l.v4, &v4_sp) {
        out.push(DrcViolation {
            kind: DrcViolationKind::MinSpacing,
            rule: "V4.S.1".to_string(),
            detail: format!("V4 shapes {a:?} and {b:?} violate spacing"),
        });
    }
    for (i, a) in v4s.iter().enumerate() {
        for b in &v4s[i + 1..] {
            if a.touches(b) {
                out.push(DrcViolation {
                    kind: DrcViolationKind::ShortOrOpen,
                    rule: "V4.S.1".to_string(),
                    detail: format!("overlapping or touching V4 vias {a:?} and {b:?}"),
                });
            }
        }
    }
}

pub(super) fn check_tile_alignment(
    tile: &AssembledMacroTile,
    r: &Rules,
    out: &mut Vec<DrcViolation>,
) {
    if tile.clock_spines.len() != CLOCK_SPINE_PHASES {
        out.push(DrcViolation {
            kind: DrcViolationKind::ShortOrOpen,
            rule: "CLK.SPINE.COUNT".to_string(),
            detail: format!(
                "expected {CLOCK_SPINE_PHASES} clock spines, found {}",
                tile.clock_spines.len()
            ),
        });
    }
    for spine in &tile.clock_spines {
        if spine.branches_du.len() != tile.macro_rows || spine.vias_du.len() != tile.macro_rows {
            out.push(DrcViolation {
                kind: DrcViolationKind::ShortOrOpen,
                rule: "CLK.SPINE.ROWS".to_string(),
                detail: format!("clock spine {} missing row branch or V4 tap", spine.name),
            });
        }
    }
    for p in &tile.placements {
        if p.bbox_du.x0 % r.cpp != 0 || p.bbox_du.x1 % r.cpp != 0 {
            out.push(DrcViolation {
                kind: DrcViolationKind::OutOfBounds,
                rule: "GRID.CPP.ALIGN".to_string(),
                detail: format!("cell {} is off the CPP grid ({:?})", p.instance, p.bbox_du),
            });
        }
        if p.bbox_du.y0 % r.row_height != 0 || p.bbox_du.y1 % r.row_height != 0 {
            out.push(DrcViolation {
                kind: DrcViolationKind::OutOfBounds,
                rule: "GRID.ROW.ALIGN".to_string(),
                detail: format!(
                    "cell {} is off the row-height grid ({:?})",
                    p.instance, p.bbox_du
                ),
            });
        }
    }
}

pub(super) fn extract_rect_center(detail: &str, width: i64, height: i64, idx: usize) -> (i64, i64) {
    let parse_field = |key: &str| -> Option<i64> {
        let pos = detail.find(key)? + key.len();
        let rest = &detail[pos..];
        let end = rest
            .find(|c: char| !c.is_ascii_digit() && c != '-')
            .unwrap_or(rest.len());
        rest[..end].parse::<i64>().ok()
    };
    if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
        parse_field("x0: "),
        parse_field("y0: "),
        parse_field("x1: "),
        parse_field("y1: "),
    ) {
        let cx = ((x0 + x1) / 2).clamp(0, width.max(0));
        let cy = ((y0 + y1) / 2).clamp(0, height.max(0));
        return (cx, cy);
    }
    let step = width.max(1) / 8;
    let cx = ((idx as i64 + 1) * step).clamp(0, width.max(0));
    let cy = (height / 2).clamp(0, height.max(0));
    (cx, cy)
}
