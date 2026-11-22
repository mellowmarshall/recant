//! FFT checks against independent definitions: a naive O(N²) DFT, closed-form
//! transforms, the inverse round trip, Parseval's theorem, and, for the Q15
//! version, the f64 FFT within the error bound derived in the `fft` module
//! docs (`fft::q15_error_bound`).
//!
//! The Q15 version is also checked bit for bit against the independent
//! reference in `common` (recursive, direct twiddles, floor division), on
//! full-scale, saturating and rounding-tie inputs, and for rounding bias.
//!
//! Pseudo-random inputs come from the Numerical Recipes LCG
//! s ← 1664525·s + 1013904223 (mod 2^32), sample = top 16 bits as `i16`.

use crate::common;

use common::fft_q15_ref;
use core::f64::consts::PI;
use recant_workloads::fft::{self, C64, Cq15};

/// The Numerical Recipes LCG of the file docs.
struct Lcg(u32);

impl Lcg {
    fn next_i16(&mut self) -> i16 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 16) as u16 as i16
    }
}

/// The DFT by its definition, X[k] = Σ x[n]·e^(−2πi·nk/N). The exponent
/// index nk is reduced mod N first, so every twiddle comes from an exact
/// angle 2πm/N with m < N.
fn naive_dft(x: &[C64]) -> Vec<C64> {
    let n = x.len();
    let w: Vec<C64> = (0..n)
        .map(|m| C64::cis(-2.0 * PI * m as f64 / n as f64))
        .collect();
    (0..n)
        .map(|k| {
            x.iter()
                .enumerate()
                .fold(C64::default(), |acc, (j, &v)| acc + v * w[(j * k) % n])
        })
        .collect()
}

fn max_err(a: &[C64], b: &[C64]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(&p, &q)| (p - q).abs())
        .fold(0.0, f64::max)
}

fn max_abs(a: &[C64]) -> f64 {
    a.iter().map(|z| z.abs()).fold(0.0, f64::max)
}

fn lcg_complex(n: usize, seed: u32) -> Vec<C64> {
    let mut g = Lcg(seed);
    (0..n)
        .map(|_| C64::new(f64::from(g.next_i16()), f64::from(g.next_i16())))
        .collect()
}

/// f64 FFT equals the naive DFT to 1e-9 of the largest bin, for every
/// supported length 1..=4096.
#[test]
fn f64_fft_matches_naive_dft() {
    for k in 0..=fft::MAX_LOG2 {
        let x = lcg_complex(1 << k, 7 + k);
        let fast = fft::fft_f64(&x);
        let slow = naive_dft(&x);
        let scale = max_abs(&slow).max(1.0);
        assert!(max_err(&fast, &slow) <= 1e-9 * scale, "N = {}", 1 << k);
    }
}

/// Closed forms: impulse → flat; shifted impulse → e^(−2πi·k·n0/N); complex
/// exponential at bin m → N at bin m only; real cosine → N/2 at bins m and
/// N − m; constant c → N·c at DC.
#[test]
fn f64_fft_closed_forms() {
    for n in [16usize, 256, 4096] {
        let tol = 1e-9 * n as f64;
        let nf = n as f64;
        let at = |n0: usize| -> Vec<C64> {
            (0..n)
                .map(|i| C64::new(if i == n0 { 1.0 } else { 0.0 }, 0.0))
                .collect()
        };
        let flat = vec![C64::new(1.0, 0.0); n];
        assert!(max_err(&fft::fft_f64(&at(0)), &flat) <= tol);

        let n0 = 3;
        let expect: Vec<C64> = (0..n)
            .map(|k| C64::cis(-2.0 * PI * ((k * n0) % n) as f64 / nf))
            .collect();
        assert!(max_err(&fft::fft_f64(&at(n0)), &expect) <= tol);

        let m = 5;
        let tone: Vec<C64> = (0..n)
            .map(|i| C64::cis(2.0 * PI * ((i * m) % n) as f64 / nf))
            .collect();
        let mut one_bin = vec![C64::default(); n];
        one_bin[m] = C64::new(nf, 0.0);
        assert!(max_err(&fft::fft_f64(&tone), &one_bin) <= tol);

        let cosine: Vec<C64> = tone.iter().map(|z| C64::new(z.re, 0.0)).collect();
        let mut two_bins = vec![C64::default(); n];
        two_bins[m] = C64::new(nf / 2.0, 0.0);
        two_bins[n - m] = C64::new(nf / 2.0, 0.0);
        assert!(max_err(&fft::fft_f64(&cosine), &two_bins) <= tol);

        let c = C64::new(-0.75, 0.25);
        let mut dc = vec![C64::default(); n];
        dc[0] = c.scale(nf);
        assert!(max_err(&fft::fft_f64(&vec![c; n]), &dc) <= tol);
    }
}

