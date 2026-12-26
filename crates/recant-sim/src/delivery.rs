//! The power-clock delivery path: package, bumps, and in 3D hybrid bonds and
//! TSVs, in series with the tank (#2 §4.5, §4.6): its series resistance and
//! inductance, the voltage division it makes between the tank node and the
//! die, the resonance shift and the loaded Q.
//!
//! Topology of [`DeliveredTank`]: the tank inductor `L_t` (with its own loss,
//! a fixed resistance `ω₀L_t/Q_tank` in series with it, `ω₀` the unshifted
//! resonance; see [`DeliveredTank::modes`]) from the tank node to
//! ground, a tank-side capacitance `C_t` (0 or more: discrete tank capacitor,
//! package and inter-tier capacitance) on the same node, and the path
//! `R + jωL_p` from the tank node to the die load `C_L`:
//!
//! ```text
//!  tank node ──R──L_p── die
//!     │  │               │
//!    L_t C_t            C_L
//!     │  │               │
//!    gnd gnd            gnd
//! ```
//!
//! With `C_t = 0` this is the series loop `L_t + L_p` with `C_L`, which is
//! also the topology behind [`loaded_q`].
//!
//! With `C_t > 0` and `L_p > 0` the network has two modes, the roots of
//! `ω²·L_t·(C_t + C_L/(1 − ω²·L_p·C_L)) = 1`: an **in-phase** mode below
//! both `1/√(L_t·C_t)` and the path resonance `1/√(L_p·C_L)` (die and tank
//! node swing together, die gain `g > 0`) and an **antiphase** mode above
//! both (they swing against each other, `g < 0`). When `L_p·C_L < L_t·C_t`
//! the in-phase mode is the tank-like one (it continues the no-path
//! resonance) and the antiphase mode the path-like one. When
//! `L_p·C_L > L_t·C_t` the path resonance sits below the tank-side one and
//! the roles cross: the in-phase mode is path-like (large `g`, most energy in
//! `C_L`, low tank-node impedance) and the antiphase mode tank-like. Which
//! mode the power clock runs in is set by its sustainer and injection lock; a
//! free-running oscillator tends to the mode of highest tank-node impedance,
//! which is often the antiphase one, so both are reported.

use std::f64::consts::PI;

/// One kind of series element: its resistance and inductance and how many are
/// in parallel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    /// Resistance of one element, ohms.
    pub ohm: f64,
    /// Loop inductance of one element (with its share of the return path),
    /// henries.
    pub henry: f64,
    /// Number of identical elements in parallel (at least 1).
    pub parallel: u32,
}

/// Total series resistance of the path: `Σ R_i / n_i`. `None` if a segment has
/// no element.
pub fn series_resistance_ohm(path: &[Segment]) -> Option<f64> {
    path.iter().try_fold(0.0, |acc, s| {
        (s.parallel > 0).then(|| acc + s.ohm / f64::from(s.parallel))
    })
}

/// Total series inductance of the path: `Σ L_i / n_i`. `None` if a segment
/// has no element.
///
/// This assumes no mutual inductance. Parallel elements of a segment that
/// carry current in the same direction couple positively (pairwise coupling
/// `k` gives `L·(1 + (n−1)·k)/n`), and for that case this is a lower bound.
/// Interleaved supply and return elements couple negatively and can make the
/// real value lower; coupling between series segments is not modelled
/// either.
pub fn series_inductance_h(path: &[Segment]) -> Option<f64> {
    path.iter().try_fold(0.0, |acc, s| {
        (s.parallel > 0).then(|| acc + s.henry / f64::from(s.parallel))
    })
}

/// Series reactance of a path inductance at a frequency: `X = ωL = 2π·f·L`.
/// The path's series impedance is `R + jX`.
pub fn path_reactance_ohm(frequency_hz: f64, inductance_h: f64) -> f64 {
    2.0 * PI * frequency_hz * inductance_h
}

