//! Stage-2 calibrated physical anchor and DVFS/thermal-corner energy component equations.

use std::f64::consts::{FRAC_PI_4, PI};

use recant_sim::delivery::loaded_q;
use recant_sim::presets::ASAP7;
use recant_sim::presets_asap7::INVX1_LEAKAGE_W;
use recant_sim::tank::tank_loss_per_cycle_j;
use recant_sim::tank_sweep::ResonantClockConfig;

use crate::calibrate::REGISTERS;
use crate::dvfs::{DvfsArch, DvfsCorner, DvfsError, DvfsPoint, MAX_FREQ_HZ, ProcessCorner};
use crate::measured::Table;
use crate::{BASELINE_A_TSV, CALIBRATED, DATAPATH_TSV, UNCALIBRATED, WORD_BITS, default_set};

/// Stage-2 gate-closed calibration anchor frequency (`10 MHz`).
pub const STAGE2_ANCHOR_FREQ_HZ: f64 = 10.0e6;

/// Stage-2 gate-closed calibration anchor nominal supply (`0.70 V` ASAP7 LVT TT).
pub const STAGE2_ANCHOR_VDD_V: f64 = ASAP7.vdd_nominal_v;

/// Stage-2 gate-closed calibration anchor temperature (`25.0 C = 298.15 K`).
pub const STAGE2_ANCHOR_TEMP_K: f64 = 298.15;

/// Stage-2 gate-closed calibration anchor resonant tank quality factor (`Q = 120`).
pub const STAGE2_ANCHOR_TANK_Q: f64 = 120.0;

const S2LAL_RAIL_MULT: f64 = 1.85;
const LAL2_AREA_TO_CMOS_RATIO: f64 = 2.5;
const VT_EFFECTIVE_V: f64 = 0.22;
const ALPHA_POWER_EXP: f64 = 1.3;
const TEMP_MOBILITY_EXP: f64 = 0.26;
const DIBL_COEFF_PER_V: f64 = 3.5;
const LEAK_RATIO_PER_100K: f64 = 30.0;
const ANCHOR_REL_TOL: f64 = 1.0e-6;
const ANCHOR_TEMP_TOL_K: f64 = 1.0e-3;

/// Stage-2 calibrated anchor parameters loaded from committed `recant-energy` tables.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Stage2Anchor {
    pub cmos_j_per_op: f64,
    pub e_cell_ref_j: f64,
    pub d_ref_j: f64,
    pub eta_ref: f64,
    pub tau_ref_s: f64,
    pub p_leak_2lal_ref_w: f64,
    pub p_leak_cmos_ref_w: f64,
    pub x_ref: f64,
    pub loss_tank_ref_norm: f64,
    pub tank_load_f: f64,
    pub tank_total_f: f64,
    pub tank_path_ohm: f64,
    pub tank_frac_ref: f64,
}

/// Calibrated stage-2 ASAP7 midpoint stage RC time constant (device + routed wire), seconds.
pub fn stage2_anchor_rc_time_const_s() -> Result<f64, DvfsError> {
    let (lo, hi) = ASAP7
        .tau_stage_s()
        .ok_or_else(|| DvfsError::Model("ASAP7 preset lacks tau_stage_s".into()))?;
    Ok(0.5 * (lo + hi))
}

fn tank_loss_fraction_raw(
    tank_total_f: f64,
    tank_load_f: f64,
    tank_path_ohm: f64,
    tank_q: f64,
    freq_hz: f64,
) -> f64 {
    let q_eff = loaded_q(tank_q, freq_hz, tank_path_ohm, tank_load_f);
    tank_loss_per_cycle_j(tank_total_f, 1.0, q_eff) / tank_load_f
}

pub(super) fn tank_loss_clamp_freq_hz(tank_q: f64, anchor: &Stage2Anchor) -> f64 {
    let cap_ratio = anchor.tank_total_f / anchor.tank_load_f;
    let inv_q_limit = anchor.tank_frac_ref / (anchor.loss_tank_ref_norm * cap_ratio * FRAC_PI_4);
    let inv_q_r_limit = inv_q_limit - 1.0 / tank_q;
    inv_q_r_limit / (2.0 * PI * anchor.tank_path_ohm * anchor.tank_load_f)
}