/// IFFT(FFT(x)) = x to 1e-9 of the signal scale, and Parseval:
/// Σ|x|² = (1/N)·Σ|X|² to 1e-12 relative.
#[test]
fn f64_round_trip_and_parseval() {
    for k in [0u32, 1, 4, 9, 12] {
        let x = lcg_complex(1 << k, 99 + k);
        let big = fft::fft_f64(&x);
        assert!(max_err(&fft::ifft_f64(&big), &x) <= 1e-9 * max_abs(&x));
        let ex: f64 = x.iter().map(|z| z.abs().powi(2)).sum();
        let eb: f64 = big.iter().map(|z| z.abs().powi(2)).sum::<f64>() / x.len() as f64;
        assert!((ex - eb).abs() <= 1e-12 * ex, "N = {}", 1 << k);
    }
}

/// The Q15 twiddle table follows its documented rule with no tie near a
/// rounding boundary (so the platform `cos` cannot change it), and the
/// half-wave values equal the direct rule round(32767·cos), round(32767·sin).
#[test]
fn q15_twiddle_table_rule() {
    let mut margin = f64::MAX;
    for k in 0..=fft::MAX_LEN / 4 {
        let v = 32767.0 * (2.0 * PI * k as f64 / 4096.0).cos();
        margin = margin.min(((v - v.floor()) - 0.5).abs());
    }
    assert!(margin > 1e-6, "tie margin {margin}");
    assert_eq!(fft::quarter_cos_q15(0), 32767);
    assert_eq!(fft::quarter_cos_q15(1024), 0);
    for k in 0..fft::MAX_LEN / 2 {
        let t = 2.0 * PI * k as f64 / 4096.0;
        let direct = (
            (32767.0 * t.cos()).round() as i16,
            (32767.0 * t.sin()).round() as i16,
        );
        assert_eq!(fft::twiddle_q15(k), direct, "k = {k}");
    }
}

fn to_q15(x: &[(i16, i16)]) -> Vec<Cq15> {
    x.iter().map(|&(re, im)| Cq15 { re, im }).collect()
}

fn to_c64(x: &[Cq15]) -> Vec<C64> {
    x.iter()
        .map(|z| C64::new(f64::from(z.re), f64::from(z.im)))
        .collect()
}

/// Assert |q − exact| ≤ bound element by element, where `exact` is in the
/// same integer units as `q`. A slack of 1e-6 covers the f64 oracle's own
/// rounding.
fn assert_within(q: &[Cq15], exact: &[C64], bound: f64, what: &str) {
    let err = max_err(&to_c64(q), exact);
    assert!(
        err <= bound + 1e-6,
        "{what}: error {err} over bound {bound}"
    );
}

/// The real test signals of length n: a sinusoid plus a linear chirp, a
/// full-scale impulse, a full-scale square wave (period 16) and an LCG
/// complex sequence with modulus at most 32767.
fn q15_signals(n: usize) -> Vec<(&'static str, Vec<(i16, i16)>)> {
    let nf = n as f64;
    let chirp = (0..n)
        .map(|i| {
            let t = i as f64;
            let v = 14000.0 * (2.0 * PI * 3.0 * t / nf + 0.4).sin()
                + 14000.0 * (PI * t * t / (2.0 * nf)).sin();
            (v.round() as i16, 0)
        })
        .collect();
    let mut impulse = vec![(0i16, 0i16); n];
    impulse[n / 3] = (32767, 0);
    let square = (0..n)
        .map(|i| (if (i / 8) % 2 == 0 { 32767 } else { -32767 }, 0))
        .collect();
    let mut g = Lcg(2024);
    let noise = (0..n)
        .map(|_| {
            let r = |v: i16| (i32::from(v) * 23170 / 32768) as i16;
            (r(g.next_i16()), r(g.next_i16()))
        })
        .collect();
    vec![
        ("sinusoid+chirp", chirp),
        ("impulse", impulse),
        ("square", square),
        ("lcg complex", noise),
    ]
}

/// Q15 forward FFT against the f64 FFT divided by N, within
/// `log2(N)·(√2/2 + M·(1 + √2/2)/2^16)` (fft module docs), M the largest
/// input modulus.
#[test]
fn q15_fft_within_bound_of_f64() {
    for n in [2usize, 16, 64, 256, 1024, 4096] {
        for (what, sig) in q15_signals(n) {
            let xq = to_q15(&sig);
            let x = to_c64(&xq);
            let m = max_abs(&x);
            let exact: Vec<C64> = fft::fft_f64(&x)
                .into_iter()
                .map(|z| z.scale(1.0 / n as f64))
                .collect();
            let bound = fft::q15_error_bound(n, m);
            assert_within(&fft::fft_q15(&xq), &exact, bound, what);
        }
    }
}

