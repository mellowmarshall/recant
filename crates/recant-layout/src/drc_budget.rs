#![doc = "Pure-Rust deterministic DRC and parasitic-budget checker for ASAP7 2LAL cells."]

use std::collections::BTreeMap;

use crate::Generated;
use crate::drc_checks::run_layout_drc;
use crate::rules::Rules;
use crate::shapes::{Layout, Rect};

const ASAP7_INVX1_GATE_CAP_PER_FIN_FF: f64 = 0.643178 / 6.0;
const ASAP7_REF_GATE_L_NM: f64 = 20.0;
const ASAP7_REF_FIN_W_NM: f64 = 27.0;
const DEFAULT_VIA_CAP_FF: f64 = 0.012;

#[doc = "Classification of a deterministic layout DRC or parasitic-budget violation."]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DrcViolationKind {
    #[doc = "Shape violates minimum or exact layer width rule."]
    MinWidth,
    #[doc = "Pair of shapes violates same-layer or cross-layer minimum spacing."]
    MinSpacing,
    #[doc = "Via or contact lacks legal metal, MOL, or active enclosure/extension."]
    MinEnclosure,
    #[doc = "M2 shape encroaches on power-grid M2 followpin keep-out."]
    FollowpinClearance,
    #[doc = "Inter-net short, open net, rail short, or touching vias."]
    ShortOrOpen,
    #[doc = "Geometry extends outside legal cell bounds."]
    OutOfBounds,
    #[doc = "Cell area, model parameter, or estimated parasitic capacitance violates budget."]
    BudgetExceeded,
}

#[doc = "A single deterministic DRC or parasitic-budget violation."]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct DrcViolation {
    #[doc = "Violation category."]
    pub kind: DrcViolationKind,
    #[doc = "DRM rule or budget identifier."]
    pub rule: String,
    #[doc = "Human-readable description of the violating geometry or metric."]
    pub detail: String,
}

#[doc = "Via counts drawn in a cell layout."]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ViaCounts {
    #[doc = "V0 (MOL to M1) via count."]
    pub v0: usize,
    #[doc = "V1 (M1 to M2) via count."]
    pub v1: usize,
    #[doc = "V2 (M2 to M3) via count."]
    pub v2: usize,
}

impl ViaCounts {
    #[doc = "Total via count across V0, V1, and V2."]
    pub fn total(self) -> usize {
        self.v0 + self.v1 + self.v2
    }
}

#[doc = "Rule-parameterized analytical parasitic capacitance model (fF units)."]
#[derive(Debug, Clone, PartialEq)]
pub struct ParasiticModel {
    #[doc = "Gate capacitance per 1-fin transistor gate, fF."]
    pub gate_cap_per_fin_ff: f64,
    #[doc = "LIG capacitance per micrometre, fF/um."]
    pub lig_c_per_um_ff: f64,
    #[doc = "LISD capacitance per micrometre, fF/um."]
    pub lisd_c_per_um_ff: f64,
    #[doc = "Signal M1 capacitance per micrometre, fF/um."]
    pub m1_c_per_um_ff: f64,
    #[doc = "M2 capacitance per micrometre, fF/um (from rule file)."]
    pub m2_c_per_um_ff: f64,
    #[doc = "M3 capacitance per micrometre, fF/um (from rule file)."]
    pub m3_c_per_um_ff: f64,
    #[doc = "Lumped capacitance per via (V0/V1/V2), fF."]
    pub via_cap_ff: f64,
}

impl ParasiticModel {
    #[doc = "Derive a rule-parameterized ASAP7 capacitance model from `r`."]
    pub fn from_rules(r: &Rules) -> ParasiticModel {
        let gate_scale = (r.dbu.nm(r.gate_l) / ASAP7_REF_GATE_L_NM)
            * (r.dbu.nm(r.fin_w_per_fin) / ASAP7_REF_FIN_W_NM);
        let m2 = r.m2_c_per_um_af * 1e-3;
        let m3 = r.m3_c_per_um_af * 1e-3;
        ParasiticModel {
            gate_cap_per_fin_ff: ASAP7_INVX1_GATE_CAP_PER_FIN_FF * gate_scale,
            lig_c_per_um_ff: m2 * 0.80,
            lisd_c_per_um_ff: m2 * 0.80,
            m1_c_per_um_ff: m2 * 0.90,
            m2_c_per_um_ff: m2,
            m3_c_per_um_ff: m3,
            via_cap_ff: DEFAULT_VIA_CAP_FF,
        }
    }
}

