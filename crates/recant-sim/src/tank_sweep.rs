#![doc = "Adiabatic 2LAL/S2LAL resonant-clock frequency, phase-skew, and load-capacitance perturbation sweeps."]

use std::f64::consts::PI;
use std::fmt;

use crate::delivery::loaded_q;
use crate::park::reconnection_spark_j;
use crate::presets::ASAP7;
use crate::ramp::{XI_SINE, resistive_loss_per_cycle_j};
use crate::tank::{adler_lock_range_hz, lc_frequency_hz, tank_loss_per_cycle_j};
use crate::waveform::{FLAT_TOP_SLOPE_RATIO, flat_top_droop, sine_droop};

#[doc = "Maximum total points permitted in one multi-dimensional resonant perturbation sweep."]
pub const MAX_SWEEP_POINTS: usize = 65_536;

#[doc = "Power-clock waveform family used for adiabatic charging and peak/valley handoff droop."]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockWaveform {
    #[doc = "Single-tone sinusoidal power clock `Vdd/2 * (1 + sin(theta))`."]
    Sine,
    #[doc = "First plus third harmonic flat-top power clock with lower peak droop and `45/32` slope ratio."]
    FlatTop,
}

#[doc = "Error returned when resonant adiabatic clock parameters or sweep inputs are invalid."]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResonantSweepError {
    #[doc = "A floating-point input is NaN or infinite."]
    NonFiniteInput,
    #[doc = "A strictly positive parameter (frequency, Vdd, nominal load, Q_tank) was `<= 0`."]
    NonPositiveParameter,
    #[doc = "A non-negative parameter (tank capacitance, resistance, injection ratio) was negative."]
    NegativeParameter,
    #[doc = "Target minimum recovery efficiency lies outside `[0.0, 1.0]`."]
    InvalidMarginTarget,
    #[doc = "Relative load capacitance mismatch `delta_C / C_0` was `<= -1.0`."]
    InvalidLoadMismatch,
    #[doc = "Phase skew magnitude exceeded `pi` radians."]
    InvalidPhaseSkew,
    #[doc = "A sweep input slice was empty."]
    EmptySweep,
    #[doc = "Grid sweep cardinality exceeded `MAX_SWEEP_POINTS`."]
    SweepTooLarge,
}

impl fmt::Display for ResonantSweepError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NonFiniteInput => "non-finite resonant clock parameter",
            Self::NonPositiveParameter => "strictly positive resonant clock parameter was <= 0",
            Self::NegativeParameter => "non-negative resonant clock parameter was < 0",
            Self::InvalidMarginTarget => "min_recovery_efficiency must be in [0.0, 1.0]",
            Self::InvalidLoadMismatch => "load_mismatch_frac must be strictly greater than -1.0",
            Self::InvalidPhaseSkew => "phase_skew_rad magnitude must be <= pi",
            Self::EmptySweep => "resonant sweep input slice must not be empty",
            Self::SweepTooLarge => "resonant sweep grid exceeds MAX_SWEEP_POINTS",
        })
    }
}

impl std::error::Error for ResonantSweepError {}

#[doc = "Configuration of an adiabatic 2LAL/S2LAL resonant RLC power-clock tank and logic load."]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResonantClockConfig {
    #[doc = "Nominal resonant power-clock frequency `f_0`, hertz."]
    pub nominal_frequency_hz: f64,
    #[doc = "Peak-to-peak power-clock rail swing `Vdd`, volts."]
    pub vdd_v: f64,
    #[doc = "Nominal switched logic load capacitance `C_0`, farads."]
    pub nominal_load_f: f64,
    #[doc = "Fixed tank-side capacitance (ballast and package) `C_t`, farads."]
    pub tank_cap_f: f64,
    #[doc = "Effective parallel adiabatic channel on-resistance `R_ch`, ohms."]
    pub channel_ohm: f64,
    #[doc = "Series delivery-path resistance `R_path` from tank to die load, ohms."]
    pub path_ohm: f64,
    #[doc = "Unloaded tank quality factor `Q_tank`."]
    pub q_tank: f64,
    #[doc = "Adler injection-locking current ratio `I_inj / I_osc`."]
    pub injection_ratio: f64,
    #[doc = "Power-clock waveform family (`Sine` or `FlatTop`)."]
    pub waveform: ClockWaveform,
    #[doc = "Minimum acceptable charge-recovery efficiency target in `[0.0, 1.0]` for margin reporting."]
    pub min_recovery_efficiency: f64,
}

