//! Distributed-RC Elmore delay extraction, inter-phase skew computation, and
//! fail-closed adiabatic clock-tree signoff.

use super::router::{ClockEdge, ClockMetal, PhaseClockTree, RoutedClockTree, check_clock_tree_drc};
use super::{
    CLOCK_TREE_DELAY_MODEL, CLOCK_TREE_PROVENANCE, CLOCK_TREE_SCHEMA_VERSION, ClockFamily,
    ClockTreeError, ClockTreeSpec, SignoffStatus,
};
use crate::drc_budget::DrcViolation;
use crate::rules::Rules;

/// Extracted wirelength, lumped RC, and distributed Elmore delay metrics for one phase.
#[derive(Debug, Clone, PartialEq)]
pub struct PhaseElmoreMetrics {
    /// Zero-based phase index (`0..phase_count`).
    pub phase_index: usize,
    /// Canonical phase net name (`ph1..ph8`).
    pub name: String,
    /// Total routed centerline wirelength across `M4` and `M5`, nanometres.
    pub total_wirelength_nm: f64,
    /// Total routed centerline wirelength across `M4` and `M5`, micrometres.
    pub total_wirelength_um: f64,
    /// Total routed `M4` wirelength, micrometres.
    pub m4_wirelength_um: f64,
    /// Total routed `M5` wirelength, micrometres.
    pub m5_wirelength_um: f64,
    /// Total `V4` via count along this phase's H-tree.
    pub via_count: usize,
    /// Sum of all wire and via segment resistances across the tree `R_clk`, ohms.
    pub r_clk_ohm: f64,
    /// Total interconnect capacitance `C_wire`, farads.
    pub c_wire_f: f64,
    /// Total leaf pin load capacitance `C_leaf_total`, farads.
    pub c_leaf_total_f: f64,
    /// Total phase capacitance `C_clk = C_wire + C_leaf_total`, farads.
    pub c_clk_f: f64,
    /// Worst-case root-to-leaf distributed Elmore delay `tau_elmore`, seconds.
    pub tau_elmore_s: f64,
    /// Minimum root-to-leaf distributed Elmore delay across leaves, seconds.
    pub tau_min_s: f64,
    /// Intra-phase leaf-to-leaf skew `tau_elmore - tau_min`, seconds.
    pub intra_phase_skew_s: f64,
    /// Individual root-to-leaf Elmore delays in leaf order, seconds.
    pub leaf_delays_s: Vec<f64>,
}

/// Complete physical DRC and Elmore delay/skew signoff report for a clock H-tree.
#[derive(Debug, Clone, PartialEq)]
pub struct ClockTreeSignoff {
    /// Canonical JSON schema version (`"1.0.0"`).
    pub schema_version: &'static str,
    /// Analytical timing model identifier (`"analytical_elmore_pi"`).
    pub delay_model: &'static str,
    /// Calibration provenance badge (`"[I] UNCALIBRATED"`).
    pub provenance: &'static str,
    /// Clock network identifier.
    pub name: String,
    /// Clock family (`Lal2` or `S2lal`).
    pub family: ClockFamily,
    /// Macro grid rows.
    pub rows: usize,
    /// Macro grid columns.
    pub cols: usize,
    /// Floorplan width in nanometres.
    pub width_nm: f64,
    /// Floorplan height in nanometres.
    pub height_nm: f64,
    /// Adiabatic power-clock ramp time `t_ramp_s`, seconds.
    pub t_ramp_s: f64,
    /// Maximum allowed Elmore delay (`max_elmore_fraction * t_ramp_s`), seconds.
    pub max_elmore_s: f64,
    /// Maximum allowed inter-phase skew `delta_tau_max`, seconds.
    pub max_skew_s: f64,
    /// Per-phase extracted wirelength, RC, and Elmore metrics.
    pub phases: Vec<PhaseElmoreMetrics>,
    /// Worst-case root-to-leaf Elmore delay across all phases, seconds.
    pub worst_tau_elmore_s: f64,
    /// Smallest root-to-leaf Elmore delay across all phases and leaves, seconds.
    pub min_tau_elmore_s: f64,
    /// Maximum global leaf-to-leaf skew `max(tau_elmore) - min(tau_min)`, seconds.
    pub delta_tau_max_s: f64,
    /// Sorted list of upper-metal DRC violations (empty on a clean layout).
    pub drc_violations: Vec<DrcViolation>,
    /// Human-readable signoff failure reasons (empty when [`SignoffStatus::Pass`]).
    pub failure_reasons: Vec<String>,
    /// Final fail-closed signoff verdict.
    pub status: SignoffStatus,
}

