//! `[I]` UNCALIBRATED differential rotary traveling-wave oscillator (RTWO).
//!
//! The Möbius crossover inverts the voltage after one half-lap. The
//! passive Floquet mode gives the required sustaining gain. An ideal
//! distributed sustainer replaces this loss uniformly along the line,
//! preserving phase and the periodic part of the mode. Both passive and
//! sustained magnitudes are reported relative to tap zero.

mod matrix;
mod solve;

use crate::photonic::Complex;
use crate::presets_asap7::INVX1_INPUT_F;
use std::f64::consts::PI;

/// Shunt on one differential tap.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TapLoad {
    /// Switched load, farads.
    pub c_f: f64,
    /// Parallel loss, siemens.
    pub g_s: f64,
}

/// One half-lap of a uniform line with individually loaded nodes.
#[derive(Clone, Debug, PartialEq)]
pub struct RtwoConfig {
    /// Distance between adjacent taps, metres.
    pub segment_m: f64,
    /// Series loop resistance, ohms per metre.
    pub r_per_m: f64,
    /// Loop inductance, henries per metre.
    pub l_per_m: f64,
    /// Line capacitance, farads per metre.
    pub c_per_m: f64,
    /// Dielectric conductance, siemens per metre.
    pub g_per_m: f64,
    /// Two, four or eight loads, giving four, eight or sixteen phases.
    pub taps: Vec<TapLoad>,
}

impl Default for RtwoConfig {
    /// `[I]` Eight phases, 4 mm half-lap, 50 Ω unloaded line and the
    /// capacitance of 160 ASAP7 inverter inputs on each differential tap.
    fn default() -> Self {
        Self {
            segment_m: 1e-3,
            r_per_m: 1500.0,
            l_per_m: 4e-7,
            c_per_m: 1.6e-10,
            g_per_m: 0.002,
            taps: vec![
                TapLoad {
                    c_f: 160.0 * INVX1_INPUT_F,
                    g_s: 5e-6
                };
                4
            ],
        }
    }
}

impl RtwoConfig {
    /// Reject invalid geometry, active loads and unsupported phase counts.
    pub fn validate(&self) -> Result<(), &'static str> {
        let passive = |v: f64| v.is_finite() && v >= 0.0;
        if !matches!(self.taps.len(), 2 | 4 | 8)
            || ![self.segment_m, self.l_per_m, self.c_per_m]
                .iter()
                .all(|&v| passive(v) && v > 0.0)
            || !passive(self.r_per_m)
            || !passive(self.g_per_m)
            || !self.taps.iter().all(|t| passive(t.c_f) && passive(t.g_s))
        {
            return Err("invalid RTWO line or tap load");
        }
        Ok(())
    }
}

/// One phase referred to the real unit voltage of tap zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TapPhasor {
    /// Magnitude along the passive half-lap before loss compensation.
    pub passive_magnitude: f64,
    /// Sustained magnitude with the exponential attenuation removed.
    pub magnitude: f64,
    /// Unwrapped degrees, with the second half displaced by −180 degrees.
    pub phase_deg: f64,
    /// Shortest signed departure from −360 k/N, degrees.
    pub phase_error_deg: f64,
    /// Signed phase error divided by 360 times the frequency, seconds.
    pub timing_skew_s: f64,
}

/// `[I]` Uncalibrated mode at the first π crossing.
#[derive(Clone, Debug, PartialEq)]
pub struct RtwoMetrics {
    /// Loaded oscillation frequency, hertz.
    pub f_osc_hz: f64,
    /// Frequency for identical shunts with the same mean C and G, hertz.
    pub nominal_f_hz: f64,
    /// Fractional departure from the uniform frequency.
    pub freq_pull_frac: f64,
    /// All phases, beginning with tap zero.
    pub taps: Vec<TapPhasor>,
    /// Maximum absolute phase error, degrees.
    pub max_phase_skew_deg: f64,
    /// Maximum absolute timing error, picoseconds.
    pub max_timing_skew_ps: f64,
    /// Peak-to-peak sustained amplitude divided by its mean.
    pub amplitude_ripple_frac: f64,
    /// Negative log of half-lap passive amplitude transmission, nepers.
    pub alpha_half: f64,
    /// π/(2α), unbounded for a lossless line.
    pub q_ring: Option<f64>,
    /// Energy surviving two passive half-laps.
    pub eta_rtwo: f64,
}

