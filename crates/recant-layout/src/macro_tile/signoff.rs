//! Full physical DRC and RC parasitic budget signoff for assembled macro tiles.

use super::AssembledMacroTile;
use super::drc::{check_tile_alignment, check_upper_metal_drc, extract_rect_center};
use crate::drc_budget::{
    DrcViolation, DrcViolationKind, ParasiticModel, ViaCounts, check_layout_drc, is_power_rail,
};
use crate::rules::Rules;
use crate::shapes::{Rect, Spacing};

/// Optional upper limits enforced during macro tile physical signoff.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MacroParasiticBudget {
    /// Maximum allowed macro bounding-box area in um^2.
    pub max_area_um2: Option<f64>,
    /// Maximum allowed total routed wirelength (LIG + LISD + M1..M5) in um.
    pub max_wirelength_um: Option<f64>,
    /// Maximum allowed combined gate + metal + via capacitance in fF.
    pub max_total_cap_ff: Option<f64>,
    /// Maximum allowed lumped clock-spine Elmore RC delay in ps.
    pub max_clock_rc_ps: Option<f64>,
}

impl MacroParasiticBudget {
    /// Unbounded budget that reports all metrics while enforcing all DRC checks.
    pub fn unbounded() -> Self {
        Self::default()
    }
}

/// Per-layer drawn wirelength breakdown in micrometres.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LayerWirelengthUm {
    /// Local interconnect on gate (`LIG`), um.
    pub lig: f64,
    /// Local interconnect on source/drain (`LISD`), um.
    pub lisd: f64,
    /// Signal `M1` (excluding continuous tile-wide power rails), um.
    pub m1_signal: f64,
    /// Power-rail `M1` (`VDD`/`VSS`), um.
    pub m1_power: f64,
    /// `M2` tracks, um.
    pub m2: f64,
    /// `M3` bridges, um.
    pub m3: f64,
    /// `M4` clock-distribution branches, um.
    pub m4: f64,
    /// `M5` cross-row clock spines, um.
    pub m5: f64,
}

impl LayerWirelengthUm {
    /// Total signal + clock + MOL wirelength excluding power rails, um.
    pub fn total_signal_and_clock(self) -> f64 {
        self.lig + self.lisd + self.m1_signal + self.m2 + self.m3 + self.m4 + self.m5
    }
}

/// Tile-level wirelength, capacitance, resistance, and clock-spine RC summary.
#[derive(Debug, Clone, PartialEq)]
pub struct MacroParasiticSummary {
    /// Macro bounding-box width in nanometres.
    pub width_nm: f64,
    /// Macro bounding-box height in nanometres.
    pub height_nm: f64,
    /// Macro bounding-box area in square micrometres.
    pub area_um2: f64,
    /// Total placed cell instances.
    pub cell_count: usize,
    /// Total transistors across placed cells.
    pub transistor_count: usize,
    /// Drawn via counts across `V0`..`V2`.
    pub base_vias: ViaCounts,
    /// Drawn `V3` via count.
    pub v3_count: usize,
    /// Drawn `V4` clock-spine via count.
    pub v4_count: usize,
    /// Per-layer wirelengths in micrometres.
    pub wirelength_um: LayerWirelengthUm,
    /// Estimated total transistor gate capacitance, fF.
    pub gate_cap_ff: f64,
    /// Estimated total interconnect + MOL + via capacitance, fF.
    pub metal_cap_ff: f64,
    /// Combined gate + metal + via capacitance, fF.
    pub total_cap_ff: f64,
    /// Lumped interconnect + via resistance across signal and clock layers, ohms.
    pub total_resistance_ohm: f64,
    /// Total `M4` + `M5` + `V4` clock-spine capacitance, fF.
    pub clock_spine_cap_ff: f64,
    /// Total `M4` + `M5` + `V4` clock-spine resistance, ohms.
    pub clock_spine_r_ohm: f64,
    /// Distributed per-phase Elmore RC constant (`R_phase * C_phase / 2`), ps.
    pub clock_spine_rc_ps: f64,
}