impl ClockTreeSignoff {
    /// True iff signoff passed all DRC, Elmore delay, and skew criteria.
    pub const fn is_pass(&self) -> bool {
        self.status.is_pass()
    }
}

/// Shared centreline length (µm), wire and downstream via resistances (Ω),
/// and wire capacitance (F) for timing and distributed netlist extraction.
pub(crate) fn edge_rc(edge: &ClockEdge, spec: &ClockTreeSpec, r: &Rules) -> (f64, f64, f64, f64) {
    let length = r.dbu.nm(edge.length_du) * 1e-3;
    let width = r.dbu.nm(edge.width_du) * 1e-3;
    let (sheet, fringe) = match edge.metal {
        ClockMetal::M4 => (spec.m4_r_sq_ohm, spec.m4_c_per_um_f),
        ClockMetal::M5 => (spec.m5_r_sq_ohm, spec.m5_c_per_um_f),
    };
    let via = if edge.downstream_via {
        spec.r_via_ohm
    } else {
        0.0
    };
    (length, sheet * (length / width), via, length * fringe)
}

fn analyze_phase(
    phase: &PhaseClockTree,
    spec: &ClockTreeSpec,
    r: &Rules,
) -> Result<PhaseElmoreMetrics, ClockTreeError> {
    let n = phase.node_count;
    if n == 0 || phase.leaves.is_empty() {
        return Err(ClockTreeError::InvalidGeometry(format!(
            "phase {} has empty RC tree or zero leaves",
            phase.name
        )));
    }

    let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut parent_count = vec![0usize; n];
    for (edge_idx, edge) in phase.edges.iter().enumerate() {
        if edge.parent >= n || edge.child >= n || edge.parent == edge.child {
            return Err(ClockTreeError::InvalidGeometry(format!(
                "phase {} edge {edge_idx} has invalid endpoints ({} -> {})",
                phase.name, edge.parent, edge.child
            )));
        }
        if edge.length_du < 0 || edge.width_du <= 0 {
            return Err(ClockTreeError::InvalidGeometry(format!(
                "phase {} edge {edge_idx} has negative length or non-positive width",
                phase.name
            )));
        }
        children[edge.parent].push(edge_idx);
        parent_count[edge.child] += 1;
    }
    if parent_count[0] != 0 || parent_count[1..].iter().any(|&c| c != 1) {
        return Err(ClockTreeError::InvalidGeometry(format!(
            "phase {} edges do not form a single tree rooted at node 0",
            phase.name
        )));
    }

    let mut order = Vec::with_capacity(n);
    let mut stack = vec![0usize];
    let mut visited = vec![false; n];
    while let Some(u) = stack.pop() {
        if visited[u] {
            return Err(ClockTreeError::InvalidGeometry(format!(
                "phase {} RC graph contains a cycle",
                phase.name
            )));
        }
        visited[u] = true;
        order.push(u);
        for &ei in &children[u] {
            stack.push(phase.edges[ei].child);
        }
    }
    if order.len() != n {
        return Err(ClockTreeError::InvalidGeometry(format!(
            "phase {} RC tree is disconnected ({} of {n} nodes reachable)",
            phase.name,
            order.len()
        )));
    }

    let mut pin_cap_f = vec![0.0_f64; n];
    let mut c_leaf_total_f = 0.0_f64;
    for leaf in &phase.leaves {
        if leaf.node_id >= n {
            return Err(ClockTreeError::InvalidGeometry(format!(
                "phase {} leaf node {} out of range",
                phase.name, leaf.node_id
            )));
        }
        if !leaf.cap_f.is_finite() || leaf.cap_f <= 0.0 {
            return Err(ClockTreeError::InvalidParameter {
                field: "leaf_cap_f",
                detail: format!(
                    "phase {} leaf ({},{}) has invalid cap {}",
                    phase.name, leaf.row, leaf.col, leaf.cap_f
                ),
            });
        }
        pin_cap_f[leaf.node_id] += leaf.cap_f;
        c_leaf_total_f += leaf.cap_f;
    }

    let mut edge_r_wire = Vec::with_capacity(phase.edges.len());
    let mut edge_r_via = Vec::with_capacity(phase.edges.len());
    let mut edge_c_wire = Vec::with_capacity(phase.edges.len());
    let mut m4_um = 0.0_f64;
    let mut m5_um = 0.0_f64;
    let mut r_clk_ohm = 0.0_f64;
    let mut c_wire_f = 0.0_f64;

    for edge in &phase.edges {
        let (len_um, rw, rv, cw) = edge_rc(edge, spec, r);
        match edge.metal {
            ClockMetal::M4 => m4_um += len_um,
            ClockMetal::M5 => m5_um += len_um,
        }
        r_clk_ohm += rw + rv;
        c_wire_f += cw;
        edge_r_wire.push(rw);
        edge_r_via.push(rv);
        edge_c_wire.push(cw);
    }

    let mut c_sub = pin_cap_f;
    for &u in order.iter().rev() {
        let mut total = c_sub[u];
        for &ei in &children[u] {
            let v = phase.edges[ei].child;
            total += edge_c_wire[ei] + c_sub[v];
        }
        c_sub[u] = total;
    }

    let mut tau = vec![0.0_f64; n];
    for &u in &order {
        let tu = tau[u];
        for &ei in &children[u] {
            let v = phase.edges[ei].child;
            let cv = c_sub[v];
            let dt = edge_r_wire[ei] * (0.5 * edge_c_wire[ei] + cv) + edge_r_via[ei] * cv;
            tau[v] = tu + dt;
        }
    }

    let mut leaf_delays_s = Vec::with_capacity(phase.leaves.len());
    let mut tau_elmore_s = 0.0_f64;
    let mut tau_min_s = f64::INFINITY;
    for leaf in &phase.leaves {
        let d = tau[leaf.node_id];
        leaf_delays_s.push(d);
        if d > tau_elmore_s {
            tau_elmore_s = d;
        }
        if d < tau_min_s {
            tau_min_s = d;
        }
    }

    let total_wirelength_um = m4_um + m5_um;
    let total_wirelength_nm = total_wirelength_um * 1e3;
    let c_clk_f = c_wire_f + c_leaf_total_f;
    let intra_phase_skew_s = (tau_elmore_s - tau_min_s).max(0.0);

    Ok(PhaseElmoreMetrics {
        phase_index: phase.phase_index,
        name: phase.name.clone(),
        total_wirelength_nm,
        total_wirelength_um,
        m4_wirelength_um: m4_um,
        m5_wirelength_um: m5_um,
        via_count: phase.v4_rects.len(),
        r_clk_ohm,
        c_wire_f,
        c_leaf_total_f,
        c_clk_f,
        tau_elmore_s,
        tau_min_s,
        intra_phase_skew_s,
        leaf_delays_s,
    })
}

