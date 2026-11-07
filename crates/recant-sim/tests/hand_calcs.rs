//! Checks the analytic model against the hand calculations recorded in issue #2 and the
//! validated critique (#2 §9), and checks the closed-form energies against direct numerical
//! integration of I²R loss.

use recant_sim::advantage::{AdvantageInputs, iso_vdd_advantage, tank_limited_ceiling};
use recant_sim::park::{feedthrough_drop_v, leakage_droop_v, reconnection_spark_j};
use recant_sim::ramp::{XI_LINEAR, XI_SINE, resistive_loss_per_cycle_j};
use recant_sim::tank::{
    adler_lock_range_hz, delivery_path_q_limit, frequency_shift_for_capacitance_ratio,
    lc_frequency_hz, max_capacitance_variation, tank_loss_per_cycle_j,
};
use recant_sim::thermal::radiator_flux_w_per_m2;
use std::f64::consts::PI;

fn assert_close(actual: f64, expected: f64, rel: f64) {
    let err = ((actual - expected) / expected).abs();
    assert!(
        err <= rel,
        "actual {actual} expected {expected} (relative error {err} > {rel})"
    );
}

/// #2 §4.1 ceiling table at α_CMOS = 0.15, k_C = 2, Q = 100 (hand arithmetic, unrounded).
/// k_C = 2 is #2's pre-SPICE value, kept to check that record; the ASAP7
/// node's generated k_C and stage time constant enter through
/// `recant_sim::advantage::node_range` (#17).
#[test]
fn tank_limited_ceiling_table() {
    for (alpha_tank, m2, m1) in [
        (1.0, 4.775, 9.549),
        (0.5, 9.549, 19.099),
        (0.3, 15.915, 31.831),
    ] {
        assert_close(
            tank_limited_ceiling(0.15, 100.0, 2.0, 2.0, alpha_tank),
            m2,
            1e-3,
        );
        assert_close(
            tank_limited_ceiling(0.15, 100.0, 1.0, 2.0, alpha_tank),
            m1,
            1e-3,
        );
    }
}

/// With no resistive loss the full formula reduces to the ceiling.
#[test]
fn advantage_reduces_to_ceiling_without_resistive_loss() {
    let inputs = AdvantageInputs {
        alpha_cmos: 0.15,
        alpha_logic: 0.2,
        alpha_tank: 0.5,
        m_rev: 2.0,
        k_c: 2.0,
        xi: XI_SINE,
        rc_over_t_ramp: 0.0,
        q_eff: 100.0,
    };
    assert_close(
        iso_vdd_advantage(&inputs),
        tank_limited_ceiling(0.15, 100.0, 2.0, 2.0, 0.5),
        1e-12,
    );
    let lossy = AdvantageInputs {
        rc_over_t_ramp: 0.01,
        ..inputs
    };
    assert!(iso_vdd_advantage(&lossy) < iso_vdd_advantage(&inputs));
}

/// Critique §4.1: a 30% capacitance drop shifts the tank by +19.52%; Adler range is
/// ±100 kHz at 100 MHz, Q = 100, I_inj/I_osc = 0.2; allowed capacitance change ±0.2%.
#[test]
fn detuning_and_injection_lock() {
    assert_close(frequency_shift_for_capacitance_ratio(0.7), 0.1952, 0.001);
    let l = 1.0 / ((2.0 * PI * 100e6).powi(2) * 50e-12);
    assert_close(lc_frequency_hz(l, 50e-12), 100e6, 1e-12);
    assert_close(lc_frequency_hz(l, 35e-12) / 100e6 - 1.0, 0.1952, 0.001);
    assert_close(adler_lock_range_hz(100e6, 100.0, 0.2), 100e3, 1e-12);
    assert_close(max_capacitance_variation(100.0, 0.2), 0.002, 1e-12);
}

/// #2 §4.5: TinyTapeout-class pad path (500 Ω) with 10 pF caps Q at ~32 (1 MHz) and ~318 (100 kHz).
#[test]
fn delivery_path_q() {
    assert_close(delivery_path_q_limit(1e6, 500.0, 10e-12), 31.83, 0.001);
    assert_close(delivery_path_q_limit(100e3, 500.0, 10e-12), 318.3, 0.001);
}

