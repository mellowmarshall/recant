#![doc = "Pure-Rust rule-parameterized geometry DRC checks for ASAP7 2LAL cell layouts."]

use crate::drc_budget::{DrcViolation, DrcViolationKind, is_power_rail};
use crate::drc_enclosure::{check_bounds, check_via_enclosures};
use crate::rules::{Layer, Rules};
use crate::shapes::{Layout, Rect, Spacing};

fn push_v(out: &mut Vec<DrcViolation>, kind: DrcViolationKind, rule: &str, detail: String) {
    out.push(DrcViolation {
        kind,
        rule: rule.to_string(),
        detail,
    });
}

fn y_overlaps(a: &Rect, b: &Rect) -> bool {
    a.y0 < b.y1 && b.y0 < a.y1
}

fn check_widths(layout: &Layout, r: &Rules, out: &mut Vec<DrcViolation>) {
    let l = &r.layers;
    let active_min = r.fin_w + 2 * r.active_fin_ext;
    let checks: [(Layer, &str, i64); 11] = [
        (l.gate, "GATE.W.1", r.gate_w),
        (l.fin, "FIN.W.1", r.fin_w),
        (l.active, "ACTIVE.W.1", active_min),
        (l.gcut, "GCUT.W.1", r.gcut_w),
        (l.lisd, "LISD.W.1", r.lisd_w),
        (l.lig, "LIG.W.1", r.lig_w),
        (l.v0, "V0.W.1", r.v0_w),
        (l.v1, "V1.W.1", r.v1_w),
        (l.v2, "V2.W.1", r.v2_w),
        (l.m2, "M2.W.1", r.m2_w),
        (l.m3, "M3.W.1", r.m3_w),
    ];
    for (layer, rule, want) in checks {
        for rect in layout.on(layer) {
            if rect.w() <= 0 || rect.h() <= 0 {
                push_v(
                    out,
                    DrcViolationKind::MinWidth,
                    rule,
                    format!("non-positive rect {rect:?}"),
                );
                continue;
            }
            let is_via = layer == l.v0 || layer == l.v1 || layer == l.v2;
            let bad = if is_via {
                rect.w() != want || rect.h() != want
            } else if layer == l.gate {
                rect.w() != want
            } else if layer == l.fin {
                rect.h() != want
            } else {
                rect.w().min(rect.h()) < want
            };
            if bad {
                push_v(
                    out,
                    DrcViolationKind::MinWidth,
                    rule,
                    format!(
                        "rect {rect:?} ({}x{} du) violates width rule {want} du",
                        rect.w(),
                        rect.h()
                    ),
                );
            }
        }
    }
    for rect in layout.on(l.m1) {
        if rect.w() <= 0 || rect.h() <= 0 {
            push_v(
                out,
                DrcViolationKind::MinWidth,
                "M1.W.1",
                format!("non-positive rect {rect:?}"),
            );
            continue;
        }
        if is_power_rail(layout, rect) {
            if rect.h() < r.rail_w {
                push_v(
                    out,
                    DrcViolationKind::MinWidth,
                    "M1.RAIL.W",
                    format!(
                        "power rail {rect:?} height {} du < rail_w {} du",
                        rect.h(),
                        r.rail_w
                    ),
                );
            }
        } else if rect.w().min(rect.h()) < r.m1_w {
            push_v(
                out,
                DrcViolationKind::MinWidth,
                "M1.W.1",
                format!(
                    "signal M1 {rect:?} ({}x{} du) < m1_w {} du",
                    rect.w(),
                    rect.h(),
                    r.m1_w
                ),
            );
        }
    }
}

