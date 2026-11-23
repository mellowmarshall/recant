//! Orbital and 3D-stack scenario models (#2 §4.6, #40):
//!
//! 1. **Orbital SEU & parked retention** ([`critical_charge_c`],
//!    [`let_threshold_mev_cm2_per_mg`], [`parked_seu_and_scrub`]).
//! 2. **TID `V_t`-shift sweep vs. `#2 §4.4` conduction margin**
//!    ([`tid_conduction_sweep`], [`max_tid_shift_v`]).
//! 3. **Thermal metrics** ([`compare_thermal`]): orbital compute per radiator
//!    area and 3D-stack `W/cm²` per tier at matched throughput.
//!
//! 3D tier-to-tier power-clock delivery lives in [`crate::stack_3d`].
//!
//! All quantities use SI base units unless the identifier specifies otherwise.

use crate::thermal::radiator_flux_w_per_m2;

const ELEMENTARY_CHARGE_C: f64 = 1.602_176_634e-19;
const SI_IONIZATION_EV: f64 = 3.6;
const SI_DENSITY_MG_PER_CM3: f64 = 2_329.0;

/// Charge deposited per µm of silicon track per `MeV·cm²/mg` (`≈ 10.365 fC`).
pub const SI_CHARGE_PER_UM_PER_LET_C: f64 =
    (1.0e6 / SI_IONIZATION_EV) * ELEMENTARY_CHARGE_C * SI_DENSITY_MG_PER_CM3 * 1.0e-4;

/// Seconds in one solar day (`86,400 s`).
pub const SECONDS_PER_DAY: f64 = 86_400.0;

/// Critical charge of a floating parked storage node: `Q_crit = C_node · ΔV_tol`.
pub fn critical_charge_c(node_f: f64, v_tol_v: f64) -> f64 {
    node_f * v_tol_v
}

/// Silicon LET threshold (`MeV·cm²/mg`) to deposit `q_crit_c` over `collect_depth_um` (µm).
pub fn let_threshold_mev_cm2_per_mg(q_crit_c: f64, collect_depth_um: f64) -> f64 {
    q_crit_c / (collect_depth_um * SI_CHARGE_PER_UM_PER_LET_C)
}

/// Inputs for orbital SEU and ECC/scrubbing analysis (#2 §4.6).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeuInputs {
    /// Parked storage node capacitance, farads.
    pub node_f: f64,
    /// Voltage upset tolerance on the parked node, volts.
    pub v_tol_v: f64,
    /// Sensitive silicon charge-collection depth, µm.
    pub collect_depth_um: f64,
    /// Orbital particle flux above `LET_th`, particles/(cm²·s).
    pub flux_above_let_per_cm2_s: f64,
    /// Sensitive cross-section per stored bit, cm².
    pub sensitive_area_cm2: f64,
    /// Logical data bits per ECC word.
    pub data_bits_per_word: u32,
    /// ECC parity bits per word.
    pub parity_bits_per_word: u32,
    /// Scrubbing period, seconds.
    pub scrub_interval_s: f64,
    /// Power-clock frequency, hertz.
    pub clock_hz: f64,
    /// Static leakage power of one parked physical bit, watts.
    pub park_leak_w_per_bit: f64,
    /// Energy per physical bit for one scrub operation, joules.
    pub scrub_op_j_per_bit: f64,
    /// Energy per logical bit per cycle of an unparked static ring, joules.
    pub static_ring_j_per_bit_cycle: f64,
}

/// Outputs of [`parked_seu_and_scrub`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeuResult {
    /// Critical charge `Q_crit`, coulombs.
    pub q_crit_c: f64,
    /// Silicon threshold LET, `MeV·cm²/mg`.
    pub let_threshold_mev_cm2_per_mg: f64,
    /// Expected single-bit upsets per physical bit per day.
    pub upsets_per_bit_day: f64,
    /// Probability of `>= 2` upsets in one ECC word per scrub interval.
    pub double_bit_fail_prob_per_word_scrub: f64,
    /// ECC physical-bit overhead factor `(data + parity) / data`.
    pub ecc_overhead_factor: f64,
    /// Amortized scrub energy per physical bit per clock cycle, joules.
    pub scrub_j_per_bit_cycle: f64,
    /// Total parked + ECC + scrub retention power per logical bit, watts.
    pub parked_ecc_w_per_bit: f64,
    /// Unparked static retention ring power per logical bit, watts.
    pub static_ring_w_per_bit: f64,
    /// Ratio `parked_ecc_w_per_bit / static_ring_w_per_bit`.
    pub parked_to_static_power_ratio: f64,
}