pub(crate) fn load_stage2_anchor() -> Result<Stage2Anchor, DvfsError> {
    let base = Table::parse(BASELINE_A_TSV, "workload").map_err(DvfsError::Model)?;
    let flops = base.named_num("flops").map_err(DvfsError::Model)?;
    let rows = base.select(&[]).map_err(DvfsError::Model)?;
    if rows.is_empty() {
        return Err(DvfsError::Model("baseline_a.tsv contains no rows".into()));
    }
    let mut energies = Vec::with_capacity(rows.len());
    for row in rows {
        let e_j = row.num("energy_nj").map_err(DvfsError::Model)? * 1.0e-9;
        let retired = row.num("retired").map_err(DvfsError::Model)?;
        energies.push(e_j / retired);
    }
    energies.sort_by(f64::total_cmp);
    let cmos_j_per_op = energies[energies.len() / 2];

    let params = default_set();
    let e_cell_ref_j = 0.5 * (params.e_cell.lo + params.e_cell.hi) * cmos_j_per_op;
    let d_ref_j = 0.5 * (params.d.lo + params.d.hi) * cmos_j_per_op;
    let eta_ref = params.eta.0[params.eta.0.len() / 2];

    let dp = Table::parse(DATAPATH_TSV, "unit").map_err(DvfsError::Model)?;
    let rf_10m = dp
        .one(&[
            ("unit", "rf"),
            ("clock_hz", "10000000"),
            ("wire", "median"),
            ("corner", "TT"),
            ("temp_c", "25"),
        ])
        .map_err(DvfsError::Model)?
        .num("own_j")
        .map_err(DvfsError::Model)?;
    let rf_1m = dp
        .one(&[
            ("unit", "rf"),
            ("clock_hz", "1000000"),
            ("wire", "median"),
            ("corner", "TT"),
            ("temp_c", "25"),
        ])
        .map_err(DvfsError::Model)?
        .num("own_j")
        .map_err(DvfsError::Model)?;
    let hold_leak_per_bit_w = ((rf_1m - rf_10m) / (1.0e-6 - 1.0e-7)).max(0.0);
    let held_bits_mid = 0.5 * (REGISTERS * (WORD_BITS as f64) + flops);
    let datapath_leak_w = 2.0 * (WORD_BITS as f64) * INVX1_LEAKAGE_W;
    let p_leak_2lal_ref_w = datapath_leak_w + held_bits_mid * hold_leak_per_bit_w;
    let p_leak_cmos_ref_w = p_leak_2lal_ref_w / LAL2_AREA_TO_CMOS_RATIO;

    let e_leak_ref_j = p_leak_2lal_ref_w / STAGE2_ANCHOR_FREQ_HZ;
    let e_ramp_ref_j = e_cell_ref_j - e_leak_ref_j;
    if !(e_ramp_ref_j > 0.0 && e_ramp_ref_j < d_ref_j) {
        return Err(DvfsError::Model(
            "stage-2 calibrated anchor ramp energy fell outside (0, D_ref)".into(),
        ));
    }
    let x_ref = e_ramp_ref_j / (d_ref_j - e_ramp_ref_j);
    let s_ref = x_ref / (1.0 + x_ref);
    let loss_tank_ref_norm = (1.0 - eta_ref) / (1.0 - s_ref);

    let tau_ref_s = stage2_anchor_rc_time_const_s()?;
    let ref_tank = ResonantClockConfig::s2lal_asap7_nominal(STAGE2_ANCHOR_FREQ_HZ);
    let tank_load_f = ref_tank.nominal_load_f;
    let tank_total_f = ref_tank.nominal_load_f + ref_tank.tank_cap_f;
    let tank_path_ohm = ref_tank.path_ohm;
    let tank_frac_ref = tank_loss_fraction_raw(
        tank_total_f,
        tank_load_f,
        tank_path_ohm,
        STAGE2_ANCHOR_TANK_Q,
        STAGE2_ANCHOR_FREQ_HZ,
    );

    Ok(Stage2Anchor {
        cmos_j_per_op,
        e_cell_ref_j,
        d_ref_j,
        eta_ref,
        tau_ref_s,
        p_leak_2lal_ref_w,
        p_leak_cmos_ref_w,
        x_ref,
        loss_tank_ref_norm,
        tank_load_f,
        tank_total_f,
        tank_path_ohm,
        tank_frac_ref,
    })
}