/// Solve the passive mode and its uniformly sustained tap envelope.
/// Reject an overdamped mean-load line, unresolved transitions, stop
/// bands and passive half-lap attenuation corresponding to Q ≤ 1/2.
pub fn solve_rtwo(cfg: &RtwoConfig) -> Result<RtwoMetrics, &'static str> {
    cfg.validate()?;
    let mode = solve::fundamental(cfg)?;
    let n = cfg.taps.len();
    let uniform = cfg.taps.iter().all(|t| *t == cfg.taps[0]);
    let nominal_f_hz = if uniform {
        mode.hz
    } else {
        let mean = TapLoad {
            c_f: cfg.taps.iter().map(|t| t.c_f).sum::<f64>() / n as f64,
            g_s: cfg.taps.iter().map(|t| t.g_s).sum::<f64>() / n as f64,
        };
        let mut reference = cfg.clone();
        reference.taps.fill(mean);
        solve::fundamental(&reference)?.hz
    };
    let (mut v, mut i) = (Complex::one(), mode.current);
    let mut taps = Vec::with_capacity(2 * n);
    let mut max_phase_skew_deg = 0.0_f64;
    let mut min = 1.0_f64;
    let mut max = 1.0_f64;
    let mut sum = 0.0;
    for (k, cell) in mode.cells.iter().enumerate() {
        let fraction = k as f64 / n as f64;
        let ideal = -180.0 * fraction;
        let passive_magnitude = v.norm();
        let magnitude = passive_magnitude * (mode.alpha * fraction).exp();
        let error = (v.im.atan2(v.re).to_degrees() - ideal + 180.0).rem_euclid(360.0) - 180.0;
        if !magnitude.is_finite()
            || magnitude <= 0.0
            || !error.is_finite()
            || (uniform && ((magnitude - 1.0).abs() > 1e-10 || error.abs() > 1e-9))
        {
            return Err("invalid RTWO tap voltage");
        }
        let (magnitude, phase_error_deg) = if uniform {
            (1.0, 0.0)
        } else {
            (magnitude, error)
        };
        max_phase_skew_deg = max_phase_skew_deg.max(phase_error_deg.abs());
        min = min.min(magnitude);
        max = max.max(magnitude);
        sum += magnitude;
        taps.push(TapPhasor {
            passive_magnitude,
            magnitude,
            phase_deg: ideal + phase_error_deg,
            phase_error_deg,
            timing_skew_s: phase_error_deg / 360.0 / mode.hz,
        });
        (v, i) = cell.advance(v, i);
    }
    for k in 0..n {
        let t = taps[k];
        taps.push(TapPhasor {
            phase_deg: t.phase_deg - 180.0,
            ..t
        });
    }
    let max_timing_skew_ps = max_phase_skew_deg / 360.0 / mode.hz * 1e12;
    let freq_pull_frac = (mode.hz - nominal_f_hz) / nominal_f_hz;
    if !max_timing_skew_ps.is_finite() || !sum.is_finite() || !freq_pull_frac.is_finite() {
        return Err("RTWO metric overflow");
    }
    Ok(RtwoMetrics {
        f_osc_hz: mode.hz,
        nominal_f_hz,
        freq_pull_frac,
        taps,
        max_phase_skew_deg,
        max_timing_skew_ps,
        amplitude_ripple_frac: (max - min) / (sum / n as f64),
        alpha_half: mode.alpha,
        q_ring: (mode.alpha > 0.0).then(|| PI / (2.0 * mode.alpha)),
        eta_rtwo: (-4.0 * mode.alpha).exp(),
    })
}

/// One fixed-total-capacitance perturbation.
#[derive(Clone, Debug, PartialEq)]
pub struct RtwoPoint {
    /// Fraction of one tap's original load moved from tap 1 to tap 0.
    pub imbalance: f64,
    /// Loaded solution.
    pub metrics: RtwoMetrics,
}

/// `[I]` Uniform, phase-balanced (#2503) and unbalanced eight-phase profiles.
pub fn sweep_rtwo_imbalance() -> Result<Vec<RtwoPoint>, &'static str> {
    [0.0, 0.02, 0.07, 0.15, 0.35, 0.55]
        .into_iter()
        .map(|imbalance| {
            let mut cfg = RtwoConfig::default();
            cfg.taps[0].c_f *= 1.0 + imbalance;
            cfg.taps[1].c_f *= 1.0 - imbalance;
            Ok(RtwoPoint {
                imbalance,
                metrics: solve_rtwo(&cfg)?,
            })
        })
        .collect()
}