/// Poisson `P(X >= 2)` for mean `mu >= 0`, cancellation-free for small `mu`.
fn poisson_ge_two(mu: f64) -> f64 {
    if mu <= 1.0e-4 {
        0.5 * mu * mu * (1.0 - (2.0 / 3.0) * mu + 0.25 * mu * mu)
    } else {
        1.0 - (1.0 + mu) * (-mu).exp()
    }
}

/// Evaluates parked dynamic-node SEU sensitivity and ECC/scrub power against an
/// unparked static retention ring.
pub fn parked_seu_and_scrub(inp: &SeuInputs) -> Result<SeuResult, &'static str> {
    if !(inp.node_f.is_finite() && inp.node_f > 0.0)
        || !(inp.v_tol_v.is_finite() && inp.v_tol_v > 0.0)
        || !(inp.collect_depth_um.is_finite() && inp.collect_depth_um > 0.0)
        || !(inp.flux_above_let_per_cm2_s.is_finite() && inp.flux_above_let_per_cm2_s >= 0.0)
        || !(inp.sensitive_area_cm2.is_finite() && inp.sensitive_area_cm2 >= 0.0)
        || inp.data_bits_per_word == 0
        || !(inp.scrub_interval_s.is_finite() && inp.scrub_interval_s > 0.0)
        || !(inp.clock_hz.is_finite() && inp.clock_hz > 0.0)
        || !(inp.park_leak_w_per_bit.is_finite() && inp.park_leak_w_per_bit >= 0.0)
        || !(inp.scrub_op_j_per_bit.is_finite() && inp.scrub_op_j_per_bit >= 0.0)
        || !(inp.static_ring_j_per_bit_cycle.is_finite() && inp.static_ring_j_per_bit_cycle > 0.0)
    {
        return Err("invalid SEU scenario input");
    }
    let q_crit_c = critical_charge_c(inp.node_f, inp.v_tol_v);
    let let_th = let_threshold_mev_cm2_per_mg(q_crit_c, inp.collect_depth_um);
    let lambda_bit_s = inp.flux_above_let_per_cm2_s * inp.sensitive_area_cm2;
    let total_bits = f64::from(inp.data_bits_per_word) + f64::from(inp.parity_bits_per_word);
    let ecc_overhead_factor = total_bits / f64::from(inp.data_bits_per_word);
    let mu_word_scrub = lambda_bit_s * total_bits * inp.scrub_interval_s;
    let scrub_j_per_bit_cycle = inp.scrub_op_j_per_bit / (inp.scrub_interval_s * inp.clock_hz);
    let parked_ecc_w_per_bit = ecc_overhead_factor
        * (inp.park_leak_w_per_bit + inp.scrub_op_j_per_bit / inp.scrub_interval_s);
    let static_ring_w_per_bit = inp.static_ring_j_per_bit_cycle * inp.clock_hz;
    Ok(SeuResult {
        q_crit_c,
        let_threshold_mev_cm2_per_mg: let_th,
        upsets_per_bit_day: lambda_bit_s * SECONDS_PER_DAY,
        double_bit_fail_prob_per_word_scrub: poisson_ge_two(mu_word_scrub),
        ecc_overhead_factor,
        scrub_j_per_bit_cycle,
        parked_ecc_w_per_bit,
        static_ring_w_per_bit,
        parked_to_static_power_ratio: parked_ecc_w_per_bit / static_ring_w_per_bit,
    })
}

/// Calibrated worst-case device threshold voltages of one flavor (#2 §4.4).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlavorVt {
    /// Device flavor name.
    pub name: &'static str,
    /// Worst-case NMOS threshold, volts.
    pub vtn_v: f64,
    /// Worst-case PMOS threshold magnitude, volts.
    pub vtp_abs_v: f64,
}