pub(crate) fn process_rc_scale(process: ProcessCorner) -> f64 {
    match process {
        ProcessCorner::Ss => 1.30,
        ProcessCorner::Tt => 1.00,
        ProcessCorner::Ff => 0.80,
    }
}

pub(crate) fn process_leak_scale(process: ProcessCorner) -> f64 {
    match process {
        ProcessCorner::Ss => 0.45,
        ProcessCorner::Tt => 1.00,
        ProcessCorner::Ff => 2.60,
    }
}

pub(crate) fn derived_rc_scale(process: ProcessCorner, vdd_v: f64, temperature_k: f64) -> f64 {
    let v_ov_ref = STAGE2_ANCHOR_VDD_V - VT_EFFECTIVE_V;
    let v_ov = (vdd_v - VT_EFFECTIVE_V).max(0.05);
    let vdd_scale = (vdd_v / STAGE2_ANCHOR_VDD_V) * (v_ov_ref / v_ov).powf(ALPHA_POWER_EXP);
    let temp_scale = (temperature_k / STAGE2_ANCHOR_TEMP_K).powf(TEMP_MOBILITY_EXP);
    process_rc_scale(process) * vdd_scale * temp_scale
}

pub(crate) fn leakage_multiplier(process: ProcessCorner, vdd_v: f64, temperature_k: f64) -> f64 {
    let vdd_scale =
        (vdd_v / STAGE2_ANCHOR_VDD_V) * (DIBL_COEFF_PER_V * (vdd_v - STAGE2_ANCHOR_VDD_V)).exp();
    let alpha_t = LEAK_RATIO_PER_100K.ln() / 100.0;
    let temp_scale = (alpha_t * (temperature_k - STAGE2_ANCHOR_TEMP_K)).exp();
    process_leak_scale(process) * vdd_scale * temp_scale
}

pub(super) fn effective_rc_time_const_s(corner: &DvfsCorner) -> Result<f64, DvfsError> {
    if let Some(rc) = corner.rc_time_const_s {
        return Ok(rc);
    }
    let tau_ref = stage2_anchor_rc_time_const_s()?;
    Ok(tau_ref * derived_rc_scale(corner.process, corner.vdd_v, corner.temperature_k))
}

pub(super) fn is_stage2_anchor_corner(corner: &DvfsCorner) -> bool {
    let Ok(tau_ref) = stage2_anchor_rc_time_const_s() else {
        return false;
    };
    let rc_matches = corner
        .rc_time_const_s
        .is_none_or(|rc| ((rc - tau_ref) / tau_ref).abs() <= ANCHOR_REL_TOL);
    corner.process == ProcessCorner::Tt
        && (corner.vdd_v - STAGE2_ANCHOR_VDD_V).abs() <= ANCHOR_REL_TOL
        && (corner.temperature_k - STAGE2_ANCHOR_TEMP_K).abs() <= ANCHOR_TEMP_TOL_K
        && (corner.tank_q - STAGE2_ANCHOR_TANK_Q).abs() <= ANCHOR_REL_TOL
        && rc_matches
}

pub(super) fn is_stage2_anchor_point(
    corner: &DvfsCorner,
    arch: DvfsArch,
    frequency_hz: f64,
) -> bool {
    arch == DvfsArch::Adiabatic2Lal
        && is_stage2_anchor_corner(corner)
        && ((frequency_hz - STAGE2_ANCHOR_FREQ_HZ) / STAGE2_ANCHOR_FREQ_HZ).abs() <= ANCHOR_REL_TOL
}

