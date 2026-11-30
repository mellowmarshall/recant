//! Radix-2 decimation-in-time complex FFT and inverse FFT (Cooley–Tukey,
//! 1965), for lengths N = 2^k with 0 ≤ k ≤ 12: a Q15 integer version and an
//! f64 version.
//!
//! Both versions use the same order of work: the input is put in bit-reversed
//! order, then log2(N) stages of butterflies run with block lengths
//! L = 2, 4, …, N. A butterfly takes the pair (a, b) at distance L/2 and the
//! twiddle W = e^(∓2πi·j/L) and gives (a + b·W, a − b·W). The forward
//! transform uses e^(−2πi·j/L); the inverse uses e^(+2πi·j/L).
//!
//! # Q15 format
//!
//! A Q15 value is an `i16` v that stands for v / 2^15, so the range is
//! [−1, 1 − 2^−15].
//!
//! Twiddles. The twiddle table has a quarter wave of cosines,
//! `C[k] = round(32767 · cos(2π·k/4096))` for k = 0..=1024, where round is
//! round half away from zero. The scale is 32767, not 32768, so W^0 fits an
//! `i16` with no saturation. All other twiddle values come from C by exact
//! quarter-wave symmetry ([`twiddle_q15`]). There are no ties: no
//! 32767·cos(2πk/4096) is within 10^−6 of a half-integer (a test checks
//! this), so the table does not depend on the last bits of the platform
//! `cos`. The build script (build.rs) evaluates it on the host, so the Q15
//! version needs no `cos` and builds without `std`. A length-N transform
//! uses every (4096/N)-th entry.
//!
//! Butterfly. With the twiddle (wr, wi) as integers, every output component
//! is computed exactly in `i64` and rounded once:
//!
//! ```text
//! top    = sat16( floor( (a·2^15 + b·w + 2^15) / 2^16 ) )
//! bottom = sat16( floor( (a·2^15 − b·w + 2^15) / 2^16 ) )
//! ```
//!
//! per real and imaginary part, with b·w the exact complex product of
//! integers. That is (a ± b·W)/2 with one round-half-up and a saturation to
//! [−32768, 32767]. The scale of ½ per stage is the overflow policy: the
//! exact scaled butterfly cannot grow a modulus (|(a ± bW)/2| ≤ max(|a|, |b|)
//! for |W| ≤ 1), so when every input has modulus at most 32767 the exact
//! scaled values stay in range. Inputs of larger modulus (for example
//! (−32768, −32768), modulus 46341) can drive a component out of range; then
//! the saturation clamps it. The saturation always holds the rounded result
//! in range; when the exact value is in range, saturation moves the result
//! toward it, so it never adds error.
//!
//! The Q15 outputs are therefore scaled by 1/N:
//! [`fft_q15`] gives X[k]/N with X[k] = Σ x[n]·e^(−2πi·nk/N), and
//! [`ifft_q15`] gives (1/N)·Σ X[k]·e^(+2πi·nk/N), the true inverse DFT.
//! Thus `ifft_q15(fft_q15(x))` is about x/N.
//!
//! Error bound. Let M be the largest input modulus (M ≤ 32767). Each stage
//! adds at most √2/2 (one rounding per component) plus
//! M·(1 + √2/2)/2^16 (the twiddle error |w/2^15 − W| ≤ (1 + √2/2)/2^15:
//! 1/2^15 from the 32767 scale and (√2/2)/2^15 from the rounding of the two
//! components, times |b| ≤ M, times the ½ of the stage). Errors already
//! present pass through a scaled butterfly without growth. Thus each output
//! of a length-N transform differs from the exact scaled value, in modulus,
//! by at most `log2(N) · (√2/2 + M·(1 + √2/2)/2^16)` units of 2^−15
//! ([`q15_error_bound`]); about 1.56·log2(N) at full scale.
//!
//! # f64 version
//!
//! [`fft_f64`] is the unscaled DFT X[k]; [`ifft_f64`] divides by N at the
//! end. Twiddles are `cos`/`sin` of −2π·j/L (forward) evaluated in f64.

use alloc::vec::Vec;