/// Spatial DRC violation marker used by SVG overlays and JSON diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrcMarker {
    /// Marker x coordinate in database units (clamped to tile width).
    pub x_du: i64,
    /// Marker y coordinate in database units (clamped to tile height).
    pub y_du: i64,
    /// Violation classification.
    pub kind: DrcViolationKind,
    /// Violated rule identifier.
    pub rule: String,
    /// Human-readable diagnostic message.
    pub detail: String,
}

/// Complete physical signoff report for an assembled multi-row macro tile.
#[derive(Debug, Clone, PartialEq)]
pub struct MacroSignoffReport {
    /// Tile name.
    pub tile_name: String,
    /// Exact tile bounding box in database units.
    pub bbox_du: Rect,
    /// Wirelength, capacitance, resistance, and clock-spine RC summary.
    pub parasitics: MacroParasiticSummary,
    /// Sorted list of all DRC, alignment, and budget violations.
    pub violations: Vec<DrcViolation>,
    /// Spatial markers for rendering DRC violations on SVG overlays.
    pub markers: Vec<DrcMarker>,
}

impl MacroSignoffReport {
    /// True when zero DRC, alignment, or parasitic budget violations occurred.
    pub fn is_clean(&self) -> bool {
        self.violations.is_empty()
    }

    /// Count violations matching `kind`.
    pub fn count_kind(&self, kind: DrcViolationKind) -> usize {
        self.violations.iter().filter(|v| v.kind == kind).count()
    }

    /// Return `Ok(self)` if clean, else a deterministic multi-line error string.
    pub fn into_result(self) -> Result<Self, String> {
        if self.is_clean() {
            Ok(self)
        } else {
            let lines: Vec<String> = self
                .violations
                .iter()
                .map(|v| format!("{:?} [{}]: {}", v.kind, v.rule, v.detail))
                .collect();
            Err(lines.join("\n"))
        }
    }
}

fn rect_len_um(r: &Rules, rect: &Rect) -> f64 {
    r.dbu.nm(rect.w().max(0).max(rect.h().max(0))) * 1e-3
}

