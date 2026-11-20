//! Orbital and 3D-stack scenario models (#2 §4.6, #40):
//!
//! 1. **Orbital SEU & parked retention** ([`critical_charge_c`],
//!    [`let_threshold_mev_cm2_per_mg`], [`parked_seu_and_scrub`]).
//! 2. **TID `V_t`-shift sweep vs. `#2 §4.4` conduction margin**
//!    ([`tid_conduction_sweep`], [`max_tid_shift_v`]).
//! 3. **3D tier-to-tier power-clock delivery** ([`analyze_3d_stack`]) using
//!    [`crate::delivery::DeliveredTank`] and an exact `N`-tier complex ladder.
//! 4. **Thermal metrics** ([`compare_thermal`]): orbital compute per radiator
//!    area and 3D-stack `W/cm²` per tier at matched throughput.
//!
//! All quantities use SI base units unless the identifier specifies otherwise.

use std::f64::consts::PI;

use crate::delivery::{
    DeliveredTank, ModeError, Segment, add as c_add, div as c_div, mul as c_mul,
    series_inductance_h, series_resistance_ohm,
};
use crate::thermal::radiator_flux_w_per_m2;

const ELEMENTARY_CHARGE_C: f64 = 1.602_176_634e-19;
const SI_IONIZATION_EV: f64 = 3.6;
const SI_DENSITY_MG_PER_CM3: f64 = 2_329.0;

/// Charge deposited per µm of silicon track per `MeV·cm²/mg` (`≈ 10.365 fC`).
pub const SI_CHARGE_PER_UM_PER_LET_C: f64 =
    (1.0e6 / SI_IONIZATION_EV) * ELEMENTARY_CHARGE_C * SI_DENSITY_MG_PER_CM3 * 1.0e-4;

/// Seconds in one solar day (`86,400 s`).
pub const SECONDS_PER_DAY: f64 = 86_400.0;

/// Maximum tier count accepted by [`analyze_3d_stack`] to bound allocation.
pub const MAX_STACK_TIERS: u32 = 256;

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

/// Inputs for 3D-stack tier-to-tier power-clock delivery (#2 §4.6).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stack3dInputs<'a> {
    /// Number of stacked logic tiers (`1..=MAX_STACK_TIERS`).
    pub tiers: u32,
    /// Power-clock fundamental frequency, hertz.
    pub frequency_hz: f64,
    /// Unloaded tank inductor quality factor.
    pub q_tank: f64,
    /// Single-tier baseline power-clock recovery efficiency (`0..1`).
    pub base_eta: f64,
    /// Switched/rail capacitance of one logic tier on this phase, farads.
    pub tier_load_f: f64,
    /// Inter-tier parasitic capacitance added to `C_tank` per boundary, farads.
    pub inter_tier_cap_f: f64,
    /// Package capacitance on the tank node, farads.
    pub package_cap_f: f64,
    /// Package and bump series path from tank node to tier 1.
    pub package_path: &'a [Segment],
    /// Vertical interconnect segment (hybrid bonds or TSVs) per tier hop.
    pub vertical_hop: Segment,
    /// Reference harmonic phase margin for tier-to-tier skew, degrees.
    pub phase_margin_deg: f64,
}

/// Voltage gain and phase lag of one tier relative to the tank node.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TierDelivery {
    /// 1-based tier index (`1` = closest to tank, `N` = top tier).
    pub tier: u32,
    /// Voltage transfer magnitude `|V_tier / V_tank|`.
    pub voltage_gain: f64,
    /// Phase relative to the tank node, degrees.
    pub phase_deg: f64,
}

/// Outputs of [`analyze_3d_stack`].
#[derive(Debug, Clone, PartialEq)]
pub struct Stack3dResult {
    /// Number of stacked tiers.
    pub tiers: u32,
    /// Effective lumped series resistance seen by the stack, ohms.
    pub effective_path_ohm: f64,
    /// Effective lumped series inductance seen by the stack, henries.
    pub effective_path_h: f64,
    /// Tank-node capacitance `C_pkg + (N - 1)·C_inter`, farads.
    pub tank_node_f: f64,
    /// Total die load capacitance `N·C_tier`, farads.
    pub total_load_f: f64,
    /// Single-tier reference loaded `Q`.
    pub single_tier_loaded_q: f64,
    /// `N`-tier loaded `Q` from [`DeliveredTank::modes`] in-phase pole.
    pub stack_loaded_q: f64,
    /// Fractional in-phase resonance shift `f / f₀ − 1`.
    pub resonance_shift: f64,
    /// Added per-cycle tank loss normalized to `C_L`:
    /// `max(0, π/(4·Q_stack)·(C_tank_node + C_L)/C_L − π/(4·Q_1)·(C_pkg + C_tier)/C_tier)`.
    pub added_delivery_loss_frac: f64,
    /// Derated 3D recovery efficiency `clamp(base_eta − added_delivery_loss_frac, 0, base_eta)`.
    pub eta_3d: f64,
    /// Per-tier voltage gain and phase from exact complex-ladder propagation.
    pub per_tier: Vec<TierDelivery>,
    /// Maximum phase skew across tiers, degrees.
    pub max_tier_skew_deg: f64,
    /// Whether `max_tier_skew_deg <= phase_margin_deg`.
    pub skew_within_margin: bool,
}

