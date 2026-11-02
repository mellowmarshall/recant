//! Park-at-Peak retention: switch feedthrough, leakage droop and reconnection spark (#2 §4.2).

/// Instantaneous voltage drop on a parked node when its isolation switch turns off:
/// `V_ctrl·C_ov/(C_ov + C_node) + Q_ch/(2·(C_ov + C_node))`.
///
/// The coupled charge does not depend on how slowly the control strobe ramps.
pub fn feedthrough_drop_v(
    ctrl_swing_v: f64,
    overlap_f: f64,
    node_f: f64,
    channel_charge_c: f64,
) -> f64 {
    let total = overlap_f + node_f;
    ctrl_swing_v * overlap_f / total + channel_charge_c / (2.0 * total)
}

/// Droop from leakage while parked: `ΔV = I_leak·t / C`.
pub fn leakage_droop_v(leakage_a: f64, park_time_s: f64, node_f: f64) -> f64 {
    leakage_a * park_time_s / node_f
}

/// Energy dissipated when a node that drifted by `ΔV` reconnects: `½·C·ΔV²`.
pub fn reconnection_spark_j(node_f: f64, delta_v: f64) -> f64 {
    0.5 * node_f * delta_v * delta_v
}

/// The idle-cycle range over which parking a bank pays (#2 §4.2): parking
/// for `N` cycles at frequency `f` saves the tank loss `N·π/(4Q)·C·Vdd²` and
/// costs the control energy plus the reconnection spark
/// `½·C·(ΔV_ft,residual + I_leak·N/(f·C))²`. The park time grows with `N`, so
/// the spark grows as `N²`: parking pays strictly between the two roots of
/// the quadratic, if it has real ones. `None` if it never pays. It pays only
/// if epoch retuning removes the parked capacitance from the tank, and the
/// data must still be within its retention margin at the upper end (see
/// [`leakage_droop_v`]).
pub fn park_pays_cycles(
    ctrl_j: f64,
    bank_f: f64,
    vdd_v: f64,
    q_eff: f64,
    residual_ft_v: f64,
    leakage_a: f64,
    frequency_hz: f64,
) -> Option<(f64, f64)> {
    let saved = std::f64::consts::PI / (4.0 * q_eff) * bank_f * vdd_v * vdd_v;
    let k = leakage_a / (frequency_hz * bank_f);
    // cost − saving = a·N² + b·N + c
    let a = 0.5 * bank_f * k * k;
    let b = bank_f * residual_ft_v * k - saved;
    let c = ctrl_j + 0.5 * bank_f * residual_ft_v * residual_ft_v;
    if a == 0.0 {
        return (b < 0.0).then(|| (-c / b, f64::INFINITY));
    }
    let disc = b * b - 4.0 * a * c;
    if disc <= 0.0 {
        return None;
    }
    // −b + r has no cancellation where parking can pay (b < 0); the lower
    // root comes from the product of the roots, c/a
    let up = -b + disc.sqrt();
    (up > 0.0).then(|| ((2.0 * c / up).max(0.0), up / (2.0 * a)))
}