fn compute_parasitics(
    tile: &AssembledMacroTile,
    r: &Rules,
    model: &ParasiticModel,
) -> MacroParasiticSummary {
    let l = &r.layers;
    let layout = &tile.layout;
    let width_nm = r.dbu.nm(layout.width.max(0));
    let height_nm = r.dbu.nm(layout.height.max(0));
    let area_um2 = width_nm * height_nm * 1e-6;
    let cell_count = tile.placements.len();
    let transistor_count = tile.total_transistors();

    let base_vias = ViaCounts {
        v0: layout.on(l.v0).count(),
        v1: layout.on(l.v1).count(),
        v2: layout.on(l.v2).count(),
    };
    let v3_count = layout.on(l.v3).count();
    let v4_count = layout.on(l.v4).count();

    let lig = layout.on(l.lig).map(|s| rect_len_um(r, s)).sum();
    let lisd = layout.on(l.lisd).map(|s| rect_len_um(r, s)).sum();
    let m1_signal = layout
        .on(l.m1)
        .filter(|s| !is_power_rail(layout, s))
        .map(|s| rect_len_um(r, s))
        .sum();
    let m1_power = layout
        .on(l.m1)
        .filter(|s| is_power_rail(layout, s))
        .map(|s| rect_len_um(r, s))
        .sum();
    let m2 = layout.on(l.m2).map(|s| rect_len_um(r, s)).sum();
    let m3 = layout.on(l.m3).map(|s| rect_len_um(r, s)).sum();
    let m4 = layout.on(l.m4).map(|s| rect_len_um(r, s)).sum();
    let m5 = layout.on(l.m5).map(|s| rect_len_um(r, s)).sum();
    let wirelength_um = LayerWirelengthUm {
        lig,
        lisd,
        m1_signal,
        m1_power,
        m2,
        m3,
        m4,
        m5,
    };

    let m4_c = r.m4_c_per_um_af * 1e-3;
    let m5_c = r.m5_c_per_um_af * 1e-3;
    let gate_cap_ff = transistor_count as f64 * model.gate_cap_per_fin_ff;
    let clock_spine_cap_ff = m4 * m4_c + m5 * m5_c + v4_count as f64 * model.via_cap_ff;
    let total_vias = base_vias.total() + v3_count + v4_count;
    let metal_cap_ff = lig * model.lig_c_per_um_ff
        + lisd * model.lisd_c_per_um_ff
        + m1_signal * model.m1_c_per_um_ff
        + m2 * model.m2_c_per_um_ff
        + m3 * model.m3_c_per_um_ff
        + m4 * m4_c
        + m5 * m5_c
        + total_vias as f64 * model.via_cap_ff;
    let total_cap_ff = gate_cap_ff + metal_cap_ff;

    let clock_spine_r_ohm = m4 * r.r_m4_per_um + m5 * r.r_m5_per_um + v4_count as f64 * r.r_v4;
    let total_resistance_ohm = lig * r.r_lig_per_um
        + m1_signal * r.r_m1_per_um
        + m2 * r.r_m2_per_um
        + m3 * r.r_m3_per_um
        + clock_spine_r_ohm
        + base_vias.v0 as f64 * r.r_v0
        + base_vias.v1 as f64 * r.r_v1
        + base_vias.v2 as f64 * r.r_v2
        + v3_count as f64 * r.r_v3;
    let phases = tile.clock_spines.len().max(1) as f64;
    let clock_spine_rc_ps =
        0.5 * (clock_spine_r_ohm / phases) * (clock_spine_cap_ff / phases) * 1e-3;

    MacroParasiticSummary {
        width_nm,
        height_nm,
        area_um2,
        cell_count,
        transistor_count,
        base_vias,
        v3_count,
        v4_count,
        wirelength_um,
        gate_cap_ff,
        metal_cap_ff,
        total_cap_ff,
        total_resistance_ohm,
        clock_spine_cap_ff,
        clock_spine_r_ohm,
        clock_spine_rc_ps,
    }
}

fn check_budget(
    p: &MacroParasiticSummary,
    budget: &MacroParasiticBudget,
    out: &mut Vec<DrcViolation>,
) {
    let check =
        |rule: &str, actual: f64, limit: Option<f64>, unit: &str, v: &mut Vec<DrcViolation>| {
            if !actual.is_finite() || actual < 0.0 {
                v.push(DrcViolation {
                    kind: DrcViolationKind::BudgetExceeded,
                    rule: rule.to_string(),
                    detail: format!("non-finite or negative metric {actual} {unit}"),
                });
                return;
            }
            if let Some(lim) = limit {
                if !lim.is_finite() || lim < 0.0 {
                    v.push(DrcViolation {
                        kind: DrcViolationKind::BudgetExceeded,
                        rule: rule.to_string(),
                        detail: format!("invalid budget limit {lim} {unit}"),
                    });
                } else if actual > lim {
                    v.push(DrcViolation {
                        kind: DrcViolationKind::BudgetExceeded,
                        rule: rule.to_string(),
                        detail: format!("{actual:.4} {unit} exceeds budget {lim:.4} {unit}"),
                    });
                }
            }
        };
    check(
        "MACRO.BUDGET.AREA",
        p.area_um2,
        budget.max_area_um2,
        "um^2",
        out,
    );
    check(
        "MACRO.BUDGET.WIRELENGTH",
        p.wirelength_um.total_signal_and_clock(),
        budget.max_wirelength_um,
        "um",
        out,
    );
    check(
        "MACRO.BUDGET.TOTAL_CAP",
        p.total_cap_ff,
        budget.max_total_cap_ff,
        "fF",
        out,
    );
    check(
        "MACRO.BUDGET.CLK_RC",
        p.clock_spine_rc_ps,
        budget.max_clock_rc_ps,
        "ps",
        out,
    );
    check(
        "MACRO.BUDGET.RESISTANCE",
        p.total_resistance_ohm,
        None,
        "ohm",
        out,
    );
}