#[doc = "Optional upper bounds for cell area and estimated parasitic capacitances."]
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParasiticBudget {
    #[doc = "Maximum allowed cell bounding-box area, um^2."]
    pub max_area_um2: Option<f64>,
    #[doc = "Maximum allowed total gate capacitance, fF."]
    pub max_gate_cap_ff: Option<f64>,
    #[doc = "Maximum allowed total metal/MOL/via capacitance, fF."]
    pub max_metal_cap_ff: Option<f64>,
    #[doc = "Maximum allowed combined gate + metal capacitance, fF."]
    pub max_total_cap_ff: Option<f64>,
    #[doc = "Maximum allowed single-net estimated capacitance, fF."]
    pub max_net_cap_ff: Option<f64>,
}

impl ParasiticBudget {
    #[doc = "An unbounded budget (reports all metrics and checks DRC rules only)."]
    pub fn unbounded() -> ParasiticBudget {
        ParasiticBudget::default()
    }
}

#[doc = "Per-cell physical geometry and analytical parasitic summary."]
#[derive(Debug, Clone, PartialEq)]
pub struct CellSummary {
    #[doc = "Cell name."]
    pub cell_name: String,
    #[doc = "Cell boundary rectangle in database units."]
    pub bbox_du: Rect,
    #[doc = "Cell width in nanometres."]
    pub width_nm: f64,
    #[doc = "Cell height in nanometres."]
    pub height_nm: f64,
    #[doc = "Cell bounding-box area in square micrometres."]
    pub area_um2: f64,
    #[doc = "Cell width in contacted poly pitches (CPP)."]
    pub width_cpp: i64,
    #[doc = "Cell height in standard-cell rows."]
    pub rows: i64,
    #[doc = "Total transistor count."]
    pub transistor_count: usize,
    #[doc = "NMOS count."]
    pub nmos_count: usize,
    #[doc = "PMOS count."]
    pub pmos_count: usize,
    #[doc = "Sum of transistor channel footprints (`L * W`) in nm^2."]
    pub transistor_channel_area_nm2: f64,
    #[doc = "Total drawn active diffusion area in nm^2."]
    pub active_diffusion_area_nm2: f64,
    #[doc = "Drawn via counts across V0, V1, and V2."]
    pub vias: ViaCounts,
    #[doc = "Estimated total gate capacitance, fF."]
    pub gate_cap_ff: f64,
    #[doc = "Estimated signal M1 capacitance, fF."]
    pub m1_cap_ff: f64,
    #[doc = "Estimated M2 capacitance, fF."]
    pub m2_cap_ff: f64,
    #[doc = "Estimated M3 capacitance, fF."]
    pub m3_cap_ff: f64,
    #[doc = "Estimated middle-of-line (LIG + LISD) capacitance, fF."]
    pub mol_cap_ff: f64,
    #[doc = "Estimated via capacitance, fF."]
    pub via_cap_ff: f64,
    #[doc = "Total estimated interconnect + MOL + via capacitance, fF."]
    pub metal_cap_ff: f64,
    #[doc = "Combined gate and metal parasitic capacitance, fF."]
    pub total_cap_ff: f64,
    #[doc = "Largest estimated single-net capacitance, fF."]
    pub max_net_cap_ff: f64,
    #[doc = "Per-net estimated capacitance (gate + routed metal/vias), fF."]
    pub net_caps_ff: BTreeMap<String, f64>,
}

#[doc = "Deterministic DRC and parasitic-budget verification report."]
#[derive(Debug, Clone, PartialEq)]
pub struct DrcBudgetReport {
    #[doc = "Cell geometry and parasitic summary."]
    pub summary: CellSummary,
    #[doc = "Sorted DRC and budget violations (empty when clean)."]
    pub violations: Vec<DrcViolation>,
}

impl DrcBudgetReport {
    #[doc = "True when zero DRC and budget violations were found."]
    pub fn is_clean(&self) -> bool {
        self.violations.is_empty()
    }

    #[doc = "Number of violations matching `kind`."]
    pub fn count_kind(&self, kind: DrcViolationKind) -> usize {
        self.violations.iter().filter(|v| v.kind == kind).count()
    }