#[derive(Debug, Clone, Copy)]
pub(super) struct CornerTerms {
    pub vdd_ratio_sq: f64,
    pub rc_ratio: f64,
    pub leak_mult: f64,
    pub tank_q: f64,
    pub effective_rc_s: f64,
    pub is_anchor_corner: bool,
}

pub(super) fn corner_terms(
    corner: &DvfsCorner,
    anchor: &Stage2Anchor,
) -> Result<CornerTerms, DvfsError> {
    corner.validate()?;
    let effective_rc_s = effective_rc_time_const_s(corner)?;
    let rc_ratio = effective_rc_s / anchor.tau_ref_s;
    let vdd_ratio = corner.vdd_v / STAGE2_ANCHOR_VDD_V;
    Ok(CornerTerms {
        vdd_ratio_sq: vdd_ratio * vdd_ratio,
        rc_ratio,
        leak_mult: leakage_multiplier(corner.process, corner.vdd_v, corner.temperature_k),
        tank_q: corner.tank_q,
        effective_rc_s,
        is_anchor_corner: is_stage2_anchor_corner(corner),
    })
}

pub(super) fn cmos_energy_components(
    terms: &CornerTerms,
    anchor: &Stage2Anchor,
    frequency_hz: f64,
) -> (f64, f64) {
    let e_sw = anchor.cmos_j_per_op * terms.vdd_ratio_sq;
    let e_leak = (anchor.p_leak_cmos_ref_w * terms.leak_mult) / frequency_hz;
    (e_sw, e_leak)
}

pub(super) fn adiabatic_energy_components(
    arch: DvfsArch,
    terms: &CornerTerms,
    anchor: &Stage2Anchor,
    frequency_hz: f64,
) -> (f64, f64, f64, f64) {
    let rail_mult = match arch {
        DvfsArch::Adiabatic2Lal => 1.0,
        DvfsArch::AdiabaticS2lal => S2LAL_RAIL_MULT,
        DvfsArch::Rv32iCmos => 0.0,
    };
    let d_eff = rail_mult * anchor.d_ref_j * terms.vdd_ratio_sq;
    let x = anchor.x_ref * (frequency_hz / STAGE2_ANCHOR_FREQ_HZ) * terms.rc_ratio;
    let sat = x / (1.0 + x);
    let e_ramp = d_eff * sat;
    let raw_tank = tank_loss_fraction_raw(
        anchor.tank_total_f,
        anchor.tank_load_f,
        anchor.tank_path_ohm,
        terms.tank_q,
        frequency_hz,
    );
    let loss_tank = (anchor.loss_tank_ref_norm * (raw_tank / anchor.tank_frac_ref)).clamp(0.0, 1.0);
    let e_tank = d_eff * (1.0 - sat) * loss_tank;
    let e_leak = (rail_mult * anchor.p_leak_2lal_ref_w * terms.leak_mult) / frequency_hz;
    let recovery_eta = (1.0 - (e_ramp + e_tank) / d_eff).clamp(0.0, 1.0);
    (e_ramp, e_tank, e_leak, recovery_eta)
}

pub(super) fn total_energy_j(
    arch: DvfsArch,
    terms: &CornerTerms,
    anchor: &Stage2Anchor,
    frequency_hz: f64,
) -> f64 {
    match arch {
        DvfsArch::Rv32iCmos => {
            let (sw, lk) = cmos_energy_components(terms, anchor, frequency_hz);
            sw + lk
        }
        DvfsArch::Adiabatic2Lal | DvfsArch::AdiabaticS2lal => {
            let (ramp, tank, lk, _) =
                adiabatic_energy_components(arch, terms, anchor, frequency_hz);
            ramp + tank + lk
        }
    }
}