/// Models tier-to-tier power-clock delivery for an `N`-tier 3D stack (#2 §4.6).
pub fn analyze_3d_stack(inp: &Stack3dInputs<'_>) -> Result<Stack3dResult, &'static str> {
    if inp.tiers == 0
        || inp.tiers > MAX_STACK_TIERS
        || !(inp.frequency_hz.is_finite() && inp.frequency_hz > 0.0)
        || !(inp.q_tank.is_finite() && inp.q_tank > 0.0)
        || !(inp.base_eta.is_finite() && inp.base_eta > 0.0 && inp.base_eta < 1.0)
        || !(inp.tier_load_f.is_finite() && inp.tier_load_f > 0.0)
        || !(inp.inter_tier_cap_f.is_finite() && inp.inter_tier_cap_f >= 0.0)
        || !(inp.package_cap_f.is_finite() && inp.package_cap_f >= 0.0)
        || !(inp.phase_margin_deg.is_finite() && inp.phase_margin_deg > 0.0)
        || inp.vertical_hop.parallel == 0
        || !(inp.vertical_hop.ohm.is_finite() && inp.vertical_hop.ohm >= 0.0)
        || !(inp.vertical_hop.henry.is_finite() && inp.vertical_hop.henry >= 0.0)
        || inp
            .package_path
            .iter()
            .any(|s| !(s.ohm.is_finite() && s.ohm >= 0.0 && s.henry.is_finite() && s.henry >= 0.0))
    {
        return Err("invalid 3D stack input");
    }
    let r_pkg = series_resistance_ohm(inp.package_path).ok_or("zero parallel in package path")?;
    let l_pkg = series_inductance_h(inp.package_path).ok_or("zero parallel in package path")?;
    let r_hop = inp.vertical_hop.ohm / f64::from(inp.vertical_hop.parallel);
    let l_hop = inp.vertical_hop.henry / f64::from(inp.vertical_hop.parallel);

    let n = f64::from(inp.tiers);
    let vert_factor = (n - 1.0) * (2.0 * n - 1.0) / (6.0 * n);
    let effective_path_ohm = r_pkg + r_hop * vert_factor;
    let effective_path_h = l_pkg + l_hop * vert_factor;
    let tank_node_f = inp.package_cap_f + (n - 1.0) * inp.inter_tier_cap_f;
    let total_load_f = n * inp.tier_load_f;
    let w = 2.0 * PI * inp.frequency_hz;

    let solve_mode = |c_t: f64, r: f64, l: f64, c_l: f64| -> Result<(f64, f64), &'static str> {
        let dt = DeliveredTank {
            tank_h: 1.0 / (w * w * (c_t + c_l)),
            tank_f: c_t,
            path_ohm: r,
            path_h: l,
            load_f: c_l,
        };
        let modes = dt.modes(inp.q_tank).map_err(|e| match e {
            ModeError::NoConvergence => "DeliveredTank pole solver did not converge",
            ModeError::Merged => "DeliveredTank poles merged",
        })?;
        let m = modes.in_phase.ok_or("in-phase tank mode is overdamped")?;
        Ok((m.loaded_q, m.shift))
    };

    let (single_tier_loaded_q, _) = solve_mode(inp.package_cap_f, r_pkg, l_pkg, inp.tier_load_f)?;
    let (stack_loaded_q, resonance_shift) = solve_mode(
        tank_node_f,
        effective_path_ohm,
        effective_path_h,
        total_load_f,
    )?;

    let loss_1 = (PI / (4.0 * single_tier_loaded_q))
        * ((inp.package_cap_f + inp.tier_load_f) / inp.tier_load_f);
    let loss_n = (PI / (4.0 * stack_loaded_q)) * ((tank_node_f + total_load_f) / total_load_f);
    let added_delivery_loss_frac = (loss_n - loss_1).max(0.0);
    let eta_3d = (inp.base_eta - added_delivery_loss_frac).clamp(0.0, inp.base_eta);

    let z_hop = (r_hop, w * l_hop);
    let z_pkg = (r_pkg, w * l_pkg);
    let y_tier = (0.0, w * inp.tier_load_f);
    let mut v_tiers = vec![(0.0, 0.0); inp.tiers as usize];
    let last = (inp.tiers - 1) as usize;
    v_tiers[last] = (1.0, 0.0);
    let mut i_branch = c_mul(y_tier, v_tiers[last]);
    for k in (0..last).rev() {
        v_tiers[k] = c_add(v_tiers[k + 1], c_mul(i_branch, z_hop));
        i_branch = c_add(i_branch, c_mul(y_tier, v_tiers[k]));
    }
    let v_tank = c_add(v_tiers[0], c_mul(i_branch, z_pkg));
    let per_tier: Vec<TierDelivery> = v_tiers
        .iter()
        .enumerate()
        .map(|(idx, &vk)| {
            let ratio = c_div(vk, v_tank);
            TierDelivery {
                tier: (idx + 1) as u32,
                voltage_gain: ratio.0.hypot(ratio.1),
                phase_deg: ratio.1.atan2(ratio.0).to_degrees(),
            }
        })
        .collect();
    let min_phase = per_tier
        .iter()
        .map(|t| t.phase_deg)
        .fold(f64::INFINITY, f64::min);
    let max_phase = per_tier
        .iter()
        .map(|t| t.phase_deg)
        .fold(f64::NEG_INFINITY, f64::max);
    let max_tier_skew_deg = max_phase - min_phase;

    Ok(Stack3dResult {
        tiers: inp.tiers,
        effective_path_ohm,
        effective_path_h,
        tank_node_f,
        total_load_f,
        single_tier_loaded_q,
        stack_loaded_q,
        resonance_shift,
        added_delivery_loss_frac,
        eta_3d,
        per_tier,
        max_tier_skew_deg,
        skew_within_margin: max_tier_skew_deg <= inp.phase_margin_deg,
    })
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
    use crate::delivery::die_voltage_ratio;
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
    fn stack_3d_single_tier_matches_die_voltage_ratio_and_multi_tier_adds_skew() {
        let pkg = [Segment {
            ohm: 0.05,
            henry: 0.5e-9,
            parallel: 1,
        }];
        let hop = Segment {
            ohm: 0.5,
            henry: 50.0e-12,
            parallel: 100,
        };
        let s1 = analyze_3d_stack(&Stack3dInputs {
            tiers: 1,
            frequency_hz: 10.0e6,
            q_tank: 200.0,
            base_eta: 0.9842,
            tier_load_f: 20.0e-12,
            inter_tier_cap_f: 2.0e-12,
            package_cap_f: 5.0e-12,
            package_path: &pkg,
            vertical_hop: hop,
            phase_margin_deg: 2.0,
        })
        .expect("1-tier stack");
        let (want_mag, want_rad) = die_voltage_ratio(10.0e6, 0.05, 0.5e-9, 20.0e-12);
        assert!((s1.per_tier[0].voltage_gain - want_mag).abs() < 1e-12);
        assert!((s1.per_tier[0].phase_deg - want_rad.to_degrees()).abs() < 1e-12);
        assert_eq!(s1.added_delivery_loss_frac, 0.0);
        assert_eq!(s1.eta_3d, 0.9842);
        assert_eq!(s1.max_tier_skew_deg, 0.0);

        let s4 = analyze_3d_stack(&Stack3dInputs {
            tiers: 4,
            frequency_hz: 10.0e6,
            q_tank: 200.0,
            base_eta: 0.9842,
            tier_load_f: 20.0e-12,
            inter_tier_cap_f: 2.0e-12,
            package_cap_f: 5.0e-12,
            package_path: &pkg,
            vertical_hop: Segment {
                ohm: 2.0,
                henry: 100.0e-12,
                parallel: 4,
            },
            phase_margin_deg: 2.0,
        })
        .expect("4-tier stack");
        assert!(s4.stack_loaded_q < s4.single_tier_loaded_q);
        assert!(s4.eta_3d < 0.9842);
        assert!(s4.max_tier_skew_deg > 0.0);
        assert!(s4.per_tier[3].phase_deg < s4.per_tier[0].phase_deg);

        let s2_lo = analyze_3d_stack(&Stack3dInputs {
            tiers: 2,
            frequency_hz: 10.0e6,
            q_tank: 200.0,
            base_eta: 0.9842,
            tier_load_f: 20.0e-12,
            inter_tier_cap_f: 0.0,
            package_cap_f: 0.0,
            package_path: &pkg,
            vertical_hop: hop,
            phase_margin_deg: 2.0,
        })
        .expect("2-tier zero inter-tier C");
        let s2_hi = analyze_3d_stack(&Stack3dInputs {
            tiers: 2,
            frequency_hz: 10.0e6,
            q_tank: 200.0,
            base_eta: 0.9842,
            tier_load_f: 20.0e-12,
            inter_tier_cap_f: 10.0e-12,
            package_cap_f: 0.0,
            package_path: &pkg,
            vertical_hop: hop,
            phase_margin_deg: 2.0,
        })
        .expect("2-tier 10 pF inter-tier C");
        assert!(s2_hi.added_delivery_loss_frac > s2_lo.added_delivery_loss_frac);
        assert!(s2_hi.eta_3d < s2_lo.eta_3d);

        for bad_tiers in [0, MAX_STACK_TIERS + 1] {
            assert!(
                analyze_3d_stack(&Stack3dInputs {
                    tiers: bad_tiers,
                    frequency_hz: 10.0e6,
                    q_tank: 200.0,
                    base_eta: 0.9842,
                    tier_load_f: 20.0e-12,
                    inter_tier_cap_f: 0.0,
                    package_cap_f: 0.0,
                    package_path: &pkg,
                    vertical_hop: hop,
                    phase_margin_deg: 2.0,
                })
                .is_err()
            );
        }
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