fn check_same_layer_spacing(layout: &Layout, r: &Rules, out: &mut Vec<DrcViolation>) {
    let l = &r.layers;
    let routed: [(Layer, &str, Spacing, bool); 7] = [
        (l.lig, "LIG.S.4", Spacing::lig(r), false),
        (l.v0, "V0.S.1", Spacing::via(r.v0_space, r.v0_corner), true),
        (l.m1, "M1.S.1", Spacing::m1(r), false),
        (l.v1, "V1.S.1", Spacing::via(r.v1_space, r.v1_corner), true),
        (l.m2, "M2.S.1", Spacing::m2(r), false),
        (l.v2, "V2.S.1", Spacing::via(r.v2_space, r.v2_corner), true),
        (l.m3, "M3.S.1", Spacing::m3(r), false),
    ];
    for (layer, rule, sp, is_via) in routed {
        for (a, b) in layout.clashes(layer, &sp) {
            push_v(
                out,
                DrcViolationKind::MinSpacing,
                rule,
                format!("shapes {a:?} and {b:?} violate spacing model"),
            );
        }
        if is_via {
            let vias: Vec<&Rect> = layout.on(layer).collect();
            for (i, a) in vias.iter().enumerate() {
                for b in &vias[i + 1..] {
                    if a.touches(b) {
                        push_v(
                            out,
                            DrcViolationKind::ShortOrOpen,
                            rule,
                            format!("overlapping or touching vias {a:?} and {b:?}"),
                        );
                    }
                }
            }
        }
    }
    let actives: Vec<&Rect> = layout.on(l.active).collect();
    for (i, a) in actives.iter().enumerate() {
        for b in &actives[i + 1..] {
            if a.touches(b) || !y_overlaps(a, b) {
                continue;
            }
            let gx = (b.x0 - a.x1).max(a.x0 - b.x1).max(0);
            if gx < r.active_break_space {
                push_v(
                    out,
                    DrcViolationKind::MinSpacing,
                    "ACTIVE.S.2A",
                    format!(
                        "actives {a:?} and {b:?} gap {gx} du < {} du",
                        r.active_break_space
                    ),
                );
            }
        }
    }
    let gates: Vec<&Rect> = layout.on(l.gate).collect();
    let gate_gap_min = r.cpp - r.gate_w;
    for (i, a) in gates.iter().enumerate() {
        for b in &gates[i + 1..] {
            if !y_overlaps(a, b) {
                continue;
            }
            let gx = (b.x0 - a.x1).max(a.x0 - b.x1).max(0);
            if gx < gate_gap_min {
                push_v(
                    out,
                    DrcViolationKind::MinSpacing,
                    "GATE.S.1",
                    format!("gates {a:?} and {b:?} gap {gx} du < {gate_gap_min} du"),
                );
            }
        }
    }
}

