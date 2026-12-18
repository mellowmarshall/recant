//! Cross-correlation checks: the direct form against a pairwise `i128`
//! accumulation and a hand-worked case, the FFT form against the direct form
//! within a bound derived from the `fft` module bound, and the leak-detection
//! case (a delayed copy finds its delay, positive and negative).
//!
//! The FFT-form bound, in units of the result (r / (N²·2^s)). With
//! E_x = `fft::q15_error_bound(N, max|x|)` (and E_y alike) the forward
//! transforms satisfy |Xq − X/N| ≤ E_x, |Yq − Y/N| ≤ E_y. Per bin, the
//! cross spectrum then errs by at most
//! e_k = (E_x·(|Y_k/N| + E_y) + E_y·|X_k/N|)/2^s + (√2/2 if s > 0),
//! the last term being its own rounding. The scaled inverse transform passes
//! input errors through without growth (each output is a ½-weighted
//! combination of two values per stage) and adds its own
//! `fft::q15_error_bound(N, M)`, where M bounds the modulus of its actual
//! input: M = max|R_k| + max e_k, with R_k the exact cross spectrum. The
//! total is max_k e_k plus that, provided nothing saturates (asserted).
//!
//! The FFT path is also checked bit for bit against a reimplementation on
//! the independent reference FFT in `common`.
//!
//! Pseudo-random inputs come from the Numerical Recipes LCG
//! s ← 1664525·s + 1013904223 (mod 2^32), sample = top 16 bits as `i16`.

use crate::common;

use common::fft_q15_ref;
use recant_workloads::fft::{self, C64, Cq15};
use recant_workloads::xcorr::{self, Correlation};

struct Lcg(u32);

impl Lcg {
    fn next_i16(&mut self) -> i16 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 16) as u16 as i16
    }
}

/// The correlation accumulated pair by pair: x[i]·y[j] adds to lag i − j.
fn pairwise(x: &[i16], y: &[i16]) -> Correlation<i64> {
    let first = -(y.len() as isize - 1);
    let mut v = vec![0i128; x.len() + y.len() - 1];
    for (i, &a) in x.iter().enumerate() {
        for (j, &b) in y.iter().enumerate() {
            v[(i as isize - j as isize - first) as usize] += i128::from(a) * i128::from(b);
        }
    }
    Correlation {
        first_lag: first,
        values: v
            .into_iter()
            .map(|t| i64::try_from(t).expect("fits"))
            .collect(),
    }
}

/// A leak-detection pair: y is broadband noise; x is y delayed by `delay`
/// samples, scaled by 0.6, plus independent noise of a tenth the level.
fn delayed_pair(len: usize, delay: isize, seed: u32) -> (Vec<i16>, Vec<i16>) {
    let pad = delay.unsigned_abs();
    let mut g = Lcg(seed);
    let src: Vec<i16> = (0..len + 2 * pad).map(|_| g.next_i16() / 2).collect();
    let y: Vec<i16> = src[pad..pad + len].to_vec();
    let x: Vec<i16> = (0..len)
        .map(|n| {
            let v = 0.6 * f64::from(src[(pad as isize + n as isize - delay) as usize])
                + f64::from(g.next_i16() / 20);
            v.round() as i16
        })
        .collect();
    (x, y)
}

/// Hand-worked from the definition: x = (1, 2, 3), y = (1, 1) gives
/// r[−1] = x0·y1 = 1, r[0] = x0·y0 + x1·y1 = 3, r[1] = x1·y0 + x2·y1 = 5,
/// r[2] = x2·y0 = 3.
#[test]
fn direct_hand_worked() {
    let r = xcorr::direct(&[1, 2, 3], &[1, 1]);
    assert_eq!(r.first_lag, -1);
    assert_eq!(r.values, vec![1, 3, 5, 3]);
    assert_eq!(r.peak_lag(), 1);
}

/// The direct form equals the pairwise accumulation, for unequal lengths and
/// full-scale extremes.
#[test]
fn direct_matches_pairwise() {
    let mut g = Lcg(1);
    let a: Vec<i16> = (0..123).map(|_| g.next_i16()).collect();
    let b: Vec<i16> = (0..57).map(|_| g.next_i16()).collect();
    let lo = vec![-32768i16; 40];
    for (x, y) in [(&a, &b), (&b, &a), (&lo, &lo), (&a, &lo)] {
        assert_eq!(xcorr::direct(x, y), pairwise(x, y));
    }
}