impl ResonantClockConfig {
    #[doc = "Representative ASAP7-grounded 2LAL/S2LAL 50 pF bank driven by a resonant LC tank at `nominal_frequency_hz`."]
    pub fn s2lal_asap7_nominal(nominal_frequency_hz: f64) -> Self {
        let nominal_load_f = 50.0e-12;
        let tau_hi = ASAP7.tau_stage_s().map_or(15.0e-12, |(_, hi)| hi);
        Self {
            nominal_frequency_hz,
            vdd_v: ASAP7.vdd_nominal_v,
            nominal_load_f,
            tank_cap_f: 10.0e-12,
            channel_ohm: tau_hi / nominal_load_f,
            path_ohm: 0.05,
            q_tank: 120.0,
            injection_ratio: 0.2,
            waveform: ClockWaveform::Sine,
            min_recovery_efficiency: 0.85,
        }
    }

    #[doc = "Validate all physical bounds and finiteness of this resonant clock configuration."]
    pub fn validate(&self) -> Result<(), ResonantSweepError> {
        let all_finite = [
            self.nominal_frequency_hz,
            self.vdd_v,
            self.nominal_load_f,
            self.tank_cap_f,
            self.channel_ohm,
            self.path_ohm,
            self.q_tank,
            self.injection_ratio,
            self.min_recovery_efficiency,
        ]
        .iter()
        .all(|v| v.is_finite());
        if !all_finite {
            return Err(ResonantSweepError::NonFiniteInput);
        }
        if self.nominal_frequency_hz <= 0.0
            || self.vdd_v <= 0.0
            || self.nominal_load_f <= 0.0
            || self.q_tank <= 0.0
        {
            return Err(ResonantSweepError::NonPositiveParameter);
        }
        if self.tank_cap_f < 0.0
            || self.channel_ohm < 0.0
            || self.path_ohm < 0.0
            || self.injection_ratio < 0.0
        {
            return Err(ResonantSweepError::NegativeParameter);
        }
        if !(0.0..=1.0).contains(&self.min_recovery_efficiency) {
            return Err(ResonantSweepError::InvalidMarginTarget);
        }
        Ok(())
    }

    #[doc = "Compute the tank inductance `L_t = 1 / ((2*pi*f_0)^2 * (C_t + C_0))` resonant at `nominal_frequency_hz`."]
    pub fn nominal_tank_inductance_h(&self) -> Result<f64, ResonantSweepError> {
        self.validate()?;
        let w0 = 2.0 * PI * self.nominal_frequency_hz;
        let l = 1.0 / (w0 * w0 * (self.tank_cap_f + self.nominal_load_f));
        if !(l.is_finite() && l > 0.0) {
            return Err(ResonantSweepError::NonFiniteInput);
        }
        Ok(l)
    }
}

#[doc = "Per-point adiabatic energy, charge-recovery efficiency, non-adiabatic dissipation, and lock/margin metrics."]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResonantPointMetrics {
    #[doc = "Operating power-clock frequency `f`, hertz."]
    pub frequency_hz: f64,
    #[doc = "Actual tank natural resonant frequency under the perturbed load capacitance, hertz."]
    pub resonant_frequency_hz: f64,
    #[doc = "Fractional detuning `(frequency_hz - resonant_frequency_hz) / resonant_frequency_hz`."]
    pub detuning_frac: f64,
    #[doc = "Applied inter-phase clock skew `delta_phi`, radians."]
    pub phase_skew_rad: f64,
    #[doc = "Applied relative load-capacitance mismatch `delta_C / C_0`."]
    pub load_mismatch_frac: f64,
    #[doc = "Perturbed load capacitance `C_L = C_0 * (1 + load_mismatch_frac)`, farads."]
    pub load_f: f64,
    #[doc = "Loaded tank quality factor behind the delivery-path series resistance."]
    pub loaded_q: f64,
    #[doc = "Adler injection-locking half-range around `resonant_frequency_hz`, hertz."]
    pub adler_lock_range_hz: f64,
    #[doc = "Whether `|frequency_hz - resonant_frequency_hz| <= adler_lock_range_hz`."]
    pub within_adler_lock: bool,
    #[doc = "Irreversible CMOS reference full-swing energy `C_L * Vdd^2`, joules."]
    pub cmos_ref_energy_j: f64,
    #[doc = "Adiabatic resistive channel dissipation per cycle, joules."]
    pub adiabatic_channel_loss_j: f64,
    #[doc = "Resonant tank and delivery-path ESR dissipation per cycle, joules."]
    pub tank_loss_j: f64,
    #[doc = "Non-adiabatic switching dissipation induced by clock phase skew, joules."]
    pub skew_switching_loss_j: f64,
    #[doc = "Non-adiabatic switched-LC clamp dissipation induced by tank detuning, joules."]
    pub detuning_loss_j: f64,
    #[doc = "Total non-adiabatic switching dissipation (`skew_switching_loss_j + detuning_loss_j`), joules."]
    pub non_adiabatic_loss_j: f64,
    #[doc = "Total per-cycle energy dissipation across channel, tank, skew, and detuning, joules."]
    pub total_loss_j: f64,
    #[doc = "Charge-recovery efficiency `clamp(1 - total_loss_j / cmos_ref_energy_j, 0, 1)`."]
    pub charge_recovery_efficiency: f64,
    #[doc = "Recovery efficiency drop relative to the unperturbed nominal resonant point (`eta_nom - eta`)."]
    pub recovery_degradation: f64,
    #[doc = "Margin above the configured recovery floor (`charge_recovery_efficiency - min_recovery_efficiency`)."]
    pub recovery_margin: f64,
    #[doc = "Whether `charge_recovery_efficiency >= min_recovery_efficiency`."]
    pub within_recovery_margin: bool,
}