/// One point in a TID threshold-shift sweep against `V_dd >= 2·max|V_t|`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TidPoint {
    /// Applied worst-polarity threshold shift `Δ|V_t|`, volts.
    pub delta_vt_v: f64,
    /// Shifted `2·(max(V_tn, |V_tp|) + Δ|V_t|)`, volts.
    pub two_vt_v: f64,
    /// Conduction margin `V_dd − two_vt_v`, volts.
    pub conduction_margin_v: f64,
    /// Whether `conduction_margin_v >= 0.0`.
    pub meets_conduction_rule: bool,
}

fn check_flavor_vdd(flavor: FlavorVt, vdd_v: f64) -> Result<f64, &'static str> {
    if !(vdd_v.is_finite() && vdd_v > 0.0)
        || !(flavor.vtn_v.is_finite() && flavor.vtn_v >= 0.0)
        || !(flavor.vtp_abs_v.is_finite() && flavor.vtp_abs_v >= 0.0)
    {
        return Err("invalid TID sweep input");
    }
    Ok(flavor.vtn_v.max(flavor.vtp_abs_v))
}

/// Maximum worst-polarity threshold shift `Δ|V_t|` (V) before violating
/// `V_dd >= 2·max|V_t|`. Negative when unirradiated `max|V_t| > V_dd / 2`.
pub fn max_tid_shift_v(flavor: FlavorVt, vdd_v: f64) -> Result<f64, &'static str> {
    let base_vt = check_flavor_vdd(flavor, vdd_v)?;
    Ok(0.5 * vdd_v - base_vt)
}

/// Sweeps worst-polarity TID threshold shifts `shifts_v` (V) against `#2 §4.4`.
pub fn tid_conduction_sweep(
    flavor: FlavorVt,
    vdd_v: f64,
    shifts_v: &[f64],
) -> Result<Vec<TidPoint>, &'static str> {
    let base_vt = check_flavor_vdd(flavor, vdd_v)?;
    if shifts_v.iter().any(|s| !s.is_finite()) {
        return Err("invalid TID sweep input");
    }
    Ok(shifts_v
        .iter()
        .map(|&delta_vt_v| {
            let two_vt_v = 2.0 * (base_vt + delta_vt_v);
            let conduction_margin_v = vdd_v - two_vt_v;
            TidPoint {
                delta_vt_v,
                two_vt_v,
                conduction_margin_v,
                meets_conduction_rule: conduction_margin_v >= 0.0,
            }
        })
        .collect())
}

/// Inputs for orbital radiator-area and 3D-stack power-density comparison (#2 §4.6).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThermalInputs {
    /// CMOS baseline energy per retired operation, joules.
    pub cmos_j_per_op: f64,
    /// CMOS baseline throughput of one core, ops/s.
    pub cmos_ops_per_s: f64,
    /// CMOS core area (one tier), cm².
    pub cmos_core_area_cm2: f64,
    /// Recant energy per equivalent CMOS operation, joules.
    pub recant_j_per_cmos_op: f64,
    /// Recant clock steps executed per equivalent CMOS operation.
    pub recant_steps_per_cmos_op: f64,
    /// Recant power-clock frequency, hertz.
    pub recant_clock_hz: f64,
    /// Recant single-core area (one tier), cm².
    pub recant_core_area_cm2: f64,
    /// Number of stacked tiers (`>= 1`).
    pub tiers: u32,
    /// Orbital radiator surface emissivity (`0 < ε <= 1`).
    pub radiator_emissivity: f64,
    /// Orbital radiator rejecting temperature, kelvin.
    pub radiator_temp_k: f64,
    /// Number of radiating faces (`1.0` single-sided, `2.0` double-sided).
    pub radiator_faces: f64,
}

