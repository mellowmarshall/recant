#![doc = r#"`[I]` UNCALIBRATED differential rotary traveling-wave oscillator (RTWO).

The Möbius crossover inverts the voltage after one half-lap. The
passive Floquet mode gives the required sustaining gain. An ideal
distributed sustainer replaces this loss uniformly along the line,
preserving phase and the periodic part of the mode. Both passive and
sustained magnitudes are reported relative to tap zero. Energy and
dissipation use the sustained mode over one half-lap."#]

mod matrix;
mod ohmic;
mod sensitivity;
mod solve;
pub(crate) use sensitivity::inverse_q_slope;

use crate::photonic::Complex;
use crate::presets_asap7::INVX1_INPUT_F;
use std::f64::consts::{PI, TAU};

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
    /// [I] UNCALIBRATED analytical estimate in SI units. Eight phases,
    /// 0.004 m half-lap, 50 Ω unloaded line and the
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
    pub(crate) fn imbalanced(imbalance: f64) -> Self {
        let mut cfg = Self::default();
        cfg.taps[0].c_f *= 1.0 + imbalance;
        cfg.taps[1].c_f *= 1.0 - imbalance;
        cfg
    }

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
    /// Minimum peak phase error over all circular references, degrees.
    pub rotation_invariant_skew_deg: f64,
    /// Minimum peak timing error, picoseconds.
    pub rotation_invariant_skew_ps: f64,
    /// Peak-to-peak sustained amplitude divided by its mean.
    pub amplitude_ripple_frac: f64,
    /// Unidirectional Floquet attenuation per half-lap, nepers. Includes
    /// both Ohmic dissipation and Bragg back-scattering.
    pub alpha_half: f64,
    /// Unidirectional Floquet π/(2α), including Bragg scattering. None
    /// for unit transmission. A dispersive loaded line can have unequal
    /// phase and energy velocities even with identical shunts.
    pub q_ring: Option<f64>,
    /// Unidirectional Floquet energy surviving two passive half-laps,
    /// including both Ohmic and Bragg attenuation.
    pub eta_rtwo: f64,
    /// Cycle-averaged stored energy over the sustained half-lap, joules,
    /// for a peak launch voltage of one volt just after tap zero.
    pub e_stored_j: f64,
    /// Half-lap line and shunt heat at the same normalization, watts.
    pub p_diss_w: f64,
    /// Pure Ohmic ωE/P. None for zero dissipation.
    pub q_ohmic: Option<f64>,
    /// Recovery exp(−2π/Q) from Ohmic dissipation alone.
    pub eta_ohmic: f64,
    /// Bragg evanescence estimate in nepers per half-lap, subtracting
    /// the energy-derived attenuation in quadrature. Dispersion can
    /// contribute to this residual even in a uniform periodic line.
    pub bragg_attenuation_half: f64,
}