#[doc = "Aggregated report across a deterministic resonant adiabatic clock perturbation sweep."]
#[derive(Debug, Clone, PartialEq)]
pub struct ResonantSweepReport {
    #[doc = "Unperturbed nominal charge-recovery efficiency at `(f_0, delta_phi = 0, delta_C = 0)`."]
    pub nominal_recovery_efficiency: f64,
    #[doc = "Evaluated sweep points in deterministic input order."]
    pub points: Vec<ResonantPointMetrics>,
    #[doc = "Minimum charge-recovery efficiency observed across all sweep points."]
    pub min_recovery_efficiency: f64,
    #[doc = "Maximum recovery efficiency degradation observed across all sweep points."]
    pub max_recovery_degradation: f64,
    #[doc = "Worst-case recovery margin (`min(eta - min_recovery_efficiency)`) across all sweep points."]
    pub worst_recovery_margin: f64,
    #[doc = "Peak non-adiabatic switching dissipation per cycle observed across all sweep points, joules."]
    pub max_non_adiabatic_loss_j: f64,
    #[doc = "Count of sweep points falling outside the Adler injection-lock range."]
    pub lock_violations: usize,
    #[doc = "Count of sweep points falling below `min_recovery_efficiency`."]
    pub margin_violations: usize,
}