// `MAX_LOG2` and the quarter-wave table `QUARTER_COS_Q15`, evaluated on
// the host by the build script (build.rs), which defines them.
include!(concat!(env!("OUT_DIR"), "/fft_table.rs"));

/// The largest supported length, 4096. The twiddle table is for this length.
pub const MAX_LEN: usize = 1 << MAX_LOG2;

/// A complex Q15 value: re/2^15 + i·im/2^15.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cq15 {
    /// Real part.
    pub re: i16,
    /// Imaginary part.
    pub im: i16,
}

/// A complex f64 value.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct C64 {
    /// Real part.
    pub re: f64,
    /// Imaginary part.
    pub im: f64,
}

impl C64 {
    /// The value re + i·im.
    pub fn new(re: f64, im: f64) -> Self {
        Self { re, im }
    }

    #[cfg(feature = "std")]
    /// e^(iθ).
    pub fn cis(theta: f64) -> Self {
        Self::new(theta.cos(), theta.sin())
    }

    /// The product with a real number.
    pub fn scale(self, s: f64) -> Self {
        Self::new(self.re * s, self.im * s)
    }

    /// The complex conjugate.
    pub fn conj(self) -> Self {
        Self::new(self.re, -self.im)
    }

    #[cfg(feature = "std")]
    /// The modulus |z|.
    pub fn abs(self) -> f64 {
        self.re.hypot(self.im)
    }
}

impl core::ops::Add for C64 {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        Self::new(self.re + o.re, self.im + o.im)
    }
}

impl core::ops::Sub for C64 {
    type Output = Self;
    fn sub(self, o: Self) -> Self {
        Self::new(self.re - o.re, self.im - o.im)
    }
}

impl core::ops::Mul for C64 {
    type Output = Self;
    fn mul(self, o: Self) -> Self {
        Self::new(
            self.re * o.re - self.im * o.im,
            self.re * o.im + self.im * o.re,
        )
    }
}

/// `C[k] = round(32767 · cos(2π·k/4096))` for k in 0..=1024 (a quarter wave),
/// round half away from zero.
pub fn quarter_cos_q15(k: usize) -> i16 {
    assert!(k <= MAX_LEN / 4, "quarter-wave index {k} out of range");
    QUARTER_COS_Q15[k]
}

/// The Q15 values (cos, sin) of 2π·k/4096 for k in 0..2048 (a half wave),
/// from the quarter-wave table by exact symmetry: for k ≤ 1024,
/// (C[k], C[1024 − k]); for k > 1024, (−C[2048 − k], C[k − 1024]).
pub fn twiddle_q15(k: usize) -> (i16, i16) {
    let q = MAX_LEN / 4;
    assert!(k < 2 * q, "twiddle index {k} out of range");
    if k <= q {
        (quarter_cos_q15(k), quarter_cos_q15(q - k))
    } else {
        (-quarter_cos_q15(2 * q - k), quarter_cos_q15(k - q))
    }
}

/// The error bound of the module docs, in units of 2^−15, for a length-`n`
/// Q15 transform whose inputs have modulus at most `max_modulus`.
pub fn q15_error_bound(n: usize, max_modulus: f64) -> f64 {
    let half_sqrt2 = core::f64::consts::FRAC_1_SQRT_2;
    log2_len(n) as f64 * (half_sqrt2 + max_modulus * (1.0 + half_sqrt2) / 65536.0)
}

/// log2 of a supported length; panics on any other length.
fn log2_len(n: usize) -> u32 {
    assert!(
        n.is_power_of_two() && n <= MAX_LEN,
        "FFT length {n} is not a power of two in 1..=4096"
    );
    n.trailing_zeros()
}

/// Put `v` in bit-reversed index order.
fn bit_reverse<T>(v: &mut [T]) {
    let bits = log2_len(v.len());
    for i in 0..v.len() {
        let j = if bits == 0 {
            0
        } else {
            i.reverse_bits() >> (usize::BITS - bits)
        };
        if i < j {
            v.swap(i, j);
        }
    }
}

