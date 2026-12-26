#![doc = "Distributed clock extraction with the clock router's sheet and fringe model."]

use super::{FullDieError, MetalShape, UmRect};
use crate::clock_tree::elmore::edge_rc;
use crate::clock_tree::{ClockTreeSpec, RoutedClockTree, SignoffStatus, verify_clock_tree};
use crate::rules::Rules;
use crate::shapes::Rect;

/// A series element between two nodes. Wires have two equal shunts.
/// A via is purely resistive and follows the wire's downstream shunt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PiSegment {
    /// Upstream node number, with zero denoting the phase input.
    pub from: usize,
    /// Downstream node number.
    pub to: usize,
    /// Wire or via resistance in Ω.
    pub r_ohm: f64,
    /// Capacitance to reference at each end, in fF. Zero for vias.
    pub half_c_ff: f64,
}

/// One phase routed once for both schedules.
#[derive(Clone, Debug, PartialEq)]
pub struct PhaseNetwork {
    /// Phase input pin.
    pub name: String,
    /// Global drawn shapes.
    pub metal: Vec<MetalShape>,
    /// Global node coordinates indexed by segment endpoint.
    pub nodes_um: Vec<(f64, f64)>,
    /// Distributed network, including the input via.
    pub segments: Vec<PiSegment>,
    /// Terminal node numbers in grid order.
    pub taps: Vec<usize>,
}

/// Phase metrics for one tap assignment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhaseExtraction {
    /// Load at each terminal in fF.
    pub tap_ff: f64,
    /// Sum over all wires and vias in Ω.
    pub r_ohm: f64,
    /// Sum over both shunts of every wire in fF.
    pub wire_ff: f64,
    /// Wire and all terminal loads in fF.
    pub effective_ff: f64,
    /// Latest leaf arrival in ps.
    pub elmore_ps: f64,
}

/// Comparison metrics within one synchronous island.
#[derive(Clone, Debug, PartialEq)]
pub struct IslandExtraction {
    /// In phase order.
    pub phases: Vec<PhaseExtraction>,
    /// Population variance of effective phase capacitance, in fF².
    pub variance_ff2: f64,
    /// Latest minus earliest leaf arrival, in ps.
    pub skew_ps: f64,
    /// Latest arrival across phases, in ps.
    pub worst_elmore_ps: f64,
    /// Includes the clock model's ramp and skew budgets.
    pub timing: SignoffStatus,
}

pub(super) fn networks(
    tree: &RoutedClockTree,
    spec: &ClockTreeSpec,
    r: &Rules,
    core: Rect,
) -> Result<Vec<PhaseNetwork>, FullDieError> {
    let um = |v| r.dbu.nm(v) * 1e-3;
    let (x, y) = (core.x0 as f64, core.y0 as f64);
    let point = |(a, b)| (x + um(a), y + um(b));
    let mut networks = Vec::new();
    for p in &tree.phases {
        let mut metal = Vec::new();
        for (layer, rects) in [
            ("M4", &p.m4_rects),
            ("M5", &p.m5_rects),
            ("V4", &p.v4_rects),
        ] {
            for m in rects {
                let (x0, y0) = point((m.x0, m.y0));
                let (x1, y1) = point((m.x1, m.y1));
                metal.push(MetalShape {
                    layer,
                    bounds: UmRect { x0, y0, x1, y1 },
                });
            }
        }
        let mut nodes_um = vec![point(p.root_du); p.node_count];
        let mut segments = Vec::new();
        for e in &p.edges {
            let (_, wire, via, cap) = edge_rc(e, spec, r);
            nodes_um[e.parent] = point(e.start_du);
            nodes_um[e.child] = point(e.end_du);
            let mut from = e.parent;
            if e.length_du > 0 {
                let to = if e.downstream_via {
                    nodes_um.push(point(e.end_du));
                    nodes_um.len() - 1
                } else {
                    e.child
                };
                segments.push(PiSegment {
                    from,
                    to,
                    r_ohm: wire,
                    half_c_ff: cap * 1e15 / 2.0,
                });
                from = to;
            }
            if e.downstream_via {
                segments.push(PiSegment {
                    from,
                    to: e.child,
                    r_ohm: via,
                    half_c_ff: 0.0,
                });
            }
        }
        if segments.len() + 1 != nodes_um.len()
            || segments.iter().any(|e| {
                !e.r_ohm.is_finite()
                    || e.r_ohm <= 0.0
                    || !e.half_c_ff.is_finite()
                    || e.half_c_ff < 0.0
            })
        {
            return Err(FullDieError::Invalid("invalid distributed network".into()));
        }
        networks.push(PhaseNetwork {
            name: p.name.clone(),
            metal,
            nodes_um,
            segments,
            taps: p.leaves.iter().map(|l| l.node_id).collect(),
        });
    }
    Ok(networks)
}

pub(super) fn schedule(
    tree: &mut RoutedClockTree,
    spec: &ClockTreeSpec,
    r: &Rules,
    loads: &[f64],
) -> Result<IslandExtraction, FullDieError> {
    if loads.len() != tree.phases.len() {
        return Err(FullDieError::Invalid(format!(
            "phase count mismatch on {}",
            spec.name
        )));
    }
    for (phase, &load) in tree.phases.iter_mut().zip(loads) {
        for tap in &mut phase.leaves {
            tap.cap_f = load * 1e-15;
        }
    }
    let result = verify_clock_tree(tree, spec, r)?;
    if !result.drc_violations.is_empty() {
        return Err(FullDieError::Invalid(format!(
            "{} metal DRC: {:?}",
            spec.name, result.drc_violations
        )));
    }
    let mut phases = Vec::new();
    for (m, &tap_ff) in result.phases.iter().zip(loads) {
        let p = PhaseExtraction {
            tap_ff,
            r_ohm: m.r_clk_ohm,
            wire_ff: m.c_wire_f * 1e15,
            effective_ff: m.c_clk_f * 1e15,
            elmore_ps: m.tau_elmore_s * 1e12,
        };
        if ![p.tap_ff, p.r_ohm, p.wire_ff, p.effective_ff, p.elmore_ps]
            .iter()
            .all(|v| v.is_finite() && *v > 0.)
        {
            return Err(FullDieError::Invalid("invalid phase extraction".into()));
        }
        phases.push(p);
    }
    let count = phases.len() as f64;
    let origin = phases[0].effective_ff;
    let mean = origin + phases.iter().map(|p| p.effective_ff - origin).sum::<f64>() / count;
    let variance_ff2 = phases
        .iter()
        .map(|p| (p.effective_ff - mean).powi(2))
        .sum::<f64>()
        / count;
    let skew_ps = result.delta_tau_max_s * 1e12;
    if !variance_ff2.is_finite() || !skew_ps.is_finite() {
        return Err(FullDieError::Invalid("non-finite comparison metric".into()));
    }
    Ok(IslandExtraction {
        phases,
        variance_ff2,
        skew_ps,
        worst_elmore_ps: result.worst_tau_elmore_s * 1e12,
        timing: result.status,
    })
}