fn evaluate_raw_point(
    cfg: &ResonantClockConfig,
    frequency_hz: f64,
    phase_skew_rad: f64,
    load_mismatch_frac: f64,
    tank_inductance_h: f64,
    nominal_eta: Option<f64>,
) -> Result<ResonantPointMetrics, ResonantSweepError> {
    if !(frequency_hz.is_finite()
        && phase_skew_rad.is_finite()
        && load_mismatch_frac.is_finite()
        && tank_inductance_h.is_finite())
    {
        return Err(ResonantSweepError::NonFiniteInput);
    }
    if frequency_hz <= 0.0 || tank_inductance_h <= 0.0 {
        return Err(ResonantSweepError::NonPositiveParameter);
    }
    if phase_skew_rad.abs() > PI {
        return Err(ResonantSweepError::InvalidPhaseSkew);
    }
    if load_mismatch_frac <= -1.0 {
        return Err(ResonantSweepError::InvalidLoadMismatch);
    }
    let load_f = cfg.nominal_load_f * (1.0 + load_mismatch_frac);
    let total_cap_f = cfg.tank_cap_f + load_f;
    if !(load_f.is_finite() && load_f > 0.0 && total_cap_f.is_finite() && total_cap_f > 0.0) {
        return Err(ResonantSweepError::NonFiniteInput);
    }
    let resonant_frequency_hz = lc_frequency_hz(tank_inductance_h, total_cap_f);
    let detuning_frac = (frequency_hz - resonant_frequency_hz) / resonant_frequency_hz;
    let q_loaded = if cfg.path_ohm == 0.0 {
        cfg.q_tank
    } else {
        loaded_q(cfg.q_tank, frequency_hz, cfg.path_ohm, load_f)
    };
    let adler_lock_range_hz =
        adler_lock_range_hz(resonant_frequency_hz, q_loaded, cfg.injection_ratio);
    let within_adler_lock = (frequency_hz - resonant_frequency_hz).abs() <= adler_lock_range_hz;
    let (slope_ratio, droop) = match cfg.waveform {
        ClockWaveform::Sine => (1.0, sine_droop(phase_skew_rad.abs())),
        ClockWaveform::FlatTop => (FLAT_TOP_SLOPE_RATIO, flat_top_droop(phase_skew_rad.abs())),
    };
    let cmos_ref_energy_j = load_f * cfg.vdd_v * cfg.vdd_v;
    let adiabatic_channel_loss_j = resistive_loss_per_cycle_j(
        XI_SINE * slope_ratio,
        cfg.channel_ohm,
        load_f,
        0.5 / frequency_hz,
        cfg.vdd_v,
    );
    let tank_loss_j = slope_ratio * tank_loss_per_cycle_j(total_cap_f, cfg.vdd_v, q_loaded);
    let skew_switching_loss_j = 2.0 * reconnection_spark_j(load_f, 0.5 * cfg.vdd_v * droop);
    let detune_arg = (resonant_frequency_hz / frequency_hz - 1.0).abs().min(1.0);
    let detuning_loss_j =
        total_cap_f * cfg.vdd_v * cfg.vdd_v * (0.5 * PI * detune_arg).sin().powi(2);
    let non_adiabatic_loss_j = skew_switching_loss_j + detuning_loss_j;
    let total_loss_j = adiabatic_channel_loss_j + tank_loss_j + non_adiabatic_loss_j;
    if !(total_loss_j.is_finite() && cmos_ref_energy_j.is_finite() && cmos_ref_energy_j > 0.0) {
        return Err(ResonantSweepError::NonFiniteInput);
    }
    let eta = (1.0 - total_loss_j / cmos_ref_energy_j).clamp(0.0, 1.0);
    let recovery_degradation = nominal_eta.map_or(0.0, |nom| nom - eta);
    let recovery_margin = eta - cfg.min_recovery_efficiency;
    Ok(ResonantPointMetrics {
        frequency_hz,
        resonant_frequency_hz,
        detuning_frac,
        phase_skew_rad,
        load_mismatch_frac,
        load_f,
        loaded_q: q_loaded,
        adler_lock_range_hz,
        within_adler_lock,
        cmos_ref_energy_j,
        adiabatic_channel_loss_j,
        tank_loss_j,
        skew_switching_loss_j,
        detuning_loss_j,
        non_adiabatic_loss_j,
        total_loss_j,
        charge_recovery_efficiency: eta,
        recovery_degradation,
        recovery_margin,
        within_recovery_margin: recovery_margin >= 0.0,
    })
}

fn tank_inductance_for(
    cfg: &ResonantClockConfig,
    frequency_hz: f64,
    retune_tank_to_frequency: bool,
) -> Result<f64, ResonantSweepError> {
    if !retune_tank_to_frequency {
        return cfg.nominal_tank_inductance_h();
    }
    if !frequency_hz.is_finite() {
        return Err(ResonantSweepError::NonFiniteInput);
    }
    if frequency_hz <= 0.0 {
        return Err(ResonantSweepError::NonPositiveParameter);
    }
    let w = 2.0 * PI * frequency_hz;
    let l = 1.0 / (w * w * (cfg.tank_cap_f + cfg.nominal_load_f));
    if !(l.is_finite() && l > 0.0) {
        return Err(ResonantSweepError::NonFiniteInput);
    }
    Ok(l)
}

#[doc = "Evaluate a single resonant adiabatic clock operating point `(frequency_hz, phase_skew_rad, load_mismatch_frac)`."]
pub fn evaluate_resonant_point(
    cfg: &ResonantClockConfig,
    frequency_hz: f64,
    phase_skew_rad: f64,
    load_mismatch_frac: f64,
    retune_tank_to_frequency: bool,
) -> Result<ResonantPointMetrics, ResonantSweepError> {
    cfg.validate()?;
    let nom_l = cfg.nominal_tank_inductance_h()?;
    let nom = evaluate_raw_point(cfg, cfg.nominal_frequency_hz, 0.0, 0.0, nom_l, None)?;
    let l = tank_inductance_for(cfg, frequency_hz, retune_tank_to_frequency)?;
    evaluate_raw_point(
        cfg,
        frequency_hz,
        phase_skew_rad,
        load_mismatch_frac,
        l,
        Some(nom.charge_recovery_efficiency),
    )
}