/// Outputs of [`compare_thermal`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThermalComparison {
    /// Radiator heat rejection flux (`faces · ε · σ · T⁴`), W/m².
    pub radiator_flux_w_per_m2: f64,
    /// CMOS compute per unit radiator area, ops/(s·m²).
    pub cmos_ops_per_s_per_m2: f64,
    /// Recant compute per unit radiator area, ops/(s·m²).
    pub recant_ops_per_s_per_m2: f64,
    /// Energy multiplier `M = cmos_j_per_op / recant_j_per_cmos_op`.
    pub energy_multiplier_m: f64,
    /// CMOS power of one core at `cmos_ops_per_s`, watts.
    pub cmos_power_w: f64,
    /// Recant total power to match `cmos_ops_per_s`, watts.
    pub recant_power_w: f64,
    /// Number of Recant cores required to match one CMOS core's throughput.
    pub recant_cores_for_iso_throughput: f64,
    /// Total Recant silicon area over one CMOS core's area at matched throughput.
    pub iso_throughput_area_ratio: f64,
    /// CMOS power density per tier, W/cm².
    pub cmos_w_per_cm2_per_tier: f64,
    /// CMOS total 3D stack power density (`tiers × per tier`), W/cm².
    pub cmos_stack_w_per_cm2: f64,
    /// Recant power density per tier, W/cm².
    pub recant_w_per_cm2_per_tier: f64,
    /// Recant total 3D stack power density (`tiers × per tier`), W/cm².
    pub recant_stack_w_per_cm2: f64,
}