/// The decimation-in-time stage loop shared by both versions. `butterfly`
/// gets (a, b, j, L) and returns (top, bottom); the twiddle is W_L^j.
fn dit<T: Copy>(x: &[T], butterfly: impl Fn(T, T, usize, usize) -> (T, T)) -> Vec<T> {
    let mut v = x.to_vec();
    bit_reverse(&mut v);
    let n = v.len();
    let mut len = 2;
    while len <= n {
        let half = len / 2;
        for start in (0..n).step_by(len) {
            for j in 0..half {
                let (top, bottom) = butterfly(v[start + j], v[start + j + half], j, len);
                v[start + j] = top;
                v[start + j + half] = bottom;
            }
        }
        len *= 2;
    }
    v
}

/// floor((v + 2^15) / 2^16), saturated to `i16`.
fn round_half_sat(v: i64) -> i16 {
    ((v + (1 << 15)) >> 16).clamp(i16::MIN.into(), i16::MAX.into()) as i16
}

/// One Q15 butterfly with the ½ stage scale (module docs).
fn butterfly_q15(a: Cq15, b: Cq15, w: (i16, i16)) -> (Cq15, Cq15) {
    let (ar, ai) = (i64::from(a.re) << 15, i64::from(a.im) << 15);
    let (br, bi) = (i64::from(b.re), i64::from(b.im));
    let (wr, wi) = (i64::from(w.0), i64::from(w.1));
    let (tr, ti) = (br * wr - bi * wi, br * wi + bi * wr);
    let top = Cq15 {
        re: round_half_sat(ar + tr),
        im: round_half_sat(ai + ti),
    };
    let bottom = Cq15 {
        re: round_half_sat(ar - tr),
        im: round_half_sat(ai - ti),
    };
    (top, bottom)
}

/// The Q15 twiddle W_L^j = e^(sign·2πi·j/L), sign = −1 forward, +1 inverse.
fn q15_twiddle(j: usize, len: usize, inverse: bool) -> (i16, i16) {
    let (c, s) = twiddle_q15(j * (MAX_LEN / len));
    if inverse { (c, s) } else { (c, -s) }
}

/// The scaled forward Q15 FFT: X[k]/N (module docs).
pub fn fft_q15(x: &[Cq15]) -> Vec<Cq15> {
    #[cfg(all(feature = "xcv", target_arch = "riscv32"))]
    if let Some(y) = crate::xcv::fft_q15(x, false) {
        return y;
    }
    dit(x, |a, b, j, len| {
        butterfly_q15(a, b, q15_twiddle(j, len, false))
    })
}

/// The scaled inverse Q15 FFT: (1/N)·Σ X[k]·e^(+2πi·nk/N) (module docs).
pub fn ifft_q15(x: &[Cq15]) -> Vec<Cq15> {
    #[cfg(all(feature = "xcv", target_arch = "riscv32"))]
    if let Some(y) = crate::xcv::fft_q15(x, true) {
        return y;
    }
    dit(x, |a, b, j, len| {
        butterfly_q15(a, b, q15_twiddle(j, len, true))
    })
}

#[cfg(feature = "std")]
/// The f64 butterfly with W = e^(sign·2πi·j/L).
fn butterfly_f64(a: C64, b: C64, j: usize, len: usize, sign: f64) -> (C64, C64) {
    let w = C64::cis(sign * 2.0 * core::f64::consts::PI * j as f64 / len as f64);
    let t = b * w;
    (a + t, a - t)
}

#[cfg(feature = "std")]
/// The unscaled forward FFT: X[k] = Σ x[n]·e^(−2πi·nk/N).
pub fn fft_f64(x: &[C64]) -> Vec<C64> {
    dit(x, |a, b, j, len| butterfly_f64(a, b, j, len, -1.0))
}

#[cfg(feature = "std")]
/// The inverse FFT: x[n] = (1/N)·Σ X[k]·e^(+2πi·nk/N).
pub fn ifft_f64(x: &[C64]) -> Vec<C64> {
    let n = x.len() as f64;
    dit(x, |a, b, j, len| butterfly_f64(a, b, j, len, 1.0))
        .into_iter()
        .map(|z| z.scale(1.0 / n))
        .collect()
}
