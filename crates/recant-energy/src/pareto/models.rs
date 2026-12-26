//! Per-architecture point builders and calibrated reference loaders for Pareto evaluation.

use recant_sim::optical_budget::{ModulatorTech, OpticalBudgetConfig, evaluate_optical_budget};
use recant_sim::photonic_mesh::MAX_PHOTONIC_STAGES;
use recant_sim::presets::ASAP7;
use recant_sim::presets_asap7::INVX1_LEAKAGE_W;
use recant_sim::tank_sweep::{ResonantClockConfig, evaluate_resonant_point};

use crate::adiabatic::{Calibration as AdiabaticCal, Clock, Crossover, Family};
use crate::measured::Table;
use crate::pareto::{
    Architecture, BreakevenValue, OperatingRegime, PairwiseBreakeven, ParetoError, ParetoPoint,
    adiabatic_vs_cmos_tank_q_breakeven, photonic_amortized_batch_breakeven,
    photonic_vs_adiabatic_max_depth, photonic_vs_adiabatic_symbol_rate_breakeven,
};
use crate::{BASELINE_A_TSV, CALIBRATED, UNCALIBRATED, WORD_BITS, default_set, estimate};

const STAGE2_REF_FREQ_HZ: f64 = 10.0e6;

pub(super) struct CalibratedRef {
    pub cmos_j_per_op: f64,
    pub cmos_ops_per_s: f64,
    pub cmos_area_mm2: f64,
    pub e_cell_mid_j: f64,
    pub d_mid_j: f64,
    pub eta_mid: f64,
    pub eta_ref_sweep: f64,
}

pub(super) fn load_calibrated_ref() -> Result<CalibratedRef, ParetoError> {
    let base = Table::parse(BASELINE_A_TSV, "workload").map_err(ParetoError::Model)?;
    let clock_hz = base.named_num("clock_hz").map_err(ParetoError::Model)?;
    let rows = base.select(&[]).map_err(ParetoError::Model)?;
    let mut items = Vec::with_capacity(rows.len());
    for r in rows {
        let e_j = r.num("energy_nj").map_err(ParetoError::Model)? * 1.0e-9;
        let cyc = r.num("cycles").map_err(ParetoError::Model)?;
        let ret = r.num("retired").map_err(ParetoError::Model)?;
        items.push((e_j / ret, clock_hz * ret / cyc));
    }
    items.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (cmos_j_per_op, cmos_ops_per_s) = items[items.len() / 2];
    let p = default_set();
    let e_cell_mid_j = 0.5 * (p.e_cell.lo + p.e_cell.hi) * cmos_j_per_op;
    let d_mid_j = 0.5 * (p.d.lo + p.d.hi) * cmos_j_per_op;
    let eta_mid = p.eta.0[p.eta.0.len() / 2];
    let cmos_area_mm2 =
        crate::scenario::baseline_a_core_area_cm2().map_err(ParetoError::Model)? * 100.0;
    let ref_tank = ResonantClockConfig::s2lal_asap7_nominal(STAGE2_REF_FREQ_HZ);
    let eta_ref_sweep = evaluate_resonant_point(&ref_tank, STAGE2_REF_FREQ_HZ, 0.0, 0.0, true)?
        .charge_recovery_efficiency;
    Ok(CalibratedRef {
        cmos_j_per_op,
        cmos_ops_per_s,
        cmos_area_mm2,
        e_cell_mid_j,
        d_mid_j,
        eta_mid,
        eta_ref_sweep,
    })
}

pub(super) struct AdiabaticPointSpec<'a> {
    pub id: &'a str,
    pub arch: Architecture,
    pub regime: OperatingRegime,
    pub label: &'a str,
    pub freq_hz: f64,
    pub q_tank: f64,
    pub vdd_scale: f64,
    pub leak_scale: f64,
    pub is_stage2_pick: bool,
}

