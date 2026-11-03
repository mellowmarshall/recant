//! Biquad IIR cascade in direct form I, in a Q14 integer version and an f64
//! version.
//!
//! One section is
//!
//! ```text
//! y[n] = b0·x[n] + b1·x[n−1] + b2·x[n−2] − a1·y[n−1] − a2·y[n−2]
//! ```
//!
//! (a0 = 1), the transfer function (b0 + b1·z⁻¹ + b2·z⁻²)/(1 + a1·z⁻¹ +
//! a2·z⁻²). A cascade feeds the output of each section to the next. Every
//! section starts at rest (all past x and y zero).
//!
//! # Q14 format, rounding and overflow
//!
//! Coefficients are `i16` in Q14 (v stands for v/2^14), so the range is
//! [−2, 2 − 2^−14] and |a1| < 2 fits, as a stable second-order section needs.
//! Samples x and y are `i16` integers (any Q format, the same at the input and
//! output of every section).
//!
//! Each section sums the five products exactly in an `i64` accumulator (each
//! product is at most 2^30 in magnitude, so five cannot overflow), then rounds
//! and saturates once: `y[n] = sat16( floor( (acc + 2^13) / 2^14 ) )`,
//! round half up then clamp to [−32768, 32767]. The stored past outputs are
//! these rounded, saturated values, so the next section and the feedback both
//! see exactly the `i16` output.

use alloc::vec;
use alloc::vec::Vec;

/// Q14 fractional bits.
pub const FRAC_BITS: u32 = 14;

/// One second-order section with Q14 coefficients (module docs).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BiquadQ14 {
    /// Feed-forward b0, b1, b2.
    pub b: [i16; 3],
    /// Feedback a1.
    pub a1: i16,
    /// Feedback a2.
    pub a2: i16,
}

/// One second-order section with f64 coefficients.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Biquad64 {
    /// Feed-forward b0, b1, b2.
    pub b: [f64; 3],
    /// Feedback a1.
    pub a1: f64,
    /// Feedback a2.
    pub a2: f64,
}

#[cfg(feature = "std")]
/// A real coefficient to Q14: round(c·2^14) half away from zero, saturated to
/// [−32768, 32767].
pub fn to_q14(c: f64) -> i16 {
    (c * f64::from(1u32 << FRAC_BITS))
        .round()
        .clamp(i16::MIN.into(), i16::MAX.into()) as i16
}

impl BiquadQ14 {
    #[cfg(feature = "std")]
    /// The Q14 section nearest to `s`, coefficient by coefficient ([`to_q14`]).
    pub fn from_f64(s: &Biquad64) -> Self {
        Self {
            b: s.b.map(to_q14),
            a1: to_q14(s.a1),
            a2: to_q14(s.a2),
        }
    }

    /// The exact real values of the Q14 coefficients.
    pub fn to_f64(&self) -> Biquad64 {
        let v = |c: i16| f64::from(c) / f64::from(1u32 << FRAC_BITS);
        Biquad64 {
            b: self.b.map(v),
            a1: v(self.a1),
            a2: v(self.a2),
        }
    }
}

/// floor((acc + 2^13)/2^14), saturated to `i16`.
pub fn round_sat_q14(acc: i64) -> i16 {
    ((acc + (1 << (FRAC_BITS - 1))) >> FRAC_BITS).clamp(i16::MIN.into(), i16::MAX.into()) as i16
}

/// Past samples of one section: x[n−1], x[n−2], y[n−1], y[n−2].
#[derive(Clone, Copy, Debug, Default)]
struct State<T> {
    x1: T,
    x2: T,
    y1: T,
    y2: T,
}

impl<T: Copy> State<T> {
    /// Shift in the new input and output.
    fn shift(&mut self, x: T, y: T) {
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
    }
}

/// A streaming Q14 biquad cascade.
#[derive(Clone, Debug)]
pub struct CascadeQ14 {
    sections: Vec<BiquadQ14>,
    state: Vec<State<i16>>,
}

impl CascadeQ14 {
    /// A cascade at rest.
    pub fn new(sections: &[BiquadQ14]) -> Self {
        Self {
            sections: sections.to_vec(),
            state: vec![State::default(); sections.len()],
        }
    }

    /// Feed one sample through every section; return the last output.
    pub fn push(&mut self, x: i16) -> i16 {
        let mut v = x;
        for (s, st) in self.sections.iter().zip(&mut self.state) {
            let w = |c: i16, d: i16| i64::from(c) * i64::from(d);
            let acc = w(s.b[0], v) + w(s.b[1], st.x1) + w(s.b[2], st.x2)
                - w(s.a1, st.y1)
                - w(s.a2, st.y2);
            let y = round_sat_q14(acc);
            st.shift(v, y);
            v = y;
        }
        v
    }
}

/// Filter `x` from rest through the Q14 cascade.
pub fn filter_q14(sections: &[BiquadQ14], x: &[i16]) -> Vec<i16> {
    let mut c = CascadeQ14::new(sections);
    x.iter().map(|&s| c.push(s)).collect()
}

/// Filter `x` from rest through the f64 cascade (no rounding).
pub fn filter_f64(sections: &[Biquad64], x: &[f64]) -> Vec<f64> {
    let mut state = vec![State::<f64>::default(); sections.len()];
    x.iter()
        .map(|&input| {
            let mut v = input;
            for (s, st) in sections.iter().zip(&mut state) {
                let y = s.b[0] * v + s.b[1] * st.x1 + s.b[2] * st.x2 - s.a1 * st.y1 - s.a2 * st.y2;
                st.shift(v, y);
                v = y;
            }
            v
        })
        .collect()
}