#[doc = "Sweep operating frequency against a fixed nominal resonant tank inductance."]
pub fn sweep_frequency(
    cfg: &ResonantClockConfig,
    frequencies_hz: &[f64],
    phase_skew_rad: f64,
    load_mismatch_frac: f64,
) -> Result<ResonantSweepReport, ResonantSweepError> {
    sweep_perturbation_grid(
        cfg,
        frequencies_hz,
        &[phase_skew_rad],
        &[load_mismatch_frac],
        false,
    )
}

#[doc = "Sweep operating frequency while retuning the nominal tank inductance to each frequency."]
pub fn sweep_frequency_retuned(
    cfg: &ResonantClockConfig,
    frequencies_hz: &[f64],
    phase_skew_rad: f64,
    load_mismatch_frac: f64,
) -> Result<ResonantSweepReport, ResonantSweepError> {
    sweep_perturbation_grid(
        cfg,
        frequencies_hz,
        &[phase_skew_rad],
        &[load_mismatch_frac],
        true,
    )
}

#[doc = "Sweep clock phase skew `delta_phi` (radians) at fixed operating frequency and load mismatch."]
pub fn sweep_phase_skew(
    cfg: &ResonantClockConfig,
    frequency_hz: f64,
    phase_skews_rad: &[f64],
    load_mismatch_frac: f64,
) -> Result<ResonantSweepReport, ResonantSweepError> {
    sweep_perturbation_grid(
        cfg,
        &[frequency_hz],
        phase_skews_rad,
        &[load_mismatch_frac],
        false,
    )
}

#[doc = "Sweep relative load-capacitance mismatch `delta_C / C_0` at fixed operating frequency and skew."]
pub fn sweep_load_capacitance_mismatch(
    cfg: &ResonantClockConfig,
    frequency_hz: f64,
    phase_skew_rad: f64,
    load_mismatches_frac: &[f64],
) -> Result<ResonantSweepReport, ResonantSweepError> {
    sweep_perturbation_grid(
        cfg,
        &[frequency_hz],
        &[phase_skew_rad],
        load_mismatches_frac,
        false,
    )
}

#[doc = "Deterministically sweep the Cartesian grid `frequencies_hz x phase_skews_rad x load_mismatches_frac`."]
pub fn sweep_perturbation_grid(
    cfg: &ResonantClockConfig,
    frequencies_hz: &[f64],
    phase_skews_rad: &[f64],
    load_mismatches_frac: &[f64],
    retune_tank_to_frequency: bool,
) -> Result<ResonantSweepReport, ResonantSweepError> {
    cfg.validate()?;
    if frequencies_hz.is_empty() || phase_skews_rad.is_empty() || load_mismatches_frac.is_empty() {
        return Err(ResonantSweepError::EmptySweep);
    }
    let total = frequencies_hz
        .len()
        .checked_mul(phase_skews_rad.len())
        .and_then(|n| n.checked_mul(load_mismatches_frac.len()))
        .ok_or(ResonantSweepError::SweepTooLarge)?;
    if total > MAX_SWEEP_POINTS {
        return Err(ResonantSweepError::SweepTooLarge);
    }
    let nom_l = cfg.nominal_tank_inductance_h()?;
    let nom_eta = evaluate_raw_point(cfg, cfg.nominal_frequency_hz, 0.0, 0.0, nom_l, None)?
        .charge_recovery_efficiency;
    let mut points = Vec::with_capacity(total);
    let (mut min_eta, mut max_deg, mut worst_margin) =
        (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY);
    let (mut max_non_ad, mut lock_violations, mut margin_violations) = (0.0_f64, 0_usize, 0_usize);
    for &freq in frequencies_hz {
        let l = tank_inductance_for(cfg, freq, retune_tank_to_frequency)?;
        for &skew in phase_skews_rad {
            for &mismatch in load_mismatches_frac {
                let p = evaluate_raw_point(cfg, freq, skew, mismatch, l, Some(nom_eta))?;
                min_eta = min_eta.min(p.charge_recovery_efficiency);
                max_deg = max_deg.max(p.recovery_degradation);
                worst_margin = worst_margin.min(p.recovery_margin);
                max_non_ad = max_non_ad.max(p.non_adiabatic_loss_j);
                lock_violations += usize::from(!p.within_adler_lock);
                margin_violations += usize::from(!p.within_recovery_margin);
                points.push(p);
            }
        }
    }
    Ok(ResonantSweepReport {
        nominal_recovery_efficiency: nom_eta,
        points,
        min_recovery_efficiency: min_eta,
        max_recovery_degradation: max_deg,
        worst_recovery_margin: worst_margin,
        max_non_adiabatic_loss_j: max_non_ad,
        lock_violations,
        margin_violations,
    })
}