pub(super) fn build_adiabatic_point(
    spec: AdiabaticPointSpec<'_>,
    ref_cal: &CalibratedRef,
) -> Result<ParetoPoint, ParetoError> {
    let res_scale = if spec.regime == OperatingRegime::Cryo77K {
        0.70
    } else {
        1.0
    };
    let mut tank_cfg = ResonantClockConfig::s2lal_asap7_nominal(spec.freq_hz);
    tank_cfg.q_tank = spec.q_tank;
    tank_cfg.vdd_v = ASAP7.vdd_nominal_v * spec.vdd_scale;
    tank_cfg.channel_ohm *= res_scale;
    let pt = evaluate_resonant_point(&tank_cfg, spec.freq_hz, 0.0, 0.0, true)?;
    let rail_mult = match spec.arch {
        Architecture::Adiabatic2Lal => 1.0,
        Architecture::AdiabaticS2lal => 1.85,
        _ => 1.0,
    };
    let (eta_used, e_op_j) = if spec.is_stage2_pick && spec.arch == Architecture::Adiabatic2Lal {
        let e = ref_cal.e_cell_mid_j + (1.0 - ref_cal.eta_mid) * ref_cal.d_mid_j;
        (ref_cal.eta_mid, e)
    } else {
        let ref_loss_frac = (1.0 - ref_cal.eta_ref_sweep).max(1.0e-12);
        let bank_loss_frac = ((1.0 - ref_cal.eta_mid)
            * ((1.0 - pt.charge_recovery_efficiency) / ref_loss_frac))
            .clamp(0.0, 1.0);
        let eta = 1.0 - bank_loss_frac;
        let v2 = spec.vdd_scale * spec.vdd_scale;
        let leak_ref_10m_j = (2.0 * WORD_BITS as f64 * INVX1_LEAKAGE_W) / STAGE2_REF_FREQ_HZ;
        let e_cell_res_ref_j = (ref_cal.e_cell_mid_j - leak_ref_10m_j).max(0.0);
        let cell_res_j =
            rail_mult * v2 * res_scale * e_cell_res_ref_j * (spec.freq_hz / STAGE2_REF_FREQ_HZ);
        let leak_j = (2.0
            * WORD_BITS as f64
            * rail_mult
            * INVX1_LEAKAGE_W
            * spec.leak_scale
            * spec.vdd_scale)
            / spec.freq_hz;
        let bank_j = rail_mult * v2 * bank_loss_frac * ref_cal.d_mid_j;
        (eta, cell_res_j + leak_j + bank_j)
    };
    let (calibrated, provenance_tag, provenance_note) = if spec.is_stage2_pick
        && spec.arch == Architecture::Adiabatic2Lal
    {
        (
            true,
            "[SIM on I]",
            format!(
                "{CALIBRATED} (stage2-10MHz, sim inputs; gate closed; eta={eta_used:.4}); [I] composition assumptions apply"
            ),
        )
    } else if spec.regime == OperatingRegime::Cryo77K {
        (
            false,
            "[I]",
            format!(
                "{UNCALIBRATED} 77 K cryogenic analytical projection (Q={:.0}, eta={eta_used:.4}); not measured silicon",
                spec.q_tank
            ),
        )
    } else {
        (
            false,
            "[I]",
            format!(
                "{UNCALIBRATED} off-pick resonant tank sweep (Q={:.0}, eta={eta_used:.4}); not measured silicon",
                spec.q_tank
            ),
        )
    };
    let area_scale = if spec.arch == Architecture::AdiabaticS2lal {
        4.2
    } else {
        2.5
    };
    Ok(ParetoPoint {
        id: spec.id.to_string(),
        architecture: spec.arch,
        regime: spec.regime,
        label: spec.label.to_string(),
        frequency_hz: spec.freq_hz,
        energy_per_op_j: e_op_j,
        latency_s: 1.0 / spec.freq_hz,
        power_w: e_op_j * spec.freq_hz,
        fidelity: 1.0,
        area_proxy_mm2: ref_cal.cmos_area_mm2 * area_scale,
        calibrated,
        provenance_tag,
        provenance_note,
    })
}