/// Voltage division between the tank node and the die load through the path
/// `R + jωL_p`: `V_die / V_tank = 1 / (1 − ω²·L_p·C_L + jω·R·C_L)`. Returns
/// `(magnitude, phase)`, the phase in radians in `(−π, 0]` (the die lags the
/// tank node; near `−π` above the path resonance). It holds at any frequency
/// and for any tank, because the path and the load are a divider from the
/// tank node. With `y = ω²·L_p·C_L` and `z = ω·R·C_L` the magnitude is above 1
/// exactly when `y·(2 − y) > z²`; with no path inductance it is always below
/// 1.
pub fn die_voltage_ratio(frequency_hz: f64, path_ohm: f64, path_h: f64, load_f: f64) -> (f64, f64) {
    let w = 2.0 * PI * frequency_hz;
    let re = 1.0 - w * w * path_h * load_f;
    let im = w * path_ohm * load_f;
    (1.0 / re.hypot(im), -im.atan2(re))
}

/// Loaded Q of a tank of unloaded quality `Q_tank` behind the delivery path:
/// `1/Q = 1/Q_tank + 1/Q_R` with `Q_R` from [`crate::tank::delivery_path_q_limit`].
/// This is the in-phase [`Mode::loaded_q`] with no path inductance and no
/// tank-side capacitance.
pub fn loaded_q(q_tank: f64, frequency_hz: f64, series_ohm: f64, load_f: f64) -> f64 {
    1.0 / (1.0 / q_tank
        + 1.0 / crate::tank::delivery_path_q_limit(frequency_hz, series_ohm, load_f))
}

/// A tank driving the die load through the delivery path (the topology in
/// the module documentation).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeliveredTank {
    /// Tank inductance `L_t`, henries.
    pub tank_h: f64,
    /// Tank-side capacitance `C_t` on the tank node, farads (may be 0).
    pub tank_f: f64,
    /// Path resistance `R`, ohms.
    pub path_ohm: f64,
    /// Path inductance `L_p`, henries.
    pub path_h: f64,
    /// Die load capacitance `C_L`, farads.
    pub load_f: f64,
}

impl DeliveredTank {
    /// Resonance with no path inductance: `1/(2π·√(L_t·(C_t + C_L)))`.
    pub fn unshifted_hz(&self) -> f64 {
        crate::tank::lc_frequency_hz(self.tank_h, self.tank_f + self.load_f)
    }

    /// The small-ratio form of the in-phase mode's shift:
    /// `Δf/f ≈ −(L_p/(2·L_t))·(C_L/(C_t + C_L))²`, to first order in
    /// `L_p/L_t`. With `C_t = 0` it is `−L_p/(2·L_t)`.
    pub fn in_phase_shift_small_ratio(&self) -> f64 {
        let share = self.load_f / (self.tank_f + self.load_f);
        -self.path_h / (2.0 * self.tank_h) * share * share
    }