/// The smallest cross-spectrum shift for which the exact cross spectrum,
/// plus its error bound, stays inside the `i16` range; returns the shift and
/// the result bound of the file docs.
fn shift_and_bound(x: &[i16], y: &[i16]) -> (u32, f64) {
    let n = xcorr::fft_len(x.len(), y.len());
    let spec = |v: &[i16]| -> Vec<C64> {
        let mut c = vec![C64::default(); n];
        for (d, &s) in c.iter_mut().zip(v) {
            d.re = f64::from(s);
        }
        fft::fft_f64(&c)
            .into_iter()
            .map(|z| z.scale(1.0 / n as f64))
            .collect()
    };
    let (xs, ys) = (spec(x), spec(y));
    let peak = |v: &[i16]| v.iter().map(|s| f64::from(*s).abs()).fold(0.0, f64::max);
    let (ex, ey) = (
        fft::q15_error_bound(n, peak(x)),
        fft::q15_error_bound(n, peak(y)),
    );
    for s in 0..40u32 {
        let scale = 2f64.powi(s as i32);
        let rounding = if s > 0 {
            core::f64::consts::FRAC_1_SQRT_2
        } else {
            0.0
        };
        let mut max_r: f64 = 0.0;
        let mut max_e: f64 = 0.0;
        for (a, b) in xs.iter().zip(&ys) {
            let r = (*a * b.conj()).scale(1.0 / scale);
            let e = (ex * (b.abs() + ey) + ey * a.abs()) / scale + rounding;
            max_r = max_r.max(r.abs());
            max_e = max_e.max(e);
        }
        if max_r + max_e < 32767.0 {
            return (s, max_e + fft::q15_error_bound(n, max_r + max_e));
        }
    }
    panic!("no shift fits");
}

/// The FFT form against the direct form scaled by 1/(N²·2^s), within the
/// bound of the file docs, for leak-detection pairs and unequal lengths.
#[test]
fn fft_form_within_bound_of_direct() {
    let mut g = Lcg(77);
    let short: Vec<i16> = (0..90).map(|_| g.next_i16()).collect();
    let long: Vec<i16> = (0..700).map(|_| g.next_i16() / 3).collect();
    let mut pairs = vec![(long.clone(), short.clone()), (short, long)];
    for (len, delay) in [(300usize, 37isize), (300, -23), (1000, 400), (64, 0)] {
        pairs.push(delayed_pair(len, delay, 5 + len as u32));
    }
    for (x, y) in pairs {
        let (s, bound) = shift_and_bound(&x, &y);
        let n = xcorr::fft_len(x.len(), y.len()) as f64;
        let scale = n * n * 2f64.powi(s as i32);
        let exact = xcorr::direct(&x, &y);
        let fast = xcorr::via_fft(&x, &y, s);
        assert_eq!(fast.first_lag, exact.first_lag);
        assert_eq!(fast.values.len(), exact.values.len());
        for (&q, &r) in fast.values.iter().zip(&exact.values) {
            let err = (f64::from(q) - r as f64 / scale).abs();
            assert!(
                err <= bound,
                "Nx {} Ny {} s {s}: {err} > {bound}",
                x.len(),
                y.len()
            );
        }
    }
}

/// Leak detection: x is y delayed by D (attenuated, with independent noise);
/// the peak of both the direct and the FFT correlation is at lag D, for
/// positive, negative and zero delays.
#[test]
fn delayed_copy_finds_lag() {
    for (len, delay) in [
        (256usize, 0isize),
        (256, 17),
        (256, -17),
        (500, 123),
        (500, -250),
        (1000, 3),
        (1000, -999 / 2),
    ] {
        let (x, y) = delayed_pair(len, delay, 900 + len as u32);
        assert_eq!(
            xcorr::direct(&x, &y).peak_lag(),
            delay,
            "direct D = {delay}"
        );
        let (s, _) = shift_and_bound(&x, &y);
        assert_eq!(
            xcorr::via_fft(&x, &y, s).peak_lag(),
            delay,
            "fft D = {delay}"
        );
    }
}

/// On a tie, the smallest lag wins.
#[test]
fn peak_tie_takes_smallest_lag() {
    let r = Correlation {
        first_lag: -2,
        values: vec![1i64, 7, 3, 7],
    };
    assert_eq!(r.peak_lag(), -1);
}

/// The FFT path rebuilt from the module docs on the reference FFT: zero-pad
/// to N, forward transforms, cross spectrum Xq·conj(Yq) rounded with exact
/// floor division ⌊(v + 2^(s−1)) / 2^s⌋ and saturated, inverse transform;
/// negative lags read from the top of the circular result, the others from
/// the bottom.
fn via_reference(x: &[i16], y: &[i16], s: u32) -> Correlation<i16> {
    let n = xcorr::fft_len(x.len(), y.len());
    let pad = |v: &[i16]| -> Vec<Cq15> {
        (0..n)
            .map(|i| Cq15 {
                re: v.get(i).copied().unwrap_or(0),
                im: 0,
            })
            .collect()
    };
    let (xs, ys) = (fft_q15_ref(&pad(x), false), fft_q15_ref(&pad(y), false));
    let round = |v: i64| -> i16 {
        let r = if s == 0 {
            v
        } else {
            (v + (1i64 << (s - 1))).div_euclid(1i64 << s)
        };
        r.clamp(i16::MIN.into(), i16::MAX.into()) as i16
    };
    let cross: Vec<Cq15> = xs
        .iter()
        .zip(&ys)
        .map(|(a, b)| {
            let (ar, ai, br, bi) = (
                i64::from(a.re),
                i64::from(a.im),
                i64::from(b.re),
                i64::from(b.im),
            );
            Cq15 {
                re: round(ar * br + ai * bi),
                im: round(ai * br - ar * bi),
            }
        })
        .collect();
    let circ = fft_q15_ref(&cross, true);
    let mut values: Vec<i16> = (n + 1 - y.len()..n).map(|i| circ[i].re).collect();
    values.extend((0..x.len()).map(|i| circ[i].re));
    Correlation {
        first_lag: -(y.len() as isize - 1),
        values,
    }
}

