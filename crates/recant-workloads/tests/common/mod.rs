//! A bit-exact reference for the Q15 FFT of `fft`, shared by the FFT and
//! cross-correlation tests. It is written from the module-doc formulas with a
//! different structure: recursive decimation in time (no bit-reverse pass),
//! twiddles taken directly as round(32767·cos θ), round(32767·sin θ) (no
//! quarter-wave table), and exact floor division (`div_euclid`) instead of
//! shifts.

use core::f64::consts::PI;
use recant_workloads::fft::Cq15;

/// sat16(⌊(v + 2^15) / 2^16⌋).
fn round_sat(v: i64) -> i16 {
    (v + 32768)
        .div_euclid(65536)
        .clamp(i16::MIN.into(), i16::MAX.into()) as i16
}

/// The scaled Q15 transform of length-2^k `x`: forward with
/// W = e^(−2πi·k/N), inverse with e^(+2πi·k/N); each level computes
/// (E[k] ± W^k·O[k]) / 2 with the documented rounding and saturation.
pub fn fft_q15_ref(x: &[Cq15], inverse: bool) -> Vec<Cq15> {
    let n = x.len();
    if n == 1 {
        return x.to_vec();
    }
    let even: Vec<Cq15> = x.iter().step_by(2).copied().collect();
    let odd: Vec<Cq15> = x.iter().skip(1).step_by(2).copied().collect();
    let (e, o) = (fft_q15_ref(&even, inverse), fft_q15_ref(&odd, inverse));
    let mut out = vec![Cq15::default(); n];
    for k in 0..n / 2 {
        let theta = 2.0 * PI * k as f64 / n as f64;
        let wr = (32767.0 * theta.cos()).round() as i64;
        let ws = (32767.0 * theta.sin()).round() as i64;
        let wi = if inverse { ws } else { -ws };
        let (br, bi) = (i64::from(o[k].re), i64::from(o[k].im));
        let (pr, pi) = (br * wr - bi * wi, br * wi + bi * wr);
        let (ar, ai) = (i64::from(e[k].re) * 32768, i64::from(e[k].im) * 32768);
        out[k] = Cq15 {
            re: round_sat(ar + pr),
            im: round_sat(ai + pi),
        };
        out[k + n / 2] = Cq15 {
            re: round_sat(ar - pr),
            im: round_sat(ai - pi),
        };
    }
    out
}