pub(super) fn evaluate_point_with_anchor(
    corner: &DvfsCorner,
    terms: &CornerTerms,
    anchor: &Stage2Anchor,
    arch: DvfsArch,
    frequency_hz: f64,
) -> Result<DvfsPoint, DvfsError> {
    if !frequency_hz.is_finite() {
        return Err(DvfsError::NonFiniteInput);
    }
    if !(frequency_hz > 0.0 && frequency_hz <= MAX_FREQ_HZ) {
        return Err(DvfsError::InvalidFrequencyRange(format!(
            "frequency_hz ({frequency_hz}) must lie in (0, {MAX_FREQ_HZ}]"
        )));
    }
    let (cmos_sw, cmos_lk) = cmos_energy_components(terms, anchor, frequency_hz);
    let cmos_total = cmos_sw + cmos_lk;
    let (ramp_j, tank_j, cmos_j, leak_j, recovery_eta) = match arch {
        DvfsArch::Rv32iCmos => (0.0, 0.0, cmos_sw, cmos_lk, 0.0),
        DvfsArch::Adiabatic2Lal | DvfsArch::AdiabaticS2lal => {
            let (r, t, l, eta) = adiabatic_energy_components(arch, terms, anchor, frequency_hz);
            (r, t, 0.0, l, eta)
        }
    };
    let total_j = ramp_j + tank_j + cmos_j + leak_j;
    let edp_js = total_j / frequency_hz;
    let power_w = total_j * frequency_hz;
    let savings_vs_cmos = cmos_total / total_j;
    if !(total_j.is_finite()
        && total_j > 0.0
        && edp_js.is_finite()
        && power_w.is_finite()
        && savings_vs_cmos.is_finite())
    {
        return Err(DvfsError::Model(
            "non-finite energy metric evaluated".into(),
        ));
    }
    let calibrated = is_stage2_anchor_point(corner, arch, frequency_hz);
    let (provenance_tag, provenance_note) = if calibrated {
        (
            "[S]",
            format!(
                "{CALIBRATED} stage2-10MHz anchor (10 MHz, 0.70 V, TT 298.15 K, Q=120, E_cell={:.2} fJ, tank_eta={:.4}, recovery_eta={:.4}; gate closed, [I] composition assumptions apply)",
                anchor.e_cell_ref_j * 1.0e15,
                anchor.eta_ref,
                recovery_eta
            ),
        )
    } else {
        (
            "[I]",
            format!(
                "{UNCALIBRATED} analytical DVFS projection ({}, {}, {:.2} V, {:.2} K, Q={:.0}, f={:.3e} Hz); not measured silicon",
                arch.label(),
                corner.process.label(),
                corner.vdd_v,
                corner.temperature_k,
                corner.tank_q,
                frequency_hz
            ),
        )
    };
    Ok(DvfsPoint {
        arch,
        frequency_hz,
        ramp_energy_j: ramp_j,
        tank_loss_j: tank_j,
        cmos_switching_j: cmos_j,
        leakage_energy_j: leak_j,
        total_energy_j: total_j,
        edp_js,
        power_w,
        recovery_eta,
        savings_vs_cmos,
        calibrated,
        provenance_tag,
        provenance_note,
    })
}

impl crate::system_envelope::DvfsTerms {
    pub(crate) fn at(temp_k: f64, q: f64) -> Result<Self, String> {
        let a = load_stage2_anchor().map_err(|e| e.to_string())?;
        Ok(Self::from_anchor(&a, temp_k, q))
    }

    pub(crate) fn from_anchor(a: &Stage2Anchor, temp_k: f64, q: f64) -> Self {
        let swing = a.tank_total_f / a.tank_load_f * FRAC_PI_4;
        let loss = a.loss_tank_ref_norm * swing / a.tank_frac_ref;
        let tt = ProcessCorner::Tt;
        let v = STAGE2_ANCHOR_VDD_V;
        Self {
            d_j: a.d_ref_j,
            leak_w: a.p_leak_2lal_ref_w,
            leak_scale: leakage_multiplier(tt, v, temp_k),
            k: a.x_ref * derived_rc_scale(tt, v, temp_k) / STAGE2_ANCHOR_FREQ_HZ,
            loss_zero: loss / q,
            loss_slope: loss * 2.0 * PI * a.tank_path_ohm * a.tank_load_f,
            clamp_hz: tank_loss_clamp_freq_hz(q, a),
            s2lal: S2LAL_RAIL_MULT,
        }
    }
}