/// Critique §4.2 table: feedthrough with C_ov only, leakage droop over 100 µs, spark energy.
#[test]
fn park_at_peak_ledger() {
    // (Vdd, C_node, C_ov, ΔV_ft, I_leak, ΔV_leak, E_spark)
    let rows = [
        (1.80, 10.0e-15, 1.00e-15, 0.1636, 1e-12, 10e-3, 133.88e-18), // sky130
        (0.45, 2.0e-15, 0.20e-15, 0.0409, 10e-15, 0.5e-3, 1.67e-18),  // 22FDX
        (0.50, 1.0e-15, 0.15e-15, 0.0652, 100e-15, 10e-3, 2.13e-18),  // ASAP7
    ];
    for (vdd, c_node, c_ov, dv_ft, i_leak, dv_leak, spark) in rows {
        let ft = feedthrough_drop_v(vdd, c_ov, c_node, 0.0);
        assert_close(ft, dv_ft, 0.001);
        assert_close(leakage_droop_v(i_leak, 100e-6, c_node), dv_leak, 1e-9);
        assert_close(reconnection_spark_j(c_node, ft), spark, 0.003);
    }
}

/// Channel charge adds Q_ch/(2(C_ov + C_node)): 1 fC into 11 fF adds 45.45 mV.
#[test]
fn feedthrough_channel_charge_term() {
    let without = feedthrough_drop_v(1.8, 1e-15, 10e-15, 0.0);
    let with = feedthrough_drop_v(1.8, 1e-15, 10e-15, 1e-15);
    assert_close(with - without, 0.04545, 1e-3);
}

/// #2 §1: one radiator face at 300 K, ε = 0.9, rejects about 413 W/m².
#[test]
fn radiator_flux() {
    assert_close(radiator_flux_w_per_m2(0.9, 300.0), 413.4, 0.001);
}

/// Tank loss: π·C·Vdd²/(4Q) equals the I²R loss in the tank ESR, integrated numerically
/// over one cycle of a 0 → Vdd sinusoid, with ESR r = 1/(ωCQ).
#[test]
fn tank_loss_matches_esr_integration() {
    let (c, vdd, q, f) = (50e-12, 0.7, 120.0, 200e6);
    let omega = 2.0 * PI * f;
    let r = 1.0 / (omega * c * q);
    let steps = 200_000;
    let dt = 1.0 / f / steps as f64;
    let energy: f64 = (0..steps)
        .map(|k| {
            let t = (k as f64 + 0.5) * dt;
            let current = c * (vdd / 2.0) * omega * (omega * t).cos();
            current * current * r * dt
        })
        .sum();
    assert_close(tank_loss_per_cycle_j(c, vdd, q), energy, 1e-6);
}

/// Resistive loss: 2ξ(RC/T)CVdd² with ξ = π²/8 equals the I²R loss of charging through R
/// with a raised-cosine ramp over T and recovering over T, integrated numerically.
#[test]
fn sine_ramp_loss_matches_integration() {
    let (r, c, t_ramp, vdd) = (6_000.0, 3.2e-15, 500e-12, 0.5);
    let steps = 200_000;
    let dt = t_ramp / steps as f64;
    let one_ramp: f64 = (0..steps)
        .map(|k| {
            let t = (k as f64 + 0.5) * dt;
            let current = c * (vdd / 2.0) * (PI / t_ramp) * (PI * t / t_ramp).sin();
            current * current * r * dt
        })
        .sum();
    assert_close(
        resistive_loss_per_cycle_j(XI_SINE, r, c, t_ramp, vdd),
        2.0 * one_ramp,
        1e-6,
    );
}

/// Linear ramp: constant current I = C·Vdd/T for time T dissipates I²RT = (RC/T)CVdd² per
/// transition, so 2(RC/T)CVdd² per cycle with ξ = 1.
#[test]
fn linear_ramp_loss_matches_constant_current() {
    let (r, c, t_ramp, vdd) = (6_000.0, 3.2e-15, 500e-12, 0.5);
    let current = c * vdd / t_ramp;
    let per_cycle = 2.0 * current * current * r * t_ramp;
    assert_close(
        resistive_loss_per_cycle_j(XI_LINEAR, r, c, t_ramp, vdd),
        per_cycle,
        1e-12,
    );
}