fn check_cross_layer_spacing(layout: &Layout, r: &Rules, out: &mut Vec<DrcViolation>) {
    let l = &r.layers;
    let ligs: Vec<&Rect> = layout.on(l.lig).collect();
    let lisds: Vec<&Rect> = layout.on(l.lisd).collect();
    let gcuts: Vec<&Rect> = layout.on(l.gcut).collect();
    let gates: Vec<&Rect> = layout.on(l.gate).collect();
    let actives: Vec<&Rect> = layout.on(l.active).collect();

    for lig in &ligs {
        for lisd in &lisds {
            if lig.touches(lisd) {
                push_v(
                    out,
                    DrcViolationKind::ShortOrOpen,
                    "LIG.LISD.SHORT",
                    format!("LIG {lig:?} touches LISD {lisd:?}"),
                );
                continue;
            }
            let gx = (lisd.x0 - lig.x1).max(lig.x0 - lisd.x1).max(0);
            let gy = (lisd.y0 - lig.y1).max(lig.y0 - lisd.y1).max(0);
            if (gx == 0 && gy < r.lig_lisd_space) || (gy == 0 && gx < r.lig_lisd_space) {
                push_v(
                    out,
                    DrcViolationKind::MinSpacing,
                    "LIG.LISD.S.6",
                    format!("LIG {lig:?} too close to LISD {lisd:?} (gap {gx},{gy} du)"),
                );
            } else if gx > 0
                && gy > 0
                && gx < r.lig_lisd_corner
                && gy < r.lig_lisd_corner
                && i128::from(gx) * i128::from(gx) + i128::from(gy) * i128::from(gy)
                    < i128::from(r.lig_lisd_corner) * i128::from(r.lig_lisd_corner)
            {
                push_v(
                    out,
                    DrcViolationKind::MinSpacing,
                    "LIG.LISD.S.7",
                    format!("LIG {lig:?} corner too close to LISD {lisd:?} (gap {gx},{gy} du)"),
                );
            }
        }
        for gc in &gcuts {
            let x_over = gc.x1.min(lig.x1) - gc.x0.max(lig.x0);
            let gap = (gc.y0 - lig.y1).max(lig.y0 - gc.y1);
            let clash = (x_over > 0 && gap < r.lig_gcut_space)
                || (x_over == 0 && (0..r.lig_gcut_space).contains(&gap));
            if clash {
                push_v(
                    out,
                    DrcViolationKind::MinSpacing,
                    "LIG.GCUT.S.11",
                    format!("LIG {lig:?} violates GCUT {gc:?} spacing (gap {gap} du)"),
                );
            }
        }
        let mut hit_gates = Vec::new();
        for g in &gates {
            if !y_overlaps(lig, g) {
                continue;
            }
            if lig.x0 < g.x1 && g.x0 < lig.x1 {
                hit_gates.push(*g);
            } else {
                let gx = (g.x0 - lig.x1).max(lig.x0 - g.x1).max(0);
                if gx < r.lig_gate_space {
                    push_v(
                        out,
                        DrcViolationKind::MinSpacing,
                        "LIG.GATE.S.9B",
                        format!(
                            "LIG {lig:?} gap {gx} du < {} du to non-contacted gate {g:?}",
                            r.lig_gate_space
                        ),
                    );
                }
            }
        }
        if hit_gates.is_empty() {
            push_v(
                out,
                DrcViolationKind::MinEnclosure,
                "LIG.GATE.EX.1",
                format!("LIG {lig:?} contacts no gate stripe"),
            );
        } else if hit_gates.len() > 1 {
            push_v(
                out,
                DrcViolationKind::ShortOrOpen,
                "LIG.GATE.SHORT",
                format!("LIG {lig:?} shorts {} gate stripes", hit_gates.len()),
            );
        } else {
            let g = hit_gates[0];
            let ext = (g.x0 - lig.x0).min(lig.x1 - g.x1);
            if ext < r.lig_gate_ext {
                push_v(
                    out,
                    DrcViolationKind::MinEnclosure,
                    "LIG.GATE.EX.1",
                    format!(
                        "LIG {lig:?} extension past gate {g:?} is {ext} du < {} du",
                        r.lig_gate_ext
                    ),
                );
            }
        }
    }

    for act in &actives {
        for g in &gates {
            if !y_overlaps(act, g) {
                continue;
            }
            if act.x0 < g.x1 && g.x0 < act.x1 {
                let ext = (g.x0 - act.x0).min(act.x1 - g.x1);
                if ext < r.active_gate_ext {
                    push_v(
                        out,
                        DrcViolationKind::MinEnclosure,
                        "GATE.ACTIVE.EX.2",
                        format!(
                            "active {act:?} extends only {ext} du past gate {g:?} (< {} du)",
                            r.active_gate_ext
                        ),
                    );
                }
                if g.y0 > act.y0 || g.y1 < act.y1 {
                    push_v(
                        out,
                        DrcViolationKind::MinEnclosure,
                        "GATE.ACTIVE.EX.2",
                        format!("gate {g:?} terminates vertically inside active {act:?}"),
                    );
                }
            } else {
                let gx = (g.x0 - act.x1).max(act.x0 - g.x1).max(0);
                if gx < r.gate_active_space {
                    push_v(
                        out,
                        DrcViolationKind::MinSpacing,
                        "GATE.ACTIVE.S.4",
                        format!(
                            "active {act:?} gap {gx} du < {} du to adjacent gate {g:?}",
                            r.gate_active_space
                        ),
                    );
                }
            }
        }
    }
}

#[doc = "Run all pure-Rust geometry DRC rules against `layout` under `r`."]
pub(crate) fn run_layout_drc(layout: &Layout, r: &Rules, out: &mut Vec<DrcViolation>) {
    check_widths(layout, r, out);
    check_same_layer_spacing(layout, r, out);
    check_cross_layer_spacing(layout, r, out);
    check_via_enclosures(layout, r, out);
    check_bounds(layout, r, out);
}