fn check_tile_followpins(tile: &AssembledMacroTile, r: &Rules, out: &mut Vec<DrcViolation>) {
    let m2_sp = Spacing::m2(r);
    let (fw, off) = (r.m2_followpin_w, r.m2_followpin_offset);
    let pins: Vec<(&'static str, i64, Rect)> = tile
        .power_rails
        .iter()
        .map(|rail| {
            let y0 = rail.y_du + off - fw / 2;
            (
                rail.net,
                rail.y_du,
                Rect::new(0, y0, tile.layout.width, y0 + fw),
            )
        })
        .collect();
    for rect in tile.layout.on(r.layers.m2) {
        for &(net, y_du, ref pin) in &pins {
            if rect.touches(pin) || m2_sp.clash(rect, pin) {
                out.push(DrcViolation {
                    kind: DrcViolationKind::FollowpinClearance,
                    rule: "MACRO.M2.FOLLOWPIN".to_string(),
                    detail: format!(
                        "M2 shape {rect:?} encroaches on {net} power-grid followpin at y={y_du}"
                    ),
                });
            }
        }
    }
}

fn validate_model(model: &ParasiticModel, out: &mut Vec<DrcViolation>) {
    let fields = [
        ("gate_cap_per_fin_ff", model.gate_cap_per_fin_ff),
        ("lig_c_per_um_ff", model.lig_c_per_um_ff),
        ("lisd_c_per_um_ff", model.lisd_c_per_um_ff),
        ("m1_c_per_um_ff", model.m1_c_per_um_ff),
        ("m2_c_per_um_ff", model.m2_c_per_um_ff),
        ("m3_c_per_um_ff", model.m3_c_per_um_ff),
        ("via_cap_ff", model.via_cap_ff),
    ];
    for (name, val) in fields {
        if !val.is_finite() || val < 0.0 {
            out.push(DrcViolation {
                kind: DrcViolationKind::BudgetExceeded,
                rule: "MACRO.MODEL.PARAM".to_string(),
                detail: format!("invalid parasitic coefficient {name}={val}"),
            });
        }
    }
}

/// Run full physical DRC, alignment, and parasitic-budget signoff on `tile`.
pub fn signoff_macro_tile(
    tile: &AssembledMacroTile,
    r: &Rules,
    model: &ParasiticModel,
    budget: &MacroParasiticBudget,
) -> MacroSignoffReport {
    let parasitics = compute_parasitics(tile, r, model);
    let mut violations = check_layout_drc(&tile.layout, r);
    validate_model(model, &mut violations);
    check_upper_metal_drc(&tile.layout, r, &mut violations);
    check_tile_alignment(tile, r, &mut violations);
    check_tile_followpins(tile, r, &mut violations);
    for (kind, cell) in &tile.library {
        let tag = kind.as_str().to_ascii_uppercase();
        for rect in cell.near_followpins(r) {
            violations.push(DrcViolation {
                kind: DrcViolationKind::FollowpinClearance,
                rule: format!("CELL.{tag}.M2.FOLLOWPIN"),
                detail: format!("M2 shape {rect:?} encroaches on power-grid followpin"),
            });
        }
        if let Err(err) = cell.connected(r) {
            violations.push(DrcViolation {
                kind: DrcViolationKind::ShortOrOpen,
                rule: format!("CELL.{tag}.CONNECT"),
                detail: err,
            });
        }
    }
    check_budget(&parasitics, budget, &mut violations);
    violations.sort();
    violations.dedup();

    let markers = violations
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let (x_du, y_du) =
                extract_rect_center(&v.detail, tile.layout.width, tile.layout.height, i);
            DrcMarker {
                x_du,
                y_du,
                kind: v.kind,
                rule: v.rule.clone(),
                detail: v.detail.clone(),
            }
        })
        .collect();

    MacroSignoffReport {
        tile_name: tile.name.clone(),
        bbox_du: Rect::new(0, 0, tile.layout.width.max(0), tile.layout.height.max(0)),
        parasitics,
        violations,
        markers,
    }
}
