//! Discrete PID controller with derivative on measurement, integrator
//! clamping (anti-windup) and output saturation, in a fixed-point version
//! (Q15 signals, Q16.16 gains) and an f64 version.
//!
//! # The controller
//!
//! For setpoint r[n] and measurement y[n], with e[n] = r[n] − y[n]:
//!
//! ```text
//! u[n]   = sat( Kp·e[n] + I[n] − Kd·(y[n] − y[n−1]) )
//! I[n+1] = clamp( I[n] + Ki·e[n] )
//! ```
//!
//! The gains are per sample (Ki is the continuous gain times the sample
//! period, Kd the continuous gain over it). The integrator is forward Euler:
//! u[n] uses the errors before n, so I[0] = 0 and a constant error s gives
//! I[n] = Ki·s·n until it clamps. The derivative acts on the measurement, not
//! the error, so a setpoint step gives no derivative kick.
//!
//! The controller starts with I[0] = 0 and takes y[−1] = y[0], so the first
//! derivative term is 0: there is no kick from the first measurement, only
//! from later changes.
//!
//! `sat` limits to the output range [u_min, u_max]. `clamp` limits the
//! integrator to [min(u_min, 0), max(u_max, 0)]: the integrator alone can
//! never hold more than the output can show (clamping anti-windup), and the
//! range always holds 0, so I = 0 is a fixed point when the error is 0 (an
//! output range that excludes 0, such as a servo's [1000, 3000], does not
//! push the integrator to a limit by itself).
//!
//! # Fixed-point format and rounding
//!
//! r, y and u are `i16` in Q15 (v stands for v/2^15); u_min ≤ u_max are
//! `i16`. Kp, Ki, Kd are `i32` in Q16.16 (v stands for v/2^16, so gains in
//! [−32768, 32768)). Products of a Q16.16 gain and a Q15 difference are exact
//! in units of 2^−31 in an `i64`; e and y[n] − y[n−1] lie in [−65535, 65535],
//! so each product is below 2^47 in magnitude and the sum below 2^49.
//!
//! The integrator I is an `i64` in units of 2^−31, updated exactly and then
//! clamped to [min(u_min, 0)·2^16, max(u_max, 0)·2^16].
//!
//! The output is rounded once: `u = clamp( floor( (acc + 2^15) / 2^16 ),
//! u_min, u_max )` where acc = Kp·e + I − Kd·(y[n] − y[n−1]) in units of
//! 2^−31: round half up (toward +∞ on a tie), then saturate.
//!
//! # The f64 version
//!
//! [`Pid64`] computes the same formula in f64 with no rounding. Given the
//! same inputs, gains and limits converted exactly (v/2^15, v/2^16), its
//! arithmetic is exact (every value is a multiple of 2^−31 below 2^49 in
//! magnitude, within f64's 53 bits), so the Q15 output is within ½ unit
//! (2^−16) of 2^15 times the f64 output, or equal to the limit it saturated
//! at.

/// Q16.16 gains, per sample.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GainsQ16 {
    /// Proportional gain.
    pub kp: i32,
    /// Integral gain (per sample).
    pub ki: i32,
    /// Derivative gain (per sample).
    pub kd: i32,
}

/// f64 gains, per sample.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Gains64 {
    /// Proportional gain.
    pub kp: f64,
    /// Integral gain (per sample).
    pub ki: f64,
    /// Derivative gain (per sample).
    pub kd: f64,
}

impl GainsQ16 {
    /// The exact real values of the gains.
    pub fn to_f64(&self) -> Gains64 {
        let v = |g: i32| f64::from(g) / 65536.0;
        Gains64 {
            kp: v(self.kp),
            ki: v(self.ki),
            kd: v(self.kd),
        }
    }
}

/// The documented output step: floor((acc + 2^15)/2^16), clamped to
/// [lo, hi].
pub fn round_sat(acc: i64, lo: i16, hi: i16) -> i16 {
    ((acc + (1 << 15)) >> 16).clamp(lo.into(), hi.into()) as i16
}

/// The fixed-point controller (module docs).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PidQ15 {
    gains: GainsQ16,
    out_min: i16,
    out_max: i16,
    /// I[n] in units of 2^−31.
    integ: i64,
    /// y[n − 1], or `None` before the first sample.
    prev_meas: Option<i16>,
}

impl PidQ15 {
    /// A new controller (I = 0, no previous measurement) with output range
    /// [out_min, out_max].
    pub fn new(gains: GainsQ16, out_min: i16, out_max: i16) -> Self {
        assert!(out_min <= out_max, "empty output range");
        Self {
            gains,
            out_min,
            out_max,
            integ: 0,
            prev_meas: None,
        }
    }

    /// Take r[n] and y[n]; return u[n] and advance the state.
    pub fn step(&mut self, setpoint: i16, measurement: i16) -> i16 {
        let e = i64::from(setpoint) - i64::from(measurement);
        let prev = self.prev_meas.unwrap_or(measurement);
        let dy = i64::from(measurement) - i64::from(prev);
        let g = |k: i32| i64::from(k);
        let acc = g(self.gains.kp) * e + self.integ - g(self.gains.kd) * dy;
        let u = round_sat(acc, self.out_min, self.out_max);
        let lo = i64::from(self.out_min.min(0)) << 16;
        let hi = i64::from(self.out_max.max(0)) << 16;
        self.integ = (self.integ + g(self.gains.ki) * e).clamp(lo, hi);
        self.prev_meas = Some(measurement);
        u
    }

    /// I[n] in units of 2^−31.
    pub fn integrator(&self) -> i64 {
        self.integ
    }

    /// Return to the new state (I = 0, no previous measurement).
    pub fn reset(&mut self) {
        self.integ = 0;
        self.prev_meas = None;
    }
}

/// The f64 controller (module docs).
#[derive(Clone, Debug)]
pub struct Pid64 {
    gains: Gains64,
    out_min: f64,
    out_max: f64,
    integ: f64,
    /// y[n − 1], or `None` before the first sample.
    prev_meas: Option<f64>,
}

impl Pid64 {
    /// A new controller (I = 0, no previous measurement) with output range
    /// [out_min, out_max].
    pub fn new(gains: Gains64, out_min: f64, out_max: f64) -> Self {
        assert!(out_min <= out_max, "empty output range");
        Self {
            gains,
            out_min,
            out_max,
            integ: 0.0,
            prev_meas: None,
        }
    }

    /// Take r[n] and y[n]; return u[n] and advance the state.
    pub fn step(&mut self, setpoint: f64, measurement: f64) -> f64 {
        let e = setpoint - measurement;
        let dy = measurement - self.prev_meas.unwrap_or(measurement);
        let raw = self.gains.kp * e + self.integ - self.gains.kd * dy;
        let u = raw.clamp(self.out_min, self.out_max);
        let (lo, hi) = (self.out_min.min(0.0), self.out_max.max(0.0));
        self.integ = (self.integ + self.gains.ki * e).clamp(lo, hi);
        self.prev_meas = Some(measurement);
        u
    }

    /// I[n].
    pub fn integrator(&self) -> f64 {
        self.integ
    }
}