    /// Both modes for a tank inductor of unloaded quality `Q_tank` at the
    /// unshifted frequency `f₀`. Its loss is a fixed resistance
    /// `r_t = ω₀·L_t/Q_tank` in series with `L_t`, the same at both modes:
    /// the inductor's Q is taken to scale with frequency across the span
    /// between the modes (up to about 4× on the realistic grid), not to stay
    /// constant.
    ///
    /// The lossless part of each mode is exact: the roots `x = ω²` of
    /// `L_t·C_t·L_p·C_L·x² − (L_t·C_t + L_t·C_L + L_p·C_L)·x + 1 = 0`, the
    /// lower the in-phase mode, the upper (only if `C_t·L_p > 0`) the
    /// antiphase mode. With `C_t = 0` the in-phase mode is exactly
    /// `1/(2π·√((L_t + L_p)·C_L))`. The in-phase shift is always negative
    /// and the antiphase shift always positive.
    ///
    /// The loaded part is from the lossy network's poles `s = −σ + jω_d`, the
    /// roots of the numerator of the tank-node admittance,
    /// `(1 + sRC_L + s²L_pC_L)·(1 + s·r_t·C_t + s²L_tC_t) + sC_L·(r_t + sL_t)`.
    /// Each mode's pole is the one its lossless root `jω` continues to as the
    /// losses (`R` and `r_t` together) grow from zero, followed by Newton
    /// steps. This is the mode's identity: with heavy damping the nearest
    /// pole can belong to the other mode (with `C_t ≫ C_L` and `R` of 1–3 Ω
    /// the lightly damped pole continues the in-phase mode even when the
    /// heavily damped one sits closer to its lossless frequency). A mode
    /// whose pole meets the real axis on the way (overdamped) is `None`; if
    /// both modes end on one pole the result is [`ModeError::Merged`]. The
    /// loaded Q is `|s|/(2σ)` (energy decays as `e^{−2σt}`) and
    /// the tank-node impedance is `|Z_in(jω_d)|`; near a mode crossing the
    /// `|Z|` peak can sit a few percent higher and off `ω_d`. With `L_p = 0`
    /// and `C_t = 0` the Q is [`loaded_q`].
    ///
    /// To first order in the losses, with `g = 1/(1 − ω²·L_p·C_L)`, the Q is
    /// `1/Q = p_t·ω₀/(ω·Q_tank) + ω·R·C_L·C_L·g²/(C_t + C_L·g²)`, where
    /// `p_t = (C_t + C_L·g)/(C_t + C_L·g²)` is the tank inductor's share of
    /// the stored energy; that form fails near the path resonance, where
    /// `ω·R·C_L` is not small against `|1 − ω²·L_p·C_L|`.
    pub fn modes(&self, q_tank: f64) -> Result<Modes, ModeError> {
        let (lt, ct, r, lp, cl) = (
            self.tank_h,
            self.tank_f,
            self.path_ohm,
            self.path_h,
            self.load_f,
        );
        let (a, b) = (lt * ct * lp * cl, lt * ct + lt * cl + lp * cl);
        let d = (b * b - 4.0 * a).sqrt();
        // the lower root (b − d)/(2a), in the form without cancellation
        let lossless = [
            2.0 / (b + d),
            if a > 0.0 { (b + d) / (2.0 * a) } else { 0.0 },
        ];
        let count = if a > 0.0 { 2 } else { 1 };
        let f0 = self.unshifted_hz();
        let w0 = 2.0 * PI * f0;
        let rt = w0 * lt / q_tank;
        let c1_k = rt * ct + r * cl + rt * cl;
        let c2_k2 = r * rt * cl * ct;
        let c3_k = r * cl * lt * ct + lp * cl * rt * ct;
        let coeffs = |k: f64| [1.0, k * c1_k, b + (k * k) * c2_k2, k * c3_k, a];
        let dcoeffs = |k: f64| [0.0, c1_k, 2.0 * k * c2_k2, c3_k, 0.0];
        let mut poles = [None; 2];
        for k in 0..count {
            poles[k] = continue_pole(&coeffs, &dcoeffs, lossless[k].sqrt())?;
        }
        if let [Some(p), Some(q)] = poles
            && (p.0 - q.0).hypot(p.1 - q.1) <= 1e-6 * p.0.hypot(p.1)
        {
            return Err(ModeError::Merged);
        }
        let mode = |k: usize| {
            poles[k].map(|z| {
                let x = lossless[k];
                let wd = z.1;
                let y = add(
                    add(div((1.0, 0.0), (rt, wd * lt)), (0.0, wd * ct)),
                    div((1.0, 0.0), (r, wd * lp - 1.0 / (wd * cl))),
                );
                let frequency_hz = x.sqrt() / (2.0 * PI);
                Mode {
                    frequency_hz,
                    damped_hz: wd / (2.0 * PI),
                    shift: frequency_hz / f0 - 1.0,
                    die_gain: 1.0 / (1.0 - x * lp * cl),
                    loaded_q: z.0.hypot(z.1) / (2.0 * z.0.abs()),
                    tank_impedance_ohm: 1.0 / y.0.hypot(y.1),
                }
            })
        };
        Ok(Modes {
            in_phase: mode(0),
            antiphase: (count > 1).then(|| mode(1)).flatten(),
        })
    }
}

