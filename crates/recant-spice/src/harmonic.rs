//! Harmonic-synthesized power clocks (issue #269): the 8-phase trapezoid
//! of [`crate::clocks`] truncated to its odd harmonics up to `Nω`, one
//! resonator of the bank per harmonic.
//!
//! **Source.** #142's reference design (owner, 2026-11-03, comment
//! 6618463133) synthesizes the trapezoid with a phase-locked bank of
//! separate LiNbO₃ resonators, each on its fundamental mode at one odd
//! harmonic, harmonics to 11ω, connected in parallel on the rail node. Its
//! loss budget has a placeholder row, "waveform error (flatness, phase) and
//! the S2LAL crowbar current it causes, 0.1–0.5%, must be measured"; this
//! module defines the waveform that the slice-2 sweep measures it with.
//!
//! **Series.** One phase of the trapezoid, normalized to 0..1, with ramp
//! `r`, cycle `c = 8` ticks, high for half the cycle (ramps centred on the
//! half-cycle edges) and even about its peak, is a square wave of duty ½
//! convolved with a box of width `r`. Its Fourier series has only the mean
//! and odd cosine harmonics (half-wave symmetry, `x(t + c/2) = 1 − x(t)`):
//!
//! `x(θ) = ½ + Σ_{k odd} a_k cos(kθ)`, `θ = ω (t − t_peak)`, `ω = 2π/c`,
//! `a_k = (2/(kπ)) (−1)^((k−1)/2) sinc(kπ r/c)`, `sinc(u) = sin u / u`
//! ([`coefficient`]).
//!
//! [`Bank`] keeps the harmonics `k ≤ N` and gives each an amplitude error
//! (%, `a_k → a_k (1 + e_k/100)`) and a phase error (degrees of that
//! harmonic, `kθ → kθ + φ_k`). The fundamental follows the cycle (8 ticks),
//! so `ω` scales with the ramp. Every phase rail `φ̂_i` is the same bank
//! shifted by `i` ticks; odd harmonics shifted by half a cycle change sign,
//! so `φ̌_i = φ̂_{i+4}` still holds exactly, errors included.
//!
//! **Windowed bank.** [`Bank::lanczos`] scales each amplitude by the
//! Lanczos factor `σ_k = sinc(πk/(N+2))` (issue #269 review): the same
//! resonators, a smoother flat top (less ripple, slower edges).
//!
//! **Gibbs.** A truncated series rings on the flat tops and swings past the
//! rails ([`extremes`]); the clock levels are not scaled (the bank's
//! amplitudes are the trapezoid's), and the over/undershoot is reported.

use std::f64::consts::PI;

/// The highest harmonic of the bank.
pub const MAX_HARMONIC: usize = 11;

/// Resonators in a full bank (`1, 3, …, MAX_HARMONIC`).
pub const BANK: usize = MAX_HARMONIC.div_ceil(2);

/// Truncation orders of the slice-2 sweep.
pub const ORDERS: [usize; 4] = [5, 7, 9, 11];

/// A bank of odd-harmonic resonators: the truncation and each resonator's
/// errors.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bank {
    /// Highest harmonic kept (odd, `1 ≤ n ≤ MAX_HARMONIC`).
    pub n: usize,
    /// Phase error of harmonic `2j + 1`, degrees of that harmonic.
    pub phase_deg: [f64; BANK],
    /// Amplitude error of harmonic `2j + 1`, percent.
    pub amp_pct: [f64; BANK],
}

impl Bank {
    /// The error-free bank up to harmonic `n`. Panics unless `n` is odd and
    /// at most [`MAX_HARMONIC`].
    pub fn ideal(n: usize) -> Bank {
        assert!(
            !n.is_multiple_of(2) && n <= MAX_HARMONIC,
            "harmonic order {n}"
        );
        Bank {
            n,
            phase_deg: [0.0; BANK],
            amp_pct: [0.0; BANK],
        }
    }

    /// The bank up to harmonic `n` with the Lanczos window: harmonic `k`'s
    /// amplitude scaled by `σ_k = sinc(πk/(n+2))` (as an amplitude error of
    /// `100 (σ_k − 1)` %).
    pub fn lanczos(n: usize) -> Bank {
        let mut b = Bank::ideal(n);
        for k in (1..=n).step_by(2) {
            let u = PI * k as f64 / (n + 2) as f64;
            b.amp_pct[(k - 1) / 2] = 100.0 * (u.sin() / u - 1.0);
        }
        b
    }