/// Verify upper-metal DRC, distributed-RC Elmore delay, and inter-phase skew signoff.
pub fn verify_clock_tree(
    tree: &RoutedClockTree,
    spec: &ClockTreeSpec,
    r: &Rules,
) -> Result<ClockTreeSignoff, ClockTreeError> {
    spec.validate(r)?;
    if tree.family != spec.family {
        return Err(ClockTreeError::InvalidGeometry(format!(
            "routed tree family {} does not match spec family {}",
            tree.family.as_str(),
            spec.family.as_str()
        )));
    }
    if tree.rows != spec.rows || tree.cols != spec.cols {
        return Err(ClockTreeError::InvalidGeometry(format!(
            "routed tree grid {}x{} does not match spec grid {}x{}",
            tree.rows, tree.cols, spec.rows, spec.cols
        )));
    }
    if tree.phases.len() != spec.family.phase_count() {
        return Err(ClockTreeError::InvalidGeometry(format!(
            "routed tree has {} phases, expected {}",
            tree.phases.len(),
            spec.family.phase_count()
        )));
    }
    let expected_leaves = spec.rows.saturating_mul(spec.cols);
    for ph in &tree.phases {
        if ph.leaves.len() != expected_leaves {
            return Err(ClockTreeError::InvalidGeometry(format!(
                "phase {} has {} leaves, expected {}",
                ph.name,
                ph.leaves.len(),
                expected_leaves
            )));
        }
    }
    let drc_violations = check_clock_tree_drc(tree, spec, r);
    let mut phases = Vec::with_capacity(tree.phases.len());
    for ph in &tree.phases {
        phases.push(analyze_phase(ph, spec, r)?);
    }

    let mut worst_tau_elmore_s = 0.0_f64;
    let mut min_tau_elmore_s = f64::INFINITY;
    let mut worst_intra_phase_skew_s = 0.0_f64;
    for pm in &phases {
        if pm.tau_elmore_s > worst_tau_elmore_s {
            worst_tau_elmore_s = pm.tau_elmore_s;
        }
        if pm.tau_min_s < min_tau_elmore_s {
            min_tau_elmore_s = pm.tau_min_s;
        }
        if pm.intra_phase_skew_s > worst_intra_phase_skew_s {
            worst_intra_phase_skew_s = pm.intra_phase_skew_s;
        }
    }
    let delta_tau_max_s = (worst_tau_elmore_s - min_tau_elmore_s).max(0.0);
    let max_elmore_s = spec.max_elmore_fraction * spec.t_ramp_s;

    let mut failure_reasons = Vec::new();
    if !drc_violations.is_empty() {
        failure_reasons.push(format!(
            "{} upper-metal DRC violation(s) detected",
            drc_violations.len()
        ));
    }
    let all_finite = phases.iter().all(|pm| {
        pm.total_wirelength_nm.is_finite()
            && pm.r_clk_ohm.is_finite()
            && pm.c_clk_f.is_finite()
            && pm.tau_elmore_s.is_finite()
            && pm.tau_min_s.is_finite()
            && pm.intra_phase_skew_s.is_finite()
    }) && worst_tau_elmore_s.is_finite()
        && min_tau_elmore_s.is_finite()
        && worst_intra_phase_skew_s.is_finite()
        && delta_tau_max_s.is_finite()
        && max_elmore_s.is_finite();
    if !all_finite {
        failure_reasons.push("non-finite RC or Elmore metric encountered".to_string());
    }
    if !worst_tau_elmore_s.is_finite() || worst_tau_elmore_s > max_elmore_s {
        failure_reasons.push(format!(
            "worst Elmore delay {:.4e} s exceeds ramp budget {:.4e} s ({:.2}% of t_ramp)",
            worst_tau_elmore_s,
            max_elmore_s,
            spec.max_elmore_fraction * 100.0
        ));
    }
    if !delta_tau_max_s.is_finite() || delta_tau_max_s > spec.max_skew_s {
        failure_reasons.push(format!(
            "inter-phase skew (leaf-to-leaf) {:.4e} s exceeds max_skew_s {:.4e} s",
            delta_tau_max_s, spec.max_skew_s
        ));
    }
    if !worst_intra_phase_skew_s.is_finite() || worst_intra_phase_skew_s > spec.max_skew_s {
        failure_reasons.push(format!(
            "intra-phase skew {:.4e} s exceeds max_skew_s {:.4e} s",
            worst_intra_phase_skew_s, spec.max_skew_s
        ));
    }

    let status = if failure_reasons.is_empty() {
        SignoffStatus::Pass
    } else {
        SignoffStatus::Fail
    };

    Ok(ClockTreeSignoff {
        schema_version: CLOCK_TREE_SCHEMA_VERSION,
        delay_model: CLOCK_TREE_DELAY_MODEL,
        provenance: CLOCK_TREE_PROVENANCE,
        name: tree.name.clone(),
        family: tree.family,
        rows: tree.rows,
        cols: tree.cols,
        width_nm: r.dbu.nm(tree.width_du),
        height_nm: r.dbu.nm(tree.height_du),
        t_ramp_s: spec.t_ramp_s,
        max_elmore_s,
        max_skew_s: spec.max_skew_s,
        phases,
        worst_tau_elmore_s,
        min_tau_elmore_s,
        delta_tau_max_s,
        drc_violations,
        failure_reasons,
        status,
    })
}