fn is_real_axis(z: (f64, f64)) -> bool {
    z.1 <= 0.0 || (z.1 <= 1.000001e-6 * z.0.abs() && z.1 <= 1e-6 * z.0.hypot(z.1))
}

fn eval_poly_and_deriv(c: &[f64; 5], z: (f64, f64)) -> ((f64, f64), (f64, f64)) {
    let (zr, zi) = z;
    let (mut pr, mut pi, mut dpr, mut dpi) = (c[4], 0.0, 0.0, 0.0);
    for ck in [c[3], c[2], c[1], c[0]] {
        (dpr, dpi) = (dpr * zr - dpi * zi + pr, dpr * zi + dpi * zr + pi);
        (pr, pi) = (pr * zr - pi * zi + ck, pr * zi + pi * zr);
    }
    ((pr, pi), (dpr, dpi))
}

fn other_root_dist(c: &[f64; 5], z: (f64, f64)) -> f64 {
    let zm = z.0.hypot(z.1);
    if c[4] == 0.0 || zm == 0.0 {
        return f64::INFINITY;
    }
    let half_s = -0.5 * c[3] / c[4] - z.0;
    let p = (c[0] / c[4]) / zm / zm;
    let disc = half_s * half_s - p;
    if disc < 0.0 {
        return (z.0 - half_s).hypot(z.1 - (-disc).sqrt());
    }
    let d = disc.sqrt();
    let r1 = half_s + d.copysign(half_s);
    let r2 = if r1 != 0.0 { p / r1 } else { 0.0 };
    (z.0 - r1).hypot(z.1).min((z.0 - r2).hypot(z.1))
}