    /// Whether this is [`Bank::lanczos`] of its order.
    pub fn is_lanczos(&self) -> bool {
        *self == Bank::lanczos(self.n)
    }

    /// Whether any resonator has a phase error (then the wave is no longer
    /// exactly `½` at the ramp midpoints).
    pub fn has_phase_error(&self) -> bool {
        self.phase_deg.iter().any(|x| *x != 0.0)
    }

    /// The same bank with harmonic `k` given a phase error of `deg` degrees.
    pub fn with_phase(self, k: usize, deg: f64) -> Bank {
        let mut b = self;
        b.phase_deg[(k - 1) / 2] = deg;
        b
    }

    /// The same bank with harmonic `k` given an amplitude error of `pct`.
    pub fn with_amplitude(self, k: usize, pct: f64) -> Bank {
        let mut b = self;
        b.amp_pct[(k - 1) / 2] = pct;
        b
    }

    /// The harmonics kept: `1, 3, …, n`.
    pub fn harmonics(&self) -> impl Iterator<Item = usize> {
        (1..=self.n).step_by(2)
    }

    /// Amplitude (of the normalized wave) and phase (radians) of harmonic
    /// `k` for ramp fraction `rc = r/c`.
    pub fn term(&self, k: usize, rc: f64) -> (f64, f64) {
        let j = (k - 1) / 2;
        (
            coefficient(rc, k) * (1.0 + self.amp_pct[j] / 100.0),
            self.phase_deg[j].to_radians(),
        )
    }

    /// Whether every error is zero.
    pub fn is_ideal(&self) -> bool {
        self.phase_deg
            .iter()
            .chain(&self.amp_pct)
            .all(|x| *x == 0.0)
    }

    /// The normalized wave at `θ = ω (t − t_peak)` for ramp fraction `rc`.
    pub fn value(&self, rc: f64, theta: f64) -> f64 {
        let mut x = 0.5;
        for k in self.harmonics() {
            let (a, ph) = self.term(k, rc);
            x += a * (k as f64 * theta + ph).cos();
        }
        x
    }
}

/// Even harmonics on a rail (issue #370): a bank drives only the mean and
/// the odd harmonics, and the load of a real block adds harmonics 2, 4 and
/// 6. Each has an amplitude (fraction of the swing) and a phase (radians,
/// in the rail's own reference `θ`, 0 at its plateau centre).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Even {
    /// Amplitudes of harmonics 2, 4 and 6.
    pub amp: [f64; 3],
    /// Phases of harmonics 2, 4 and 6, radians.
    pub phase: [f64; 3],
}

impl Even {
    /// The harmonics.
    pub const K: [usize; 3] = [2, 4, 6];

    /// Their part of the normalized wave at `θ`.
    pub fn value(&self, theta: f64) -> f64 {
        (0..3)
            .map(|i| self.amp[i] * (Self::K[i] as f64 * theta + self.phase[i]).cos())
            .sum()
    }

    /// The same with every amplitude times `s`.
    pub fn scale(self, s: f64) -> Even {
        Even {
            amp: self.amp.map(|a| a * s),
            ..self
        }
    }

    /// The same with harmonic `i` (0: the 2nd) alone.
    pub fn only(self, i: usize) -> Even {
        let mut e = self;
        for (j, a) in e.amp.iter_mut().enumerate() {
            if j != i {
                *a = 0.0;
            }
        }
        e
    }

    /// The same with every phase turned by `rad`.
    pub fn turned(self, rad: f64) -> Even {
        Even {
            phase: self.phase.map(|p| p + rad),
            ..self
        }
    }
}

/// The trapezoid's coefficient of odd harmonic `k` for ramp fraction
/// `rc = r/c` (see the module notes).
pub fn coefficient(rc: f64, k: usize) -> f64 {
    let kf = k as f64;
    let sign = if (k / 2).is_multiple_of(2) { 1.0 } else { -1.0 };
    let u = kf * PI * rc;
    let sinc = if u == 0.0 { 1.0 } else { u.sin() / u };
    2.0 / (kf * PI) * sign * sinc
}

/// Samples of [`plateau_ripple`] and [`plateau_mean`].
const PLATEAU_SAMPLES: usize = 2001;