    #[doc = "Return `Ok(self)` if clean, or a deterministic multi-line error summary."]
    pub fn into_result(self) -> Result<DrcBudgetReport, String> {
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

pub(crate) fn is_power_rail(layout: &Layout, rect: &Rect) -> bool {
    rect.x0 == 0 && rect.x1 == layout.width && rect.w() > rect.h()
}

fn max_preserving_nan(iter: impl Iterator<Item = f64>) -> f64 {
    iter.fold(0.0_f64, |acc, v| {
        if acc.is_nan() || v.is_nan() {
            f64::NAN
        } else if v > acc {
            v
        } else {
            acc
        }
    })
}

#[doc = "Run pure-Rust rule-parameterized geometry DRC checks on a [`Layout`]."]
pub fn check_layout_drc(layout: &Layout, r: &Rules) -> Vec<DrcViolation> {
    let mut violations = Vec::new();
    run_layout_drc(layout, r, &mut violations);
    violations.sort();
    violations.dedup();
    violations
}

#[doc = "Compute deterministic bounding-box, area, and parasitic capacitance metrics for `g`."]
pub fn summarize_generated(g: &Generated, r: &Rules, model: &ParasiticModel) -> CellSummary {
    let l = &r.layers;
    let layout = &g.layout;
    let width_nm = r.dbu.nm(layout.width.max(0));
    let height_nm = r.dbu.nm(layout.height.max(0));
    let area_um2 = width_nm * height_nm * 1e-6;
    let transistor_count = g.schematic.fets.len();
    let nmos_count = g.schematic.fets.iter().filter(|f| f.nmos).count();
    let pmos_count = transistor_count - nmos_count;
    let transistor_channel_area_nm2 =
        transistor_count as f64 * r.dbu.nm(r.gate_l.max(0)) * r.dbu.nm(r.fin_w_per_fin.max(0));
    let active_diffusion_area_nm2: f64 = layout
        .on(l.active)
        .map(|s| r.dbu.nm(s.w().max(0)) * r.dbu.nm(s.h().max(0)))
        .sum();
    let vias = ViaCounts {
        v0: layout.on(l.v0).count(),
        v1: layout.on(l.v1).count(),
        v2: layout.on(l.v2).count(),
    };
    let lig_len: f64 = layout.on(l.lig).map(|s| rect_len_um(r, s)).sum();
    let lisd_len: f64 = layout.on(l.lisd).map(|s| rect_len_um(r, s)).sum();
    let m1_len: f64 = layout
        .on(l.m1)
        .filter(|s| !is_power_rail(layout, s))
        .map(|s| rect_len_um(r, s))
        .sum();
    let m2_len: f64 = layout.on(l.m2).map(|s| rect_len_um(r, s)).sum();
    let m3_len: f64 = layout.on(l.m3).map(|s| rect_len_um(r, s)).sum();

    let gate_cap_ff = transistor_count as f64 * model.gate_cap_per_fin_ff;
    let m1_cap_ff = m1_len * model.m1_c_per_um_ff;
    let m2_cap_ff = m2_len * model.m2_c_per_um_ff;
    let m3_cap_ff = m3_len * model.m3_c_per_um_ff;
    let mol_cap_ff = lig_len * model.lig_c_per_um_ff + lisd_len * model.lisd_c_per_um_ff;
    let via_cap_ff = vias.total() as f64 * model.via_cap_ff;
    let metal_cap_ff = m1_cap_ff + m2_cap_ff + m3_cap_ff + mol_cap_ff + via_cap_ff;
    let total_cap_ff = gate_cap_ff + metal_cap_ff;

    let mut net_caps_ff: BTreeMap<String, f64> = BTreeMap::new();
    for f in &g.schematic.fets {
        *net_caps_ff.entry(f.g.clone()).or_insert(0.0) += model.gate_cap_per_fin_ff;
    }
    for a in &g.routing.accesses {
        let e = net_caps_ff.entry(a.net.clone()).or_insert(0.0);
        *e += rect_len_um(r, &a.shapes.m1) * model.m1_c_per_um_ff + 2.0 * model.via_cap_ff;
        if let Some(lig) = a.shapes.lig {
            *e += rect_len_um(r, &lig) * model.lig_c_per_um_ff;
        }
    }
    for (net, segs) in &g.routing.segments {
        let e = net_caps_ff.entry(net.clone()).or_insert(0.0);
        for seg in segs {
            *e += rect_len_um(r, seg) * model.m2_c_per_um_ff;
        }
    }
    for (net, bridges) in &g.routing.bridges {
        let e = net_caps_ff.entry(net.clone()).or_insert(0.0);
        for b in bridges {
            *e +=
                rect_len_um(r, &b.m3) * model.m3_c_per_um_ff + b.v2.len() as f64 * model.via_cap_ff;
        }
    }
    let max_net_cap_ff = max_preserving_nan(net_caps_ff.values().copied());

    CellSummary {
        cell_name: layout.name.clone(),
        bbox_du: Rect::new(0, 0, layout.width.max(0), layout.height.max(0)),
        width_nm,
        height_nm,
        area_um2,
        width_cpp: if r.cpp > 0 { layout.width / r.cpp } else { 0 },
        rows: g.rows,
        transistor_count,
        nmos_count,
        pmos_count,
        transistor_channel_area_nm2,
        active_diffusion_area_nm2,
        vias,
        gate_cap_ff,
        m1_cap_ff,
        m2_cap_ff,
        m3_cap_ff,
        mol_cap_ff,
        via_cap_ff,
        metal_cap_ff,
        total_cap_ff,
        max_net_cap_ff,
        net_caps_ff,
    }
}

fn validate_model(model: &ParasiticModel, violations: &mut Vec<DrcViolation>) {
    let fields: [(&str, f64); 7] = [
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
            violations.push(DrcViolation {
                kind: DrcViolationKind::BudgetExceeded,
                rule: "MODEL.PARAM".to_string(),
                detail: format!("invalid parasitic coefficient {name}={val} (must be finite >= 0)"),
            });
        }
    }
}

fn check_budget_limits(
    s: &CellSummary,
    budget: &ParasiticBudget,
    violations: &mut Vec<DrcViolation>,
) {
    let check_max =
        |rule: &str, actual: f64, limit: Option<f64>, unit: &str, out: &mut Vec<DrcViolation>| {
            if !actual.is_finite() || actual < 0.0 {
                out.push(DrcViolation {
                    kind: DrcViolationKind::BudgetExceeded,
                    rule: rule.to_string(),
                    detail: format!("non-finite or negative metric {actual} {unit}"),
                });
                return;
            }
            if let Some(lim) = limit {
                if !lim.is_finite() || lim < 0.0 {
                    out.push(DrcViolation {
                        kind: DrcViolationKind::BudgetExceeded,
                        rule: rule.to_string(),
                        detail: format!("invalid budget limit {lim} {unit} (must be finite >= 0)"),
                    });
                } else if actual > lim {
                    out.push(DrcViolation {
                        kind: DrcViolationKind::BudgetExceeded,
                        rule: rule.to_string(),
                        detail: format!("{actual:.4} {unit} exceeds budget {lim:.4} {unit}"),
                    });
                }
            }
        };
    check_max(
        "BUDGET.AREA",
        s.area_um2,
        budget.max_area_um2,
        "um^2",
        violations,
    );
    check_max(
        "BUDGET.GATE_CAP",
        s.gate_cap_ff,
        budget.max_gate_cap_ff,
        "fF",
        violations,
    );
    check_max(
        "BUDGET.METAL_CAP",
        s.metal_cap_ff,
        budget.max_metal_cap_ff,
        "fF",
        violations,
    );
    check_max(
        "BUDGET.TOTAL_CAP",
        s.total_cap_ff,
        budget.max_total_cap_ff,
        "fF",
        violations,
    );
    check_max(
        "BUDGET.NET_CAP",
        s.max_net_cap_ff,
        budget.max_net_cap_ff,
        "fF",
        violations,
    );
}

#[doc = "Run pure-Rust DRC, connectivity, followpin, and parasitic-budget verification on `g`."]
pub fn check_generated(
    g: &Generated,
    r: &Rules,
    model: &ParasiticModel,
    budget: &ParasiticBudget,
) -> DrcBudgetReport {
    let summary = summarize_generated(g, r, model);
    let mut violations = Vec::new();
    validate_model(model, &mut violations);
    run_layout_drc(&g.layout, r, &mut violations);
    for rect in g.near_followpins(r) {
        violations.push(DrcViolation {
            kind: DrcViolationKind::FollowpinClearance,
            rule: "M2.FOLLOWPIN".to_string(),
            detail: format!("M2 shape {rect:?} encroaches on power-grid followpin"),
        });
    }
    if let Err(err) = g.connected(r) {
        violations.push(DrcViolation {
            kind: DrcViolationKind::ShortOrOpen,
            rule: "CONNECT".to_string(),
            detail: err,
        });
    }
    check_budget_limits(&summary, budget, &mut violations);
    violations.sort();
    violations.dedup();
    DrcBudgetReport {
        summary,
        violations,
    }
}

#[cfg(test)]
#[path = "drc_budget_tests.rs"]
mod tests;