/// Continues the lossless root `jw` of `coeffs(0)` to `coeffs(1)` via adaptive
/// step-doubling homotopy and Newton polish at `k = 1.0`. Returns `None` if
/// the pole reaches the real axis (overdamped).
fn continue_pole(
    coeffs: &impl Fn(f64) -> [f64; 5],
    dcoeffs: &impl Fn(f64) -> [f64; 5],
    w: f64,
) -> Result<Option<(f64, f64)>, ModeError> {
    if !w.is_finite() {
        return Err(ModeError::NoConvergence);
    }
    let newton = |c: &[f64; 5], z: (f64, f64)| {
        let (p, dp) = eval_poly_and_deriv(c, z);
        let step = div(p, dp);
        (z.0 - step.0, z.1 - step.1)
    };
    let (min_dk, max_dk) = (1e-6_f64, 0.25_f64);
    let (mut k, mut dk, mut z) = (0.0_f64, 0.05_f64, (0.0, w));
    let mut c_cur = coeffs(0.0);
    let (mut steps, mut dirty) = (0_u32, true);
    let (mut limit, mut z_mag, mut dz_dk) = (0.0_f64, 0.0_f64, (0.0_f64, 0.0_f64));
    while k < 1.0 {
        steps += 1;
        if steps > 10_000 {
            return Err(ModeError::NoConvergence);
        }
        if dirty {
            let sep = other_root_dist(&c_cur, z);
            let (_, dp) = eval_poly_and_deriv(&c_cur, z);
            let (pk, _) = eval_poly_and_deriv(&dcoeffs(k), z);
            let tangent = div((-pk.0, -pk.1), dp);
            z_mag = z.0.hypot(z.1);
            limit = (0.1 * z_mag).min(0.25 * sep);
            dz_dk = if tangent.0.is_finite() && tangent.1.is_finite() {
                tangent
            } else {
                (0.0, 0.0)
            };
            dirty = false;
        }
        let k_next = if k + dk >= 1.0 - 1e-12 { 1.0 } else { k + dk };
        let step_dk = k_next - k;
        let pred = (z.0 + step_dk * dz_dk.0, z.1 + step_dk * dz_dk.1);
        let pred_jump = (pred.0 - z.0).hypot(pred.1 - z.1);
        if pred_jump > limit && dk > min_dk {
            dk = (dk * 0.5).max(min_dk);
            continue;
        }
        let c = coeffs(k_next);
        let mut trial = if pred_jump <= limit { pred } else { z };
        let (mut iters, mut converged, mut finite) = (0_u32, false, true);
        for it in 1..=8 {
            iters = it;
            let next = newton(&c, trial);
            if !(next.0.is_finite() && next.1.is_finite()) {
                finite = false;
                break;
            }
            let scale = trial.0.abs().max(trial.1.abs());
            let moved = (next.0 - trial.0).abs().max((next.1 - trial.1).abs());
            trial = next;
            if moved <= 1e-14 * scale {
                converged = true;
                break;
            }
        }
        let jump = (trial.0 - z.0).hypot(trial.1 - z.1);
        let corr = (trial.0 - pred.0).hypot(trial.1 - pred.1);
        let ok = finite && converged && jump <= limit && corr <= 0.25 * pred_jump + 1e-12 * z_mag;
        if !ok && dk > min_dk {
            dk = (dk * 0.5).max(min_dk);
            continue;
        }
        if !finite {
            return Err(ModeError::NoConvergence);
        }
        (z, k, c_cur, dirty) = (trial, k_next, c, true);
        if is_real_axis(z) {
            return Ok(None);
        }
        if ok && iters <= 3 {
            dk = (dk * 2.0).min(max_dk);
        }
    }
    for _ in 0..50 {
        let next = newton(&c_cur, z);
        if !(next.0.is_finite() && next.1.is_finite()) {
            return Err(ModeError::NoConvergence);
        }
        let moved = (next.0 - z.0).hypot(next.1 - z.1);
        z = next;
        if moved <= 1e-13 * z.0.hypot(z.1) {
            return Ok((!is_real_axis(z)).then_some(z));
        }
    }
    Err(ModeError::NoConvergence)
}

pub(crate) fn add(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    (a.0 + b.0, a.1 + b.1)
}

pub(crate) fn mul(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
}

pub(crate) fn div(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    if b.0.abs() >= b.1.abs() {
        let r = b.1 / b.0;
        let d = b.0 + b.1 * r;
        ((a.0 + a.1 * r) / d, (a.1 - a.0 * r) / d)
    } else {
        let r = b.0 / b.1;
        let d = b.1 + b.0 * r;
        ((a.0 * r + a.1) / d, (a.1 * r - a.0) / d)
    }
}

/// Why [`DeliveredTank::modes`] has no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeError {
    /// Newton's method did not settle on a pole.
    NoConvergence,
    /// Both modes continued to the same pole.
    Merged,
}

/// The two modes of a [`DeliveredTank`] (see the module documentation).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Modes {
    /// The in-phase mode; `None` only if it is overdamped.
    pub in_phase: Option<Mode>,
    /// The antiphase mode; `None` if `C_t = 0` or `L_p = 0`, or if it is
    /// overdamped.
    pub antiphase: Option<Mode>,
}