pub(super) fn build_photonic_point(
    id: &str,
    regime: OperatingRegime,
    label: &str,
    cfg: &OpticalBudgetConfig,
) -> Result<ParetoPoint, ParetoError> {
    let m = evaluate_optical_budget(cfg)?;
    let arch = match cfg.tech {
        ModulatorTech::ThermoOpticSi => Architecture::PhotonicClementsSi,
        ModulatorTech::ElectroOpticLiNbO3 => Architecture::PhotonicClementsLn,
    };
    let cryo = if regime == OperatingRegime::Cryo77K {
        "77 K cryogenic "
    } else {
        ""
    };
    Ok(ParetoPoint {
        id: id.to_string(),
        architecture: arch,
        regime,
        label: label.to_string(),
        frequency_hz: m.f_sym_hz,
        energy_per_op_j: m.e_op_j,
        latency_s: m.latency_s,
        power_w: m.p_total_w,
        fidelity: m.unitary_fidelity,
        area_proxy_mm2: m.area_proxy_mm2,
        calibrated: false,
        provenance_tag: "[I]",
        provenance_note: format!(
            "{UNCALIBRATED} {cryo}analytical photonic Clements budget ({}, N={}, D={}, loss={:.2} dB, SNR={:.1} dB); not measured silicon",
            cfg.tech.label(),
            m.num_modes,
            m.optical_depth,
            m.total_loss_db,
            m.snr_db
        ),
    })
}

pub(super) fn build_cmos_point(
    id: &str,
    regime: OperatingRegime,
    label: &str,
    freq_scale: f64,
    vdd_scale: f64,
    ref_cal: &CalibratedRef,
) -> ParetoPoint {
    let freq_hz = ref_cal.cmos_ops_per_s * freq_scale;
    let e_op_j = ref_cal.cmos_j_per_op * vdd_scale * vdd_scale;
    let is_baseline_ref = regime == OperatingRegime::RoomTempBalanced
        && (freq_scale - 1.0).abs() < 1.0e-12
        && (vdd_scale - 1.0).abs() < 1.0e-12;
    let (provenance_tag, provenance_note) = if is_baseline_ref {
        (
            "[S]",
            format!(
                "{UNCALIBRATED} Baseline A PicoRV32 500 MHz post-route SDF/OpenSTA gate-level simulation; not measured silicon"
            ),
        )
    } else {
        (
            "[I]",
            format!(
                "{UNCALIBRATED} analytical voltage/frequency scaling from Baseline A gate-level reference; not measured silicon"
            ),
        )
    };
    ParetoPoint {
        id: id.to_string(),
        architecture: Architecture::Rv32iCmos,
        regime,
        label: label.to_string(),
        frequency_hz: freq_hz,
        energy_per_op_j: e_op_j,
        latency_s: 1.0 / freq_hz,
        power_w: e_op_j * freq_hz,
        fidelity: 1.0,
        area_proxy_mm2: ref_cal.cmos_area_mm2,
        calibrated: false,
        provenance_tag,
        provenance_note,
    }
}

pub(super) struct RegimeBreakevenCtx {
    pub vdd_scale: f64,
    pub leak_scale: f64,
    pub res_scale: f64,
}

