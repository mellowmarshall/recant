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
        let w0 = 2.0 * PI * self.unshifted_hz();
        let rt = w0 * lt / q_tank;
        let c1_k = rt * ct + r * cl + rt * cl;
        let c2_k2 = r * rt * cl * ct;
        let c3_k = r * cl * lt * ct + lp * cl * rt * ct;
        let coefficients = |k: f64| [1.0, k * c1_k, b + (k * k) * c2_k2, k * c3_k, a];
        let mut poles = [None; 2];
        for k in 0..count {
            poles[k] = continue_pole(&coefficients, lossless[k].sqrt())?;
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
                    shift: frequency_hz / self.unshifted_hz() - 1.0,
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

/// Follows the root `jw` of the lossless polynomial (`coefficients(0)`) to
/// the root of `coefficients(1)`, the losses scaled by `k` in 1000 steps with
/// Newton iterations at each, then polishes it. `None` if it reaches the
/// real axis (the pole pair has turned real).
fn continue_pole(
    coefficients: &impl Fn(f64) -> [f64; 5],
    w: f64,
) -> Result<Option<(f64, f64)>, ModeError> {
    let newton = |c: &[f64; 5], z: (f64, f64)| {
        let (zr, zi) = z;
        let mut pr = c[4];
        let mut pi = 0.0;
        let mut dpr = 0.0;
        let mut dpi = 0.0;
        for ck in [c[3], c[2], c[1], c[0]] {
            let ndpr = dpr * zr - dpi * zi + pr;
            let ndpi = dpr * zi + dpi * zr + pi;
            let npr = pr * zr - pi * zi + ck;
            let npi = pr * zi + pi * zr;
            dpr = ndpr;
            dpi = ndpi;
            pr = npr;
            pi = npi;
        }
        let step = div((pr, pi), (dpr, dpi));
        (zr - step.0, zi - step.1)
    };
    let steps = 1000;
    let inv_steps = 1.0 / f64::from(steps);
    let mut z = (0.0, w);
    for i in 1..=steps {
        let c = coefficients(f64::from(i) * inv_steps);
        for _ in 0..8 {
            let next = newton(&c, z);
            let scale = z.0.abs().max(z.1.abs());
            let moved = (next.0 - z.0).abs().max((next.1 - z.1).abs());
            z = next;
            if moved <= 1e-14 * scale {
                break;
            }
        }
        if !(z.0.is_finite() && z.1.is_finite()) {
            return Err(ModeError::NoConvergence);
        }
        if z.1 <= 0.0 || (z.1 <= 1.000001e-6 * z.0.abs() && z.1 <= 1e-6 * z.0.hypot(z.1)) {
            return Ok(None);
        }
    }
    let c = coefficients(1.0);
    for _ in 0..50 {
        let next = newton(&c, z);
        let moved = (next.0 - z.0).hypot(next.1 - z.1);
        z = next;
        if moved <= 1e-13 * z.0.hypot(z.1) {
            return Ok(Some(z));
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
    let d = b.0 * b.0 + b.1 * b.1;
    ((a.0 * b.0 + a.1 * b.1) / d, (a.1 * b.0 - a.0 * b.1) / d)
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
