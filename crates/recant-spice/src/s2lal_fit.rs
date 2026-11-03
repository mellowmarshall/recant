//! Fits of the S2LAL energy-vs-ramp curves (issue #88).
//!
//! The leakage energy per operation is measured, not fitted:
//! `E_leak(T) = P_leak · T_cycle` with `P_leak` measured quasi-statically at
//! DC ([`crate::s2lal_leakage`]) and `T_cycle = 8 (1 +` [`FLAT_FRACTION`]`) T`.
//! The rest, `E − E_leak`, is fitted with `A / T + C` over the functional
//! points at `T ≥` [`FIT_MIN_RAMP`] (about 20 stage time constants, where
//! the loss no longer saturates towards the step limit) where
//! `E_leak ≤ E/2` (so the subtraction does not dominate; weights `1/E²`):
//! `A` is the adiabatic term (eq. 1 of the paper, `ξ C V² RC / T` per
//! transition), `C` a ramp-independent residual. `C` is reported with its
//! standard error and with its leakage uncertainty, the change of `C` when
//! `P_leak` moves by ±[`P_LEAK_UNC`] (the measured leakage explains 93–99%
//! of the longest-ramp energy, 81% for one case); it counts as resolved
//! only if `|C|` exceeds twice the standard error and the leakage
//! uncertainty ([`Ac::c_resolved`]), and is not interpreted otherwise. The free log-log slope of `E − E_leak`
//! over the functional points at `T ≥` [`SLOPE_MIN_RAMP`] where
//! `E_leak ≤ E/2` tests the `1/T` signature. The
//! model minimum is at `T* = √(A / (P_leak k))` (`k = T_cycle / T`), with
//! `E_min = 2 √(A P_leak k) + C`; the measured minimum (the smallest swept
//! functional point) is reported beside it.

use crate::clocks::{FLAT_FRACTION, TICKS};
use crate::energy;

/// Shortest ramp used by the `A/T + C` fit, seconds (about 10–20 stage
/// time constants: no saturation bias).
pub const FIT_MIN_RAMP: f64 = 100e-12;

/// Shortest ramp used by the slope, seconds (about 5–10 stage time
/// constants: more points in the adiabatic range of the leakier flavors,
/// at the cost of a slight bias towards a shallower slope).
pub const SLOPE_MIN_RAMP: f64 = 50e-12;

/// Assumed relative uncertainty of the measured leakage power.
pub const P_LEAK_UNC: f64 = 0.05;

/// `T_cycle / T`.
pub fn cycle_factor() -> f64 {
    TICKS as f64 * (1.0 + FLAT_FRACTION)
}

/// The `A/T + C` part of a fit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ac {
    /// Adiabatic coefficient `A`, J·s.
    pub a: f64,
    /// Constant term `C`, J, and its standard error (`None` with two
    /// points).
    pub c: (f64, Option<f64>),
    /// The change of `C` (J) when `P_leak` moves by ±[`P_LEAK_UNC`].
    pub c_leak: f64,
    /// Points fitted.
    pub points: usize,
}

impl Ac {
    /// Whether `C` is resolved: `|C| ≥ 2σ` and `|C| ≥` its leakage
    /// uncertainty (never with only two points).
    pub fn c_resolved(&self) -> bool {
        self.c
            .1
            .is_some_and(|s| self.c.0.abs() >= 2.0 * s && self.c.0.abs() >= self.c_leak)
    }
}

/// The fit of one curve (see the module notes).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    /// `A/T + C`, if two points qualify (`T ≥ FIT_MIN_RAMP`, `E_leak ≤ E/2`).
    pub ac: Option<Ac>,
    /// Log-log slope of `E − E_leak` where `E_leak ≤ E/2`, if two points.
    pub slope: Option<f64>,
    /// Points of [`Fit::slope`].
    pub slope_points: usize,
    /// The measured leakage power used, W.
    pub p_leak: f64,
    /// Model minimum: ramp (s) and energy (J); `None` without `A/T + C` or
    /// if `A ≤ 0`.
    pub model_min: Option<(f64, f64)>,
    /// Measured minimum: ramp (s) and energy (J).
    pub measured_min: (f64, f64),
}

/// `A/T + C` over `pts` with leakage power `p`.
fn fit_ac(pts: &[(f64, f64)], p: f64) -> Option<energy::Lsq2> {
    let k = cycle_factor();
    let f0: Vec<f64> = pts.iter().map(|p| 1.0 / p.0).collect();
    let y: Vec<f64> = pts.iter().map(|q| q.1 - p * k * q.0).collect();
    let w: Vec<f64> = pts.iter().map(|p| 1.0 / (p.1 * p.1)).collect();
    energy::lsq2(&f0, &vec![1.0; pts.len()], &y, &w)
}