/// The normalized wave minus the high rail at `PLATEAU_SAMPLES` points of
/// `|θ| ≤ half`.
fn plateau(b: &Bank, rc: f64, half: f64) -> impl Iterator<Item = f64> + '_ {
    let m = PLATEAU_SAMPLES;
    (0..m).map(move |j| b.value(rc, -half + 2.0 * half * j as f64 / (m - 1) as f64) - 1.0)
}

/// RMS deviation of the normalized wave from the high rail over the middle
/// two ticks of the high plateau (`|θ| ≤ π/4`; one tick is `π/4`), where
/// the inputs of the next stage switch while this clock rests: the ripple
/// the crowbar paths see. By symmetry the same on the low plateau.
pub fn plateau_ripple(b: &Bank, rc: f64) -> f64 {
    let s: f64 = plateau(b, rc, PI / 4.0).map(|x| x * x).sum();
    (s / PLATEAU_SAMPLES as f64).sqrt()
}

/// Mean deviation of the normalized wave from the high rail over the
/// trapezoid's whole flat top (`|θ| ≤ π/2 − π r/c`): negative where the
/// bank sags below the rail near the plateau ends.
pub fn plateau_mean(b: &Bank, rc: f64) -> f64 {
    plateau(b, rc, PI / 2.0 - PI * rc).sum::<f64>() / PLATEAU_SAMPLES as f64
}

/// Samples per cycle of [`extremes`].
pub const EXTREME_SAMPLES: usize = 8192;

/// Largest and smallest value of the normalized wave over a cycle: the
/// overshoot above the high rail is `max − 1`, the undershoot below the
/// low rail `−min`.
pub fn extremes(b: &Bank, rc: f64) -> (f64, f64) {
    (0..EXTREME_SAMPLES)
        .map(|j| b.value(rc, 2.0 * PI * j as f64 / EXTREME_SAMPLES as f64))
        .fold((f64::NEG_INFINITY, f64::INFINITY), |(hi, lo), x| {
            (hi.max(x), lo.min(x))
        })
}

