//! Validation and deterministic waveform evaluation for [`super::ClockDiagramSpec`].

use std::f64::consts::PI;

use recant_sim::waveform::flat_top;

use super::{
    ClockDiagramSpec, ClockProtocol, ClockSvgError, ClockTimelineData, ClockWaveShape,
    MAX_CLOCK_SAMPLES, MAX_SWEEP_PLOT_POINTS,
};

pub(super) fn validate_timeline(data: &ClockTimelineData) -> Result<(), ClockSvgError> {
    validate_spec(&data.spec)?;
    if !(data.reference_droop_5deg.is_finite() && data.slope_ratio.is_finite()) {
        return Err(ClockSvgError::NonFiniteOrInvalidMetric(
            "non-finite reference droop or slope ratio".to_string(),
        ));
    }
    if data.ticks.len() != data.spec.samples_per_cycle + 1
        || data.ticks.iter().any(|t| !t.is_finite())
    {
        return Err(ClockSvgError::NonFiniteOrInvalidMetric(
            "invalid or non-finite timeline ticks".to_string(),
        ));
    }
    if data.windows.is_empty() || data.windows.len() > 32 {
        return Err(ClockSvgError::NonFiniteOrInvalidMetric(format!(
            "clock window count {} must be in 1..=32",
            data.windows.len()
        )));
    }
    for w in &data.windows {
        if !(w.tick_start.is_finite() && w.tick_end.is_finite() && w.tick_start <= w.tick_end) {
            return Err(ClockSvgError::NonFiniteOrInvalidMetric(
                "invalid or non-finite clock window".to_string(),
            ));
        }
    }
    if data.phases.len() != data.spec.protocol.phase_count() {
        return Err(ClockSvgError::NonFiniteOrInvalidMetric(
            "phase series count mismatches protocol".to_string(),
        ));
    }
    for ph in &data.phases {
        if ph.volts.len() != data.ticks.len()
            || ph.normalized.len() != data.ticks.len()
            || ph.volts.iter().any(|v| !v.is_finite())
            || ph.normalized.iter().any(|v| !v.is_finite())
        {
            return Err(ClockSvgError::NonFiniteOrInvalidMetric(format!(
                "phase {} contains non-finite or mismatched samples",
                ph.name
            )));
        }
    }
    Ok(())
}

pub(super) fn validate_spec(spec: &ClockDiagramSpec) -> Result<(), ClockSvgError> {
    if spec.title.trim().is_empty() {
        return Err(ClockSvgError::EmptyLabel("title"));
    }
    if spec.provenance.source().trim().is_empty() {
        return Err(ClockSvgError::EmptyLabel("provenance.source"));
    }
    if spec.samples_per_cycle == 0 || spec.samples_per_cycle > MAX_CLOCK_SAMPLES {
        return Err(ClockSvgError::InvalidSampleCount(spec.samples_per_cycle));
    }
    if !spec.flat_fraction.is_finite() || !(0.0..=0.9).contains(&spec.flat_fraction) {
        return Err(ClockSvgError::InvalidFlatFraction);
    }
    spec.config
        .validate()
        .map_err(|e| ClockSvgError::NonFiniteOrInvalidMetric(e.to_string()))?;
    if spec.sweep.points.is_empty() || spec.sweep.points.len() > MAX_SWEEP_PLOT_POINTS {
        return Err(ClockSvgError::InvalidSweepLength(spec.sweep.points.len()));
    }
    let summary_vals = [
        spec.sweep.nominal_recovery_efficiency,
        spec.sweep.min_recovery_efficiency,
        spec.sweep.max_recovery_degradation,
        spec.sweep.worst_recovery_margin,
        spec.sweep.max_non_adiabatic_loss_j,
    ];
    if summary_vals.iter().any(|v| !v.is_finite()) {
        return Err(ClockSvgError::NonFiniteOrInvalidMetric(
            "non-finite sweep summary metric".to_string(),
        ));
    }
    for (i, pt) in spec.sweep.points.iter().enumerate() {
        let vals = [
            pt.frequency_hz,
            pt.resonant_frequency_hz,
            pt.detuning_frac,
            pt.phase_skew_rad,
            pt.load_mismatch_frac,
            pt.load_f,
            pt.loaded_q,
            pt.adler_lock_range_hz,
            pt.cmos_ref_energy_j,
            pt.adiabatic_channel_loss_j,
            pt.tank_loss_j,
            pt.skew_switching_loss_j,
            pt.detuning_loss_j,
            pt.non_adiabatic_loss_j,
            pt.total_loss_j,
            pt.charge_recovery_efficiency,
            pt.recovery_degradation,
            pt.recovery_margin,
        ];
        if vals.iter().any(|v| !v.is_finite())
            || pt.frequency_hz <= 0.0
            || pt.cmos_ref_energy_j <= 0.0
            || pt.total_loss_j < 0.0
            || pt.non_adiabatic_loss_j < 0.0
            || !(0.0..=1.0).contains(&pt.charge_recovery_efficiency)
        {
            return Err(ClockSvgError::NonFiniteOrInvalidMetric(format!(
                "sweep point {i} has non-finite or out-of-range values"
            )));
        }
    }
    Ok(())
}

pub(super) fn eval_phase_norm(
    protocol: ClockProtocol,
    shape: ClockWaveShape,
    flat_fraction: f64,
    phase: usize,
    tick: f64,
) -> f64 {
    let period = protocol.phase_count() as f64;
    let half = period * 0.5;
    let tau = (tick - phase as f64).rem_euclid(period);
    let ramp = 1.0 - flat_fraction;
    let peak = (ramp + half) * 0.5;
    let raw = match shape {
        ClockWaveShape::Trapezoidal => {
            if tau < ramp {
                if ramp > 0.0 { tau / ramp } else { 1.0 }
            } else if tau < half {
                1.0
            } else if tau < half + ramp {
                if ramp > 0.0 {
                    1.0 - (tau - half) / ramp
                } else {
                    0.0
                }
            } else {
                0.0
            }
        }
        ClockWaveShape::Sinusoidal => {
            let theta = PI * 0.5 + 2.0 * PI * (tau - peak) / period;
            0.5 * (1.0 + theta.sin())
        }
        ClockWaveShape::FlatTopHarmonic => {
            let theta = PI * 0.5 + 2.0 * PI * (tau - peak) / period;
            flat_top(theta)
        }
    };
    raw.clamp(0.0, 1.0)
}