/// The FFT path equals the reference rebuild bit for bit, for several
/// shifts (s = 0 and 2 saturate the cross spectrum; the fitted shift does
/// not), unequal lengths and leak-detection pairs.
#[test]
fn fft_form_bit_exact_vs_reference() {
    let mut g = Lcg(31);
    let a: Vec<i16> = (0..200).map(|_| g.next_i16()).collect();
    let b: Vec<i16> = (0..77).map(|_| g.next_i16() / 5).collect();
    let mut pairs = vec![(a.clone(), b.clone()), (b, a)];
    pairs.push(delayed_pair(300, -41, 8));
    pairs.push(delayed_pair(1000, 250, 9));
    for (x, y) in pairs {
        let (fit, _) = shift_and_bound(&x, &y);
        for s in [0, 2, fit, fit + 3, 15] {
            assert_eq!(
                xcorr::via_fft(&x, &y, s),
                via_reference(&x, &y, s),
                "Nx {} Ny {} s {s}",
                x.len(),
                y.len()
            );
        }
    }
}

/// Inputs needing more than 4096 points are refused with a clear message.
#[test]
#[should_panic(expected = "supports at most 4096")]
fn fft_form_refuses_too_long() {
    xcorr::via_fft(&[1; 3000], &[1; 1200], 0);
}

/// Asymmetric and single-sample lengths match the exact definition at every lag.
#[test]
fn direct_asymmetric_lengths_match_definition() {
    let mut g = Lcg(77);
    for (nx, ny) in [(1, 1), (1, 17), (17, 1), (64, 512), (512, 64)] {
        let x: Vec<i16> = (0..nx).map(|_| g.next_i16()).collect();
        let y: Vec<i16> = (0..ny).map(|_| g.next_i16()).collect();
        let got = xcorr::direct(&x, &y);
        let first_lag = -(ny as isize - 1);
        assert_eq!(got.first_lag, first_lag);
        let want: Vec<i64> = (first_lag..nx as isize)
            .map(|l| {
                (0..ny as isize)
                    .filter(|&n| (0..nx as isize).contains(&(n + l)))
                    .map(|n| i64::from(x[(n + l) as usize]) * i64::from(y[n as usize]))
                    .sum()
            })
            .collect();
        assert_eq!(got.values, want, "Nx={nx} Ny={ny}");
    }
}

/// `direct_into` matches `direct`, leaves unwritten tail elements untouched,
/// does nothing on empty inputs, and accumulates sums wider than 32 bits.
#[test]
fn direct_into_matches_direct_preserves_tail_and_handles_wide_i64() {
    let mut g = Lcg(91);
    let x: Vec<i16> = (0..32).map(|_| g.next_i16()).collect();
    let y: Vec<i16> = (0..16).map(|_| g.next_i16()).collect();
    let want = xcorr::direct(&x, &y).values;

    let mut full = [0x55AA_55AA_55AA_55AAu64 as i64; 60];
    xcorr::direct_into(&x, &y, &mut full);
    assert_eq!(&full[..47], &want[..]);
    assert!(
        full[47..]
            .iter()
            .all(|&v| v == 0x55AA_55AA_55AA_55AAu64 as i64)
    );

    let mut short = [-123456789i64; 20];
    xcorr::direct_into(&x, &y, &mut short[..11]);
    assert_eq!(&short[..11], &want[..11]);
    assert!(short[11..].iter().all(|&v| v == -123456789));

    let mut untouched = [99i64; 8];
    xcorr::direct_into(&[], &y, &mut untouched);
    xcorr::direct_into(&x, &[], &mut untouched);
    assert!(untouched.iter().all(|&v| v == 99));

    let lo = [i16::MIN; 32];
    let hi = [i16::MAX; 16];
    let mut pos = [0i64; 47];
    xcorr::direct_into(&lo, &lo[..16], &mut pos);
    assert_eq!(pos[15], 16i64 * 32768 * 32768);
    assert!(pos[15] > i64::from(u32::MAX));
    let mut neg = [0i64; 47];
    xcorr::direct_into(&lo, &hi, &mut neg);
    assert_eq!(neg[15], 16i64 * -32768 * 32767);
    assert!(neg[15] < i64::from(i32::MIN));
}