/// Fit `(ramp, energy)` points (functional ones) with the measured leakage
/// power `p_leak`; `None` only without points.
pub fn fit(ramps: &[f64], e: &[f64], p_leak: f64) -> Option<Fit> {
    let k = cycle_factor();
    let measured_min = ramps
        .iter()
        .zip(e)
        .map(|(r, v)| (*r, *v))
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    let pts: Vec<(f64, f64)> = ramps
        .iter()
        .zip(e)
        .filter(|(r, v)| **r >= FIT_MIN_RAMP && **v > 0.0 && p_leak * k * **r <= 0.5 * **v)
        .map(|(r, v)| (*r, *v))
        .collect();
    let ac = fit_ac(&pts, p_leak).map(|l| {
        let c = l.p[1];
        let c_leak = [1.0 - P_LEAK_UNC, 1.0 + P_LEAK_UNC]
            .iter()
            .filter_map(|m| fit_ac(&pts, m * p_leak))
            .map(|f| (f.p[1] - c).abs())
            .fold(0.0, f64::max);
        Ac {
            a: l.p[0],
            c: (c, l.sigma.map(|s| s[1])),
            c_leak,
            points: pts.len(),
        }
    });
    let (ts, ys): (Vec<f64>, Vec<f64>) = ramps
        .iter()
        .zip(e)
        .filter(|(r, v)| **r >= SLOPE_MIN_RAMP && p_leak * k * **r <= 0.5 * **v)
        .map(|(r, v)| (*r, *v - p_leak * k * *r))
        .filter(|(_, d)| *d > 0.0)
        .unzip();
    let b = p_leak * k;
    Some(Fit {
        ac,
        slope: energy::loglog_fit(&ts, &ys).map(|f| f.0),
        slope_points: ts.len(),
        p_leak,
        model_min: ac
            .filter(|f| f.a > 0.0 && b > 0.0)
            .map(|f| ((f.a / b).sqrt(), 2.0 * (f.a * b).sqrt() + f.c.0)),
        measured_min,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::s2lal_sweep::RAMPS;

    #[test]
    fn fit_recovers_the_model() {
        let (a, c, p) = (1e-26, 2e-18, 1e-10);
        let b = p * cycle_factor();
        // below FIT_MIN_RAMP only: no A/T + C, but a measured minimum
        let short = fit(&RAMPS[..3], &[3e-15, 2e-15, 1e-15], p).expect("fit");
        assert!(short.ac.is_none() && short.measured_min == (RAMPS[2], 1e-15));
        assert!(fit(&[], &[], p).is_none());
        let e: Vec<f64> = RAMPS.iter().map(|t| a / t + c + b * t).collect();
        let f = fit(&RAMPS, &e, p).expect("fit");
        let ac = f.ac.expect("A/T + C");
        assert!((ac.a / a - 1.0).abs() < 1e-9 && (ac.c.0 / c - 1.0).abs() < 1e-6);
        assert!(ac.c.1.unwrap() < 1e-6 * c);
        // E_leak ≤ E/2 ⇔ bT ≤ a/T + c: 100 ps … 2 ns
        assert_eq!(ac.points, 5);
        assert!(ac.c_leak > 0.0 && ac.c_resolved(), "{:?}", ac.c);
        // without a constant term C is not resolved (|C| ≈ 0 < leakage
        // uncertainty)
        let e0: Vec<f64> = RAMPS.iter().map(|t| a / t + b * t).collect();
        assert!(!fit(&RAMPS, &e0, p).unwrap().ac.unwrap().c_resolved());
        let (t, m) = f.model_min.unwrap();
        assert!((t / (a / b).sqrt() - 1.0).abs() < 1e-9);
        assert!((m / (2.0 * (a * b).sqrt() + c) - 1.0).abs() < 1e-9);
        // the measured minimum is the smallest swept point (2 or 5 ns here,
        // either side of T* = 3.2 ns)
        assert!([2e-9, 5e-9].contains(&f.measured_min.0));
        // b T ≤ E/2 holds from 50 ps to 2 ns; E − bT = a/T + c, so the
        // slope is above −1
        let s = f.slope.unwrap();
        assert!(f.slope_points == 6 && s > -1.0 && s < -0.8, "{s}");
    }
}