/// Q15 inverse FFT against the f64 inverse FFT on the same Q15 spectrum
/// (the Q15 forward output), within the same bound.
#[test]
fn q15_ifft_within_bound_of_f64() {
    for n in [8usize, 128, 4096] {
        for (what, sig) in q15_signals(n) {
            let spec = fft::fft_q15(&to_q15(&sig));
            let s = to_c64(&spec);
            let bound = fft::q15_error_bound(n, max_abs(&s));
            assert_within(&fft::ifft_q15(&spec), &fft::ifft_f64(&s), bound, what);
        }
    }
}

/// Length 1 is the identity in both versions.
#[test]
fn length_one_is_identity() {
    let q = [Cq15 { re: -5, im: 9 }];
    assert_eq!(fft::fft_q15(&q), q.to_vec());
    assert_eq!(fft::ifft_q15(&q), q.to_vec());
    let f = [C64::new(1.5, -2.0)];
    assert_eq!(fft::fft_f64(&f), f.to_vec());
}

/// Inputs for the bit-exact check: full-scale random (both parts over the
/// whole `i16` range, so outputs saturate), sparse odd values (b = 0 with
/// odd a hits the rounding tie of a·2^15 + b·w + 2^15 at every W^0
/// butterfly) and small values in −3..=3 (b = ±1 hits the value just below a
/// tie).
fn exact_inputs(n: usize, seed: u32) -> Vec<(&'static str, Vec<Cq15>)> {
    let mut g = Lcg(seed);
    let full = (0..n)
        .map(|_| Cq15 {
            re: g.next_i16(),
            im: g.next_i16(),
        })
        .collect();
    let sparse = (0..n)
        .map(|i| {
            let v = g.next_i16() | 1;
            if i % 3 == 0 {
                Cq15 { re: v, im: 0 }
            } else {
                Cq15::default()
            }
        })
        .collect();
    let small = (0..n)
        .map(|_| Cq15 {
            re: (g.next_i16() >> 13).clamp(-3, 3),
            im: (g.next_i16() >> 13).clamp(-3, 3),
        })
        .collect();
    vec![
        ("full scale", full),
        ("sparse odd", sparse),
        ("small", small),
    ]
}

/// Q15 forward and inverse FFT equal the reference bit for bit, at every
/// length 2..=4096.
#[test]
fn q15_bit_exact_vs_reference() {
    for k in 1..=fft::MAX_LOG2 {
        let n = 1usize << k;
        for (what, x) in exact_inputs(n, 500 + k) {
            assert_eq!(fft::fft_q15(&x), fft_q15_ref(&x, false), "{what} N = {n}");
            assert_eq!(fft::ifft_q15(&x), fft_q15_ref(&x, true), "{what} N = {n}");
        }
    }
}

/// A saturating length-8 vector (moduli up to 46341): bin 3 saturates its
/// imaginary part to 32767 and has real part 2400, in both the kernel and the
/// reference.
#[test]
fn q15_saturating_vector() {
    let x = to_q15(&[
        (32767, 32767),
        (32767, -32768),
        (32767, 32767),
        (-32768, 32767),
        (-32768, -32768),
        (32767, 32767),
        (-32768, 32767),
        (32767, -32768),
    ]);
    let y = fft::fft_q15(&x);
    assert_eq!(y, fft_q15_ref(&x, false));
    assert_eq!(
        y[3],
        Cq15 {
            re: 2400,
            im: 32767
        }
    );
}

/// No rounding bias: over 8 random length-4096 transforms (inputs of modulus
/// at most 32767), the mean of the Q15 error against the f64 FFT divided by
/// N is below 0.05 units of 2^−15 in the real and the imaginary part. (A
/// floor instead of round-half-up would give about −1.)
#[test]
fn q15_rounding_is_unbiased() {
    let n = 4096;
    let (mut sum_re, mut sum_im, mut count) = (0.0, 0.0, 0.0);
    for seed in 0..8 {
        let (_, sig) = q15_signals(n).swap_remove(3);
        let mut g = Lcg(seed);
        let xq: Vec<Cq15> = sig
            .iter()
            .map(|&(re, im)| Cq15 {
                re: re ^ (g.next_i16() & 0xff),
                im: im ^ (g.next_i16() & 0xff),
            })
            .collect();
        let exact = fft::fft_f64(&to_c64(&xq));
        for (q, e) in fft::fft_q15(&xq).iter().zip(&exact) {
            sum_re += f64::from(q.re) - e.re / n as f64;
            sum_im += f64::from(q.im) - e.im / n as f64;
            count += 1.0;
        }
    }
    assert!((sum_re / count).abs() < 0.05, "re bias {}", sum_re / count);
    assert!((sum_im / count).abs() < 0.05, "im bias {}", sum_im / count);
}
