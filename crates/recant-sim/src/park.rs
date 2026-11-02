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

/// Idle cycles above which parking a bank pays (#2 §4.2): the tank loss saved,
/// `N·π/(4Q)·C_bank·Vdd²`, must exceed the control energy plus the
/// reconnection spark `½·C_bank·(ΔV_ft,residual + I_leak·t_park/C_bank)²`.
/// It pays only if epoch retuning removes the parked capacitance from the tank.
pub fn park_break_even_cycles(
    ctrl_j: f64,
    bank_f: f64,
    vdd_v: f64,
    q_eff: f64,
    residual_ft_v: f64,
    leakage_a: f64,
    park_time_s: f64,
) -> f64 {
    let dv = residual_ft_v + leakage_a * park_time_s / bank_f;
    (ctrl_j + 0.5 * bank_f * dv * dv)
        / (std::f64::consts::PI / (4.0 * q_eff) * bank_f * vdd_v * vdd_v)
}