/// The energy per cycle (J) dissipated in a series `R`–`C` driven by the
/// bank's wave of amplitude `v` (volts) with ramp fraction `rc` and cycle
/// `cycle` (s), in closed form: the mean drives no steady current, and
/// harmonic `k` of amplitude `V_k` dissipates `V_k²/2 · Re Y_k` with
/// `Y_k = jω_k C / (1 + jω_k R C)`.
pub fn rc_loss(b: &Bank, rc: f64, cycle: f64, v: f64, r: f64, c: f64) -> f64 {
    let w = 2.0 * PI / cycle;
    b.harmonics()
        .map(|k| {
            let vk = v * b.term(k, rc).0;
            let wk = w * k as f64;
            let g = wk * wk * c * c * r / (1.0 + (wk * r * c).powi(2));
            0.5 * vk * vk * g * cycle
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The trapezoid of the 8-phase timing (ramp 0.8 tick), normalized, at
    /// `θ` from its peak.
    fn trapezoid(rc: f64, theta: f64) -> f64 {
        let d = (theta.rem_euclid(2.0 * PI) - PI).abs(); // distance from the trough
        let edge = PI / 2.0; // the half-cycle edges, from the peak
        let half = PI * rc; // half the ramp, radians
        let from_peak = PI - d;
        if from_peak <= edge - half {
            1.0
        } else if from_peak >= edge + half {
            0.0
        } else {
            0.5 - (from_peak - edge) / (2.0 * half)
        }
    }

    const RC: f64 = 0.1; // ramp / cycle of the 8-phase timing

    #[test]
    fn coefficients_match_a_numerical_fourier_integral() {
        let m = 20000;
        for k in [1, 3, 5, 7, 9, 11] {
            let num: f64 = (0..m)
                .map(|j| {
                    let th = 2.0 * PI * (j as f64 + 0.5) / m as f64;
                    trapezoid(RC, th) * (k as f64 * th).cos()
                })
                .sum::<f64>()
                * 2.0
                / m as f64;
            assert!((num - coefficient(RC, k)).abs() < 1e-6, "{k}");
        }
    }

    #[test]
    fn series_converges_to_the_trapezoid() {
        let rms = |n: usize| {
            let b = Bank::ideal(n);
            let m = 4000;
            let s: f64 = (0..m)
                .map(|j| {
                    let th = 2.0 * PI * j as f64 / m as f64;
                    (b.value(RC, th) - trapezoid(RC, th)).powi(2)
                })
                .sum();
            (s / m as f64).sqrt()
        };
        let errs: Vec<f64> = ORDERS.iter().map(|&n| rms(n)).collect();
        assert!(errs.windows(2).all(|w| w[1] < w[0]), "{errs:?}");
        // the 13th and higher harmonics left out (|a_13| ≈ 0.01) leave about
        // 1.1% rms at N = 11
        assert!(errs[3] < 0.012, "{errs:?}");
        // complements: x(θ + π) = 1 − x(θ), with errors too
        let b = Bank::ideal(7).with_phase(3, 5.0).with_amplitude(5, -2.0);
        for j in 0..50 {
            let th = j as f64 * 0.13;
            assert!((b.value(RC, th) + b.value(RC, th + PI) - 1.0).abs() < 1e-12);
        }
        assert!(!b.is_ideal() && Bank::ideal(5).is_ideal());
        assert_eq!(Bank::ideal(11).harmonics().count(), BANK);
    }

    #[test]
    fn phase_errors_shift_their_harmonic() {
        // value(θ) − ideal(θ) = a_k [cos(kθ + φ) − cos(kθ)] for an error φ on
        // harmonic k only
        let (k, deg) = (3, 7.0);
        let b = Bank::ideal(9).with_phase(k, deg);
        let a = coefficient(RC, k);
        for j in 0..40 {
            let th = -3.0 + 0.15 * j as f64;
            let want = a * ((k as f64 * th + deg.to_radians()).cos() - (k as f64 * th).cos());
            let got = b.value(RC, th) - Bank::ideal(9).value(RC, th);
            assert!((got - want).abs() < 1e-12, "{th}: {got} vs {want}");
        }
        assert!(b.has_phase_error() && !Bank::lanczos(9).has_phase_error());
        // amplitude errors scale their term
        let c = Bank::ideal(5).with_amplitude(5, 10.0);
        let d = c.value(RC, 0.3) - Bank::ideal(5).value(RC, 0.3);
        assert!((d - 0.1 * coefficient(RC, 5) * (1.5f64).cos()).abs() < 1e-12);
    }

    #[test]
    fn plateau_ripple_of_the_plain_series() {
        // the review's mid-plateau rms ripple: 1.92 / 0.71 / 0.19 / 0.43 %
        let got: Vec<f64> = ORDERS
            .iter()
            .map(|&n| 100.0 * plateau_ripple(&Bank::ideal(n), RC))
            .collect();
        for (g, w) in got.iter().zip([1.87, 0.71, 0.18, 0.38]) {
            assert!((g - w).abs() < 0.01, "{got:?}");
        }
    }

    #[test]
    fn lanczos_window() {
        // the review's factors at N = 9: −1.4, −11.8, −30.7, −54.5, −79.0 %
        let b = Bank::lanczos(9);
        let want = [-1.4, -11.8, -30.7, -54.5, -79.0];
        for (got, w) in b.amp_pct.iter().zip(want) {
            assert!((got - w).abs() < 0.05, "{got} vs {w}");
        }
        assert!(b.is_lanczos() && !Bank::ideal(9).is_lanczos());
        // less flat-top ripple and less overshoot than the plain series
        for n in [7, 9, 11] {
            let (p, l) = (Bank::ideal(n), Bank::lanczos(n));
            assert!(plateau_ripple(&l, RC) < plateau_ripple(&p, RC), "{n}");
            assert!(plateau_mean(&l, RC) < plateau_mean(&p, RC), "{n}");
            assert!(extremes(&l, RC).0 < extremes(&p, RC).0, "{n}");
        }
    }

    #[test]
    fn truncation_overshoots_the_rails() {
        for n in ORDERS {
            let (hi, lo) = extremes(&Bank::ideal(n), RC);
            // symmetric ringing, a few percent past each rail
            assert!((hi - 1.0 + lo).abs() < 1e-9, "{n}");
            assert!(hi > 1.0 && hi < 1.1, "{n}: {hi}");
        }
    }

    #[test]
    fn rc_closed_form_limits() {
        // ω R C ≪ 1: Σ V_k² ω_k² C² R / 2 per unit time
        let b = Bank::ideal(1);
        let (cycle, r, c, v) = (1e-6, 1e3, 1e-15, 1.0);
        let a1 = coefficient(RC, 1);
        let w = 2.0 * PI / cycle;
        let want = 0.5 * (v * a1).powi(2) * w * w * c * c * r * cycle;
        assert!((rc_loss(&b, RC, cycle, v, r, c) / want - 1.0).abs() < 1e-9);
    }
}