/// Compares orbital compute-per-radiator-area and 3D `W/cm²` per tier at matched throughput.
pub fn compare_thermal(inp: &ThermalInputs) -> Result<ThermalComparison, &'static str> {
    if !(inp.cmos_j_per_op.is_finite() && inp.cmos_j_per_op > 0.0)
        || !(inp.cmos_ops_per_s.is_finite() && inp.cmos_ops_per_s > 0.0)
        || !(inp.cmos_core_area_cm2.is_finite() && inp.cmos_core_area_cm2 > 0.0)
        || !(inp.recant_j_per_cmos_op.is_finite() && inp.recant_j_per_cmos_op > 0.0)
        || !(inp.recant_steps_per_cmos_op.is_finite() && inp.recant_steps_per_cmos_op > 0.0)
        || !(inp.recant_clock_hz.is_finite() && inp.recant_clock_hz > 0.0)
        || !(inp.recant_core_area_cm2.is_finite() && inp.recant_core_area_cm2 > 0.0)
        || inp.tiers == 0
        || !(inp.radiator_emissivity.is_finite()
            && inp.radiator_emissivity > 0.0
            && inp.radiator_emissivity <= 1.0)
        || !(inp.radiator_temp_k.is_finite() && inp.radiator_temp_k > 0.0)
        || !(inp.radiator_faces.is_finite() && inp.radiator_faces > 0.0)
    {
        return Err("invalid thermal comparison input");
    }
    let flux =
        radiator_flux_w_per_m2(inp.radiator_emissivity, inp.radiator_temp_k) * inp.radiator_faces;
    let cmos_ops_per_s_per_m2 = flux / inp.cmos_j_per_op;
    let recant_ops_per_s_per_m2 = flux / inp.recant_j_per_cmos_op;
    let energy_multiplier_m = inp.cmos_j_per_op / inp.recant_j_per_cmos_op;
    let cmos_power_w = inp.cmos_j_per_op * inp.cmos_ops_per_s;
    let recant_power_w = inp.recant_j_per_cmos_op * inp.cmos_ops_per_s;
    let recant_cores_for_iso_throughput =
        (inp.cmos_ops_per_s * inp.recant_steps_per_cmos_op) / inp.recant_clock_hz;
    let recant_total_area = recant_cores_for_iso_throughput * inp.recant_core_area_cm2;
    let iso_throughput_area_ratio = recant_total_area / inp.cmos_core_area_cm2;
    let cmos_w_per_cm2_per_tier = cmos_power_w / inp.cmos_core_area_cm2;
    let recant_w_per_cm2_per_tier = recant_power_w / recant_total_area;
    let t = f64::from(inp.tiers);
    Ok(ThermalComparison {
        radiator_flux_w_per_m2: flux,
        cmos_ops_per_s_per_m2,
        recant_ops_per_s_per_m2,
        energy_multiplier_m,
        cmos_power_w,
        recant_power_w,
        recant_cores_for_iso_throughput,
        iso_throughput_area_ratio,
        cmos_w_per_cm2_per_tier,
        cmos_stack_w_per_cm2: cmos_w_per_cm2_per_tier * t,
        recant_w_per_cm2_per_tier,
        recant_stack_w_per_cm2: recant_w_per_cm2_per_tier * t,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets::ASAP7;

    #[test]
    fn seu_critical_charge_let_and_poisson_small_mu() {
        let c = ASAP7.park_node_f.expect("ASAP7 park_node_f");
        assert!((critical_charge_c(c, 0.2) - 0.2e-15).abs() < 1e-28);
        assert!((SI_CHARGE_PER_UM_PER_LET_C - 1.036_5e-14).abs() < 2e-17);
        let r = parked_seu_and_scrub(&SeuInputs {
            node_f: c,
            v_tol_v: 0.2,
            collect_depth_um: 0.05,
            flux_above_let_per_cm2_s: 1.0e2,
            sensitive_area_cm2: 1.0e-10,
            data_bits_per_word: 64,
            parity_bits_per_word: 8,
            scrub_interval_s: 1.0e-3,
            clock_hz: 10.0e6,
            park_leak_w_per_bit: 1.0e-12,
            scrub_op_j_per_bit: 1.0e-15,
            static_ring_j_per_bit_cycle: 77.336e-18,
        })
        .expect("valid SEU inputs");
        assert!(r.let_threshold_mev_cm2_per_mg > 0.3 && r.let_threshold_mev_cm2_per_mg < 0.5);
        assert!(r.double_bit_fail_prob_per_word_scrub > 0.0);
        assert!((r.ecc_overhead_factor - 72.0 / 64.0).abs() < 1e-12);
        assert!((poisson_ge_two(1.0e-12) - 0.5e-24).abs() < 1e-36);
    }

    #[test]
    fn tid_sweep_matches_asap7_conduction_margins_and_rejects_bad_inputs() {
        let lvt = FlavorVt {
            name: "LVT",
            vtn_v: 0.252,
            vtp_abs_v: 0.273,
        };
        let sram = FlavorVt {
            name: "SRAM",
            vtn_v: 0.417,
            vtp_abs_v: 0.417,
        };
        assert!((max_tid_shift_v(lvt, 0.70).unwrap() - 0.077).abs() < 1e-12);
        assert!(max_tid_shift_v(sram, 0.70).unwrap() < 0.0);
        assert!(max_tid_shift_v(lvt, 0.0).is_err());
        assert!(max_tid_shift_v(lvt, f64::NAN).is_err());
        let pts = tid_conduction_sweep(lvt, 0.70, &[0.0, 0.05, 0.10]).expect("valid sweep");
        assert!(pts[0].meets_conduction_rule);
        assert!(pts[1].meets_conduction_rule);
        assert!(!pts[2].meets_conduction_rule);
    }

    #[test]
    fn thermal_comparison_radiator_and_3d_power_density() {
        let t = compare_thermal(&ThermalInputs {
            cmos_j_per_op: 19.22e-12,
            cmos_ops_per_s: 60.0e6,
            cmos_core_area_cm2: 3.354_129e-5,
            recant_j_per_cmos_op: 0.66e-12,
            recant_steps_per_cmos_op: 1.0,
            recant_clock_hz: 10.0e6,
            recant_core_area_cm2: 3.354_129e-5 * 2.5,
            tiers: 4,
            radiator_emissivity: 0.9,
            radiator_temp_k: 300.0,
            radiator_faces: 1.0,
        })
        .expect("valid thermal inputs");
        assert!((t.radiator_flux_w_per_m2 - 413.37).abs() < 0.5);
        assert!((t.energy_multiplier_m - 19.22 / 0.66).abs() < 1e-12);
        assert!(
            (t.recant_ops_per_s_per_m2 / t.cmos_ops_per_s_per_m2 - t.energy_multiplier_m).abs()
                < 1e-12
        );
        assert!((t.recant_cores_for_iso_throughput - 6.0).abs() < 1e-12);
        assert!((t.iso_throughput_area_ratio - 15.0).abs() < 1e-12);
        let density_ratio = t.cmos_w_per_cm2_per_tier / t.recant_w_per_cm2_per_tier;
        assert!((density_ratio - t.energy_multiplier_m * t.iso_throughput_area_ratio).abs() < 1e-9);
    }
}
