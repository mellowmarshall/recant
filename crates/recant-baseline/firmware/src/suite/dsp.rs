//! The sensor DSP workloads: the Q15 FFT, the Q15 FIR, the Q14 biquad
//! cascade, the cross-correlation (direct and through the FFT) and the
//! integer wavelets. The signals are inputs made by a formula here (any
//! signal in range works; the golden values are computed).

use super::{Emit, emit_halves, emit_i32};
use core::hint::black_box;
use recant_workloads::fft::{Cq15, fft_q15};
use recant_workloads::iir::{BiquadQ14, filter_q14};
use recant_workloads::{fir as fir_k, wavelet, xcorr as xc};

/// Samples of the FFT, FIR, IIR and wavelet signals.
pub const LEN: usize = 64;

/// The test signal: the sum of an irregular step sequence of period 23
/// (levels n·37 mod 23) and a triangle of period 64, in Q15, with peaks at
/// about a third of full scale.
pub const SIGNAL: [i16; LEN] = {
    let mut x = [0i16; LEN];
    let mut n = 0;
    while n < LEN {
        let saw = (n * 37 % 23) as i32 * 600 - 6600;
        let tri = if n < 32 { n as i32 } else { 64 - n as i32 } * 300 - 4800;
        x[n] = (saw + tri) as i16;
        n += 1;
    }
    x
};

/// The FFT input: [`SIGNAL`] as the real part, its reversal as the
/// imaginary part.
pub fn fft(emit: Emit) {
    let s = black_box(&SIGNAL);
    let x: [Cq15; LEN] = core::array::from_fn(|n| Cq15 {
        re: s[n],
        im: s[LEN - 1 - n],
    });
    let out = fft_q15(&x);
    emit_halves(emit, out.iter().flat_map(|c| [c.re, c.im]));
}

/// The FIR taps (Q15): a symmetric 16-tap low-pass.
pub const FIR_TAPS: [i16; 16] = [
    -300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300,
];

/// [`SIGNAL`] through the FIR filter [`FIR_TAPS`].
pub fn fir(emit: Emit) {
    emit_halves(
        emit,
        fir_k::filter(black_box(&FIR_TAPS), black_box(&SIGNAL)),
    );
}

/// The IIR cascade (Q14): two stable sections, a low-pass with poles at
/// radius 0.8 and angle π/4 and a band-pass with poles at radius 0.7 and
/// angle π/3.
pub const IIR_SECTIONS: [BiquadQ14; 2] = [
    BiquadQ14 {
        b: [1638, 3277, 1638],
        a1: -18536,
        a2: 10486,
    },
    BiquadQ14 {
        b: [4096, 0, -4096],
        a1: -11469,
        a2: 8028,
    },
];

/// [`SIGNAL`] through the cascade [`IIR_SECTIONS`].
pub fn iir(emit: Emit) {
    emit_halves(
        emit,
        filter_q14(black_box(&IIR_SECTIONS), black_box(&SIGNAL)),
    );
}

/// The correlation's template: 16 samples of [`SIGNAL`] from sample 9.
fn template() -> &'static [i16] {
    &black_box(&SIGNAL)[9..25]
}

/// The direct cross-correlation of the first 32 samples of [`SIGNAL`]
/// with the template: the peak lag, then each value's low and high words.
pub fn xcorr(emit: Emit) {
    let c = xc::direct(&black_box(&SIGNAL)[..32], template());
    emit(c.peak_lag() as u32);
    for v in c.values {
        emit(v as u32);
        emit((v >> 32) as u32);
    }
}

/// The cross-spectrum shift of the FFT correlation.
pub const XCORR_SHIFT: u32 = 0;

/// The same correlation through the Q15 FFT: the peak lag, then the
/// values.
pub fn xcorr_fft(emit: Emit) {
    let c = xc::via_fft(&black_box(&SIGNAL)[..32], template(), XCORR_SHIFT);
    emit(c.peak_lag() as u32);
    emit_halves(emit, c.values);
}

/// [`SIGNAL`] as the `i32` wavelet input.
fn wavelet_input() -> [i32; LEN] {
    let s = black_box(&SIGNAL);
    core::array::from_fn(|n| i32::from(s[n]))
}

/// The integer D4 analysis of [`SIGNAL`]: approximation, then detail.
pub fn wavelet_d4(emit: Emit) {
    let (s, d) = wavelet::d4_forward_int(&wavelet_input());
    emit_i32(emit, s);
    emit_i32(emit, d);
}

/// The integer Haar analysis of [`SIGNAL`]: approximation, then detail.
pub fn wavelet_haar(emit: Emit) {
    let (s, d) = wavelet::haar_forward_int(&wavelet_input());
    emit_i32(emit, s);
    emit_i32(emit, d);
}