/// One resonance of a [`DeliveredTank`]: its lossless frequency and gain,
/// and the loaded figures of the lossy network's pole assigned to it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mode {
    /// Lossless resonant frequency, hertz.
    pub frequency_hz: f64,
    /// Damped frequency `ω_d/2π` of the lossy pole, hertz.
    pub damped_hz: f64,
    /// Fractional shift from [`DeliveredTank::unshifted_hz`], `f/f₀ − 1`.
    pub shift: f64,
    /// Lossless die-to-tank voltage ratio `g = 1/(1 − ω²·L_p·C_L)` (signed).
    pub die_gain: f64,
    /// Loaded Q of the pole, `|s|/(2σ)`.
    pub loaded_q: f64,
    /// Magnitude of the tank-node impedance at the damped frequency, ohms.
    pub tank_impedance_ohm: f64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn smith_div_handles_extreme_magnitudes() {
        let cases = [
            ((-2e200, 0.0), (-1e200, 1e200), (1.0, 1.0)),
            ((3e200, -4e200), (1e200, -2e200), (2.2, 0.4)),
            ((-2e-200, 0.0), (-1e-200, 1e-200), (1.0, 1.0)),
            ((3e-200, -4e-200), (1e-200, -2e-200), (2.2, 0.4)),
        ];
        for (a, b, want) in cases {
            let got = div(a, b);
            assert!(got.0.is_finite() && got.1.is_finite());
            assert!((got.0 - want.0).abs() <= 1e-14);
            assert!((got.1 - want.1).abs() <= 1e-14);
        }
    }

    #[test]
    fn adaptive_continue_pole_fast_and_accurate() {
        let calls = Cell::new(0_usize);
        let coeffs = |k: f64| {
            calls.set(calls.get() + 1);
            [1.0, k * 0.03, 2.5 + k * k * 0.0002, k * 0.02, 1.0]
        };
        let dcoeffs = |k: f64| [0.0, 0.03, 2.0 * k * 0.0002, 0.02, 0.0];
        for w in [0.5_f64.sqrt(), 2.0_f64.sqrt()] {
            calls.set(0);
            let pole = continue_pole(&coeffs, &dcoeffs, w)
                .expect("converges")
                .expect("underdamped");
            assert!(calls.get() <= 20, "calls {}", calls.get());
            let (p, _) = eval_poly_and_deriv(&coeffs(1.0), pole);
            assert!(p.0.hypot(p.1) <= 1e-12);
        }

        let cl = 100e-12;
        let tank = |tank_h, tank_f, path_ohm| DeliveredTank {
            tank_h,
            tank_f,
            path_ohm,
            path_h: 1e-9,
            load_f: cl,
        };
        let check_vieta = |t: DeliveredTank| {
            let ms = t.modes(100.0).expect("converges");
            let pole = |m: Mode| {
                let wd = 2.0 * PI * m.damped_hz;
                (-wd / (4.0 * m.loaded_q * m.loaded_q - 1.0).sqrt(), wd)
            };
            let (pa, pb) = (pole(ms.in_phase.unwrap()), pole(ms.antiphase.unwrap()));
            let rt_t = 2.0 * PI * t.unshifted_hz() * t.tank_h / 100.0;
            let trace = 0.5 * (t.path_ohm / t.path_h + rt_t / t.tank_h);
            let det = 1.0 / (t.tank_h * t.tank_f * t.path_h * t.load_f);
            let got_det = (pa.0.hypot(pa.1) * pb.0.hypot(pb.1)).powi(2);
            assert!((pa.0 - pb.0).hypot(pa.1 - pb.1) > 1e-2 * pa.0.hypot(pa.1));
            assert!((-(pa.0 + pb.0) / trace - 1.0).abs() <= 1e-9);
            assert!((got_det / det - 1.0).abs() <= 1e-9);
        };

        let ct = 100.0 * cl;
        let lt_heavy = 1.0 / ((2.0 * PI * 500e6).powi(2) * (ct + cl));
        check_vieta(tank(lt_heavy, ct, 3.0));
        check_vieta(tank(1e-12, 1000.0 * cl, 5.0));

        let r_crit = 2.0 * (2e-9_f64 / cl).sqrt();
        let crit = |s| tank(1e-9, 0.0, r_crit * s).modes(f64::INFINITY).unwrap();
        assert!(crit(1.0 - 1e-6).in_phase.is_some());
        assert!(crit(1.0 + 1e-6).in_phase.is_none());
    }
}