pub(super) fn build_regime_breakevens(
    regime: OperatingRegime,
    ref_cal: &CalibratedRef,
    ctx: RegimeBreakevenCtx,
    tank_cfg: &ResonantClockConfig,
    phot_ln: &OpticalBudgetConfig,
    adiabatic_e_j: f64,
) -> Result<Vec<PairwiseBreakeven>, ParetoError> {
    let v2 = ctx.vdd_scale * ctx.vdd_scale;
    let cmos_regime_j = ref_cal.cmos_j_per_op * v2;
    let circulated_regime_j = ref_cal.d_mid_j * v2;
    let cell_regime_j = ref_cal.e_cell_mid_j * v2 * ctx.res_scale;
    let q_be = adiabatic_vs_cmos_tank_q_breakeven(
        tank_cfg,
        circulated_regime_j,
        cell_regime_j,
        cmos_regime_j,
    )?;
    let p_set = default_set();
    let est = estimate(
        &p_set,
        &[
            ("forward", 100),
            ("uncompute", 100),
            ("burn", 0),
            ("park", 0),
            ("memory", 0),
            ("control", 0),
            ("io", 0),
        ],
        "forward",
        None,
    )
    .map_err(ParetoError::Model)?;
    let mut ad_cal = AdiabaticCal::asap7();
    ad_cal.vdd_v *= ctx.vdd_scale;
    ad_cal.resistance_ohm *= ctx.res_scale;
    ad_cal.leakage_w *= ctx.leak_scale * ctx.vdd_scale;
    let ad_sweep = ad_cal
        .sweep(
            Family::Lal2,
            &est,
            cmos_regime_j,
            Clock::Hertz(&[1.0e5, 1.0e7]),
        )
        .map_err(ParetoError::Model)?;
    let freq_be = match ad_sweep.crossover {
        Crossover::Never => BreakevenValue::Never,
        Crossover::Tangent(hz) => BreakevenValue::At(hz),
        Crossover::Band { low_hz, high_hz } => BreakevenValue::Band {
            low: low_hz,
            high: high_hz,
        },
    };
    let f_sym_be = photonic_vs_adiabatic_symbol_rate_breakeven(phot_ln, adiabatic_e_j)?;
    let max_depth =
        photonic_vs_adiabatic_max_depth(phot_ln, MAX_PHOTONIC_STAGES, adiabatic_e_j, 0.90)?;
    let depth_be = max_depth.map_or(BreakevenValue::Never, |d| BreakevenValue::At(d as f64));
    let batch_be = photonic_amortized_batch_breakeven(
        phot_ln,
        phot_ln.tech.default_reconfig_time_s(),
        cmos_regime_j,
    )?;
    Ok(vec![
        PairwiseBreakeven {
            name: format!("{}_2lal_vs_cmos_freq", regime.key()),
            challenger: Architecture::Adiabatic2Lal,
            reference: Architecture::Rv32iCmos,
            parameter: "clock_frequency_hz",
            unit: "Hz",
            value: freq_be,
            provenance_tag: "[I]",
            note: "Regime-conditioned RC-model 2LAL frequency band beating RV32I CMOS (analytical extrapolation; requires T_ramp >> RC)".into(),
        },
        PairwiseBreakeven {
            name: format!("{}_2lal_vs_cmos_tank_q", regime.key()),
            challenger: Architecture::Adiabatic2Lal,
            reference: Architecture::Rv32iCmos,
            parameter: "tank_q",
            unit: "dimensionless",
            value: q_be,
            provenance_tag: "[I]",
            note: "Minimum resonant LC tank Q for 2LAL to beat RV32I CMOS at regime clock and Vdd"
                .into(),
        },
        PairwiseBreakeven {
            name: format!("{}_photonic_ln_vs_2lal_fsym", regime.key()),
            challenger: Architecture::PhotonicClementsLn,
            reference: Architecture::Adiabatic2Lal,
            parameter: "f_sym_hz",
            unit: "Hz",
            value: f_sym_be,
            provenance_tag: "[I]",
            note: "Optical symbol rate above which LiNbO3 Clements beats 2LAL energy/op".into(),
        },
        PairwiseBreakeven {
            name: format!("{}_photonic_ln_vs_2lal_max_depth", regime.key()),
            challenger: Architecture::PhotonicClementsLn,
            reference: Architecture::Adiabatic2Lal,
            parameter: "optical_depth",
            unit: "stages",
            value: depth_be,
            provenance_tag: "[I]",
            note: "Maximum Clements optical depth beating 2LAL at >= 0.90 unitary fidelity".into(),
        },
        PairwiseBreakeven {
            name: format!("{}_photonic_ln_vs_cmos_batch", regime.key()),
            challenger: Architecture::PhotonicClementsLn,
            reference: Architecture::Rv32iCmos,
            parameter: "batch_symbols",
            unit: "symbols",
            value: batch_be,
            provenance_tag: "[I]",
            note: "Minimum symbols per reconfiguration amortizing LiNbO3 setup below regime CMOS"
                .into(),
        },
    ])
}