/// Use the same matrix product for all cyclic orderings, including ties
/// in the largest load. This avoids amplifying roundoff near a band edge.
fn canonical_anchor(cfg: &RtwoConfig) -> usize {
    let n = cfg.taps.len();
    let rotation = |k| cfg.taps.iter().cycle().skip(k).take(n);
    (0..n)
        .max_by(|&a, &b| {
            rotation(a)
                .zip(rotation(b))
                .map(|(x, y)| x.c_f.total_cmp(&y.c_f).then(x.g_s.total_cmp(&y.g_s)))
                .find(|o| !o.is_eq())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap()
}

/// The shortest covering arc excludes the largest circular gap. Its
/// midpoint minimizes the maximum wrapped error.
fn optimal_skew(mut errors: Vec<f64>) -> f64 {
    let n = errors.len();
    errors.sort_unstable_by(f64::total_cmp);
    let wrap_gap = 360.0 - errors[n - 1] + errors[0];
    let gap = errors
        .windows(2)
        .map(|x| x[1] - x[0])
        .fold(wrap_gap, f64::max);
    (360.0 - gap) / 2.0
}

/// Solve the passive mode and its uniformly sustained tap envelope.
/// Reject an overdamped mean-load line, unresolved transitions, stop
/// bands and passive half-lap attenuation corresponding to Q ≤ 1/2.
pub fn solve_rtwo(cfg: &RtwoConfig) -> Result<RtwoMetrics, &'static str> {
    cfg.validate()?;
    let n = cfg.taps.len();
    let uniform = cfg.taps.iter().all(|t| *t == cfg.taps[0]);
    let anchor = if uniform { 0 } else { canonical_anchor(cfg) };
    let mut ordered = cfg.clone();
    ordered.taps.rotate_left(anchor);
    let mode = solve::fundamental(&ordered)?;
    let omega = TAU * mode.hz;
    let integrals = ohmic::Integrals::new(&ordered, omega, mode.alpha)?;
    let (mut e_stored_j, mut p_diss_w) = (0.0, 0.0);
    let nominal_f_hz = if uniform {
        mode.hz
    } else {
        let mean = TapLoad {
            c_f: ordered.taps.iter().map(|t| t.c_f).sum::<f64>() / n as f64,
            g_s: ordered.taps.iter().map(|t| t.g_s).sum::<f64>() / n as f64,
        };
        let mut reference = cfg.clone();
        reference.taps.fill(mean);
        solve::fundamental(&reference)?.hz
    };
    let (mut v, mut i) = (Complex::one(), mode.current);
    let mut envelope = Vec::with_capacity(n);
    for (k, cell) in mode.cells.iter().enumerate() {
        let fraction = k as f64 / n as f64;
        let magnitude = v.norm() * (mode.alpha * fraction).exp();
        let error = v.im.atan2(v.re).to_degrees() + 180.0 * fraction;
        envelope.push((magnitude, error));
        let next = cell.advance(v, i);
        let (energy, power) = integrals.cell(&ordered, k, v, i, next.0);
        e_stored_j += energy;
        p_diss_w += power;
        (v, i) = next;
    }
    let rotation_invariant_skew_deg = if uniform {
        0.0
    } else {
        optimal_skew(envelope.iter().map(|&(_, e)| e.rem_euclid(360.0)).collect())
    };
    envelope.rotate_right(anchor);
    let (launch, reference_error) = envelope[0];
    let mut taps = Vec::with_capacity(2 * n);
    let mut max_phase_skew_deg = 0.0_f64;
    let mut min = 1.0_f64;
    let mut max = 1.0_f64;
    let mut sum = 0.0;
    for (k, (amplitude, phase)) in envelope.into_iter().enumerate() {
        let fraction = k as f64 / n as f64;
        let ideal = -180.0 * fraction;
        let magnitude = amplitude / launch;
        let passive_magnitude = magnitude * (-mode.alpha * fraction).exp();
        let error = (phase - reference_error + 180.0).rem_euclid(360.0) - 180.0;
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
    }
    for k in 0..n {
        let t = taps[k];
        taps.push(TapPhasor {
            phase_deg: t.phase_deg - 180.0,
            ..t
        });
    }
    let max_timing_skew_ps = max_phase_skew_deg / 360.0 / mode.hz * 1e12;
    let rotation_invariant_skew_ps = rotation_invariant_skew_deg / 360.0 / mode.hz * 1e12;
    let freq_pull_frac = (mode.hz - nominal_f_hz) / nominal_f_hz;
    if ![
        max_timing_skew_ps,
        rotation_invariant_skew_ps,
        sum,
        freq_pull_frac,
    ]
    .iter()
    .all(|x| x.is_finite())
    {
        return Err("RTWO metric overflow");
    }
    let q_ohmic = (p_diss_w > 0.0).then(|| omega * e_stored_j / p_diss_w);
    let launch_sq = launch.powi(2);
    let e_stored_j = e_stored_j / launch_sq;
    let p_diss_w = p_diss_w / launch_sq;
    if !(e_stored_j > 0.0 && e_stored_j.is_finite() && p_diss_w.is_finite())
        || q_ohmic.is_some_and(|q| !q.is_normal() || q <= 0.0)
        || (p_diss_w <= 0.0 && mode.alpha > 0.0)
    {
        return Err("invalid RTWO energy or dissipation");
    }
    let ohmic_alpha = q_ohmic.map_or(0.0, |q| PI / (2.0 * q));
    Ok(RtwoMetrics {
        f_osc_hz: mode.hz,
        nominal_f_hz,
        freq_pull_frac,
        taps,
        max_phase_skew_deg,
        max_timing_skew_ps,
        rotation_invariant_skew_deg,
        rotation_invariant_skew_ps,
        amplitude_ripple_frac: (max - min) / (sum / n as f64),
        alpha_half: mode.alpha,
        q_ring: (mode.alpha > 0.0).then(|| PI / (2.0 * mode.alpha)),
        eta_rtwo: (-4.0 * mode.alpha).exp(),
        e_stored_j,
        p_diss_w,
        q_ohmic,
        eta_ohmic: (-4.0 * ohmic_alpha).exp(),
        bragg_attenuation_half: (mode.alpha.powi(2) - ohmic_alpha.powi(2)).max(0.0).sqrt(),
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

/// [I] UNCALIBRATED analytical uniform, balanced and unbalanced eight-phase profiles.
pub fn sweep_rtwo_imbalance() -> Result<Vec<RtwoPoint>, &'static str> {
    [0.0, 0.02, 0.07, 0.15, 0.35, 0.55]
        .into_iter()
        .map(|imbalance| {
            let cfg = RtwoConfig::imbalanced(imbalance);
            Ok(RtwoPoint {
                imbalance,
                metrics: solve_rtwo(&cfg)?,
            })
        })
        .collect()
}
