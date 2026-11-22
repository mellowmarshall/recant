//! Wavelet checks: the D4 filter against the published coefficients
//! (Daubechies, *Ten Lectures on Wavelets*, Table 6.1, normalized to
//! Σh = √2), orthonormality and two vanishing moments; f64 analysis then
//! synthesis reconstructs; a ramp has zero D4 detail away from the periodic
//! boundary; the integer lifting forms reconstruct exactly, including at the
//! input extremes; and the integer D4 lifting matches the f64 filter bank
//! within the error of its rounding.
//!
//! Pseudo-random inputs come from the Numerical Recipes LCG
//! s ← 1664525·s + 1013904223 (mod 2^32), sample = top 16 bits as `i16`.

use recant_workloads::wavelet as w;

struct Lcg(u32);

impl Lcg {
    fn next_i16(&mut self) -> i16 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 16) as u16 as i16
    }
}

const S3: f64 = 1.732_050_807_568_877_2;

/// h0..h3 equal the published values; Σh = √2, Σh² = 1, Σ h[k]·h[k+2] = 0;
/// g has Σg = Σ k·g = 0 but Σ k²·g ≠ 0 (exactly two vanishing moments); h
/// and g are orthogonal, also at shift 2.
#[test]
fn d4_coefficients_published_and_orthonormal() {
    let published = [
        0.482_962_913_144_534_1,
        0.836_516_303_737_807_9,
        0.224_143_868_042_013_4,
        -0.129_409_522_551_260_4,
    ];
    let h = w::d4_lowpass();
    let g = w::d4_highpass();
    for k in 0..4 {
        assert!((h[k] - published[k]).abs() < 1e-15, "h{k}");
    }
    let tol = 1e-15;
    assert!((h.iter().sum::<f64>() - 2f64.sqrt()).abs() < tol);
    assert!((h.iter().map(|v| v * v).sum::<f64>() - 1.0).abs() < tol);
    assert!((h[0] * h[2] + h[1] * h[3]).abs() < tol);
    assert!(g.iter().sum::<f64>().abs() < tol);
    let moment = |p: i32| -> f64 { (0..4).map(|k| f64::from(k).powi(p) * g[k as usize]).sum() };
    assert!(moment(1).abs() < tol);
    assert!(moment(2).abs() > 0.1);
    assert!((0..4).map(|k| h[k] * g[k]).sum::<f64>().abs() < tol);
    assert!((h[0] * g[2] + h[1] * g[3]).abs() < tol);
    assert!((g[0] * h[2] + g[1] * h[3]).abs() < tol);
}

/// The integer lifting constants follow their rule round(c·2^16).
#[test]
fn lifting_constants_rule() {
    let q16 = |c: f64| (c * 65536.0).round() as i64;
    assert_eq!(w::K3, q16(S3));
    assert_eq!(w::KA, q16(S3 / 4.0));
    assert_eq!(w::KB, q16((S3 - 2.0) / 4.0));
}

fn lcg_f64(n: usize, seed: u32) -> Vec<f64> {
    let mut g = Lcg(seed);
    (0..n).map(|_| f64::from(g.next_i16())).collect()
}

fn max_abs(v: &[f64]) -> f64 {
    v.iter().map(|x| x.abs()).fold(0.0, f64::max)
}

/// A one-level f64 analysis: signal → (approximation, detail).
type Analysis = fn(&[f64]) -> (Vec<f64>, Vec<f64>);
/// A one-level f64 synthesis: (approximation, detail) → signal.
type Synthesis = fn(&[f64], &[f64]) -> Vec<f64>;

/// f64 Haar and D4 analysis then synthesis give back the input to 1e-12 of
/// its scale, and preserve energy (orthonormal) to 1e-12 relative.
#[test]
fn f64_reconstructs() {
    for n in [4usize, 6, 8, 64, 250, 1024] {
        let x = lcg_f64(n, n as u32);
        let scale = max_abs(&x);
        let energy: f64 = x.iter().map(|v| v * v).sum();
        let forms: [(&str, Analysis, Synthesis); 2] = [
            ("haar", w::haar_forward_f64, w::haar_inverse_f64),
            ("d4", w::d4_forward_f64, w::d4_inverse_f64),
        ];
        for (what, fwd, inv) in forms {
            let (a, d) = fwd(&x);
            let y = inv(&a, &d);
            let err = x
                .iter()
                .zip(&y)
                .map(|(p, q)| (p - q).abs())
                .fold(0.0, f64::max);
            assert!(err <= 1e-12 * scale, "{what} N = {n}: {err}");
            let e2: f64 = a.iter().chain(&d).map(|v| v * v).sum();
            assert!((e2 - energy).abs() <= 1e-12 * energy, "{what} N = {n}");
        }
    }
}

/// D4 detail of a ramp is zero at every n whose window 2n..2n+3 does not
/// wrap (n ≤ N/2 − 2), and not at the wrapping one; a constant has zero
/// detail everywhere; a parabola does not (only two vanishing moments).
/// Haar detail of a ramp c·m + b is −c/√2 everywhere (closed form).
#[test]
fn f64_vanishing_moments() {
    let n = 256;
    let ramp: Vec<f64> = (0..n).map(|m| 3.0 * m as f64 - 100.0).collect();
    let (_, d) = w::d4_forward_f64(&ramp);
    assert!(d[..n / 2 - 1].iter().all(|v| v.abs() < 1e-9));
    assert!(d[n / 2 - 1].abs() > 1.0);
    let (_, d) = w::d4_forward_f64(&vec![42.0; n]);
    assert!(d.iter().all(|v| v.abs() < 1e-12));
    let parabola: Vec<f64> = (0..n).map(|m| (m * m) as f64).collect();
    let (_, d) = w::d4_forward_f64(&parabola);
    assert!(d[..n / 2 - 1].iter().all(|v| v.abs() > 0.1));
    let (_, d) = w::haar_forward_f64(&ramp);
    let expect = -3.0 * core::f64::consts::FRAC_1_SQRT_2;
    assert!(d.iter().all(|v| (v - expect).abs() < 1e-12));
}

/// The integer test signals: LCG sequences of several lengths, the `i16`
/// extremes (constant and alternating), impulses, and the full accepted
/// range ±2^24.
fn int_signals() -> Vec<Vec<i32>> {
    let mut g = Lcg(12345);
    let mut out: Vec<Vec<i32>> = [4usize, 6, 16, 100, 512, 1024]
        .iter()
        .map(|&n| (0..n).map(|_| i32::from(g.next_i16())).collect())
        .collect();
    out.push(vec![32767; 64]);
    out.push(vec![-32768; 64]);
    out.push(
        (0..64)
            .map(|i| if i % 2 == 0 { 32767 } else { -32768 })
            .collect(),
    );
    out.push(
        (0..64)
            .map(|i| if i % 2 == 0 { -32768 } else { 32767 })
            .collect(),
    );
    out.push(
        (0..64)
            .map(|i| if i % 3 == 0 { -32768 } else { 32767 })
            .collect(),
    );
    let mut imp = vec![0; 32];
    imp[7] = -32768;
    out.push(imp);
    let max = w::MAX_INT_INPUT;
    out.push(
        (0..64)
            .map(|i| if i % 2 == 0 { max } else { -max })
            .collect(),
    );
    out.push(
        (0..256)
            .map(|_| (i32::from(g.next_i16()) << 9) | (i32::from(g.next_i16()) & 0x1ff))
            .collect(),
    );
    out
}

/// Integer Haar and D4 lifting reconstruct every test signal exactly.
#[test]
fn integer_lifting_reconstructs_exactly() {
    for x in int_signals() {
        let (s, d) = w::haar_forward_int(&x);
        assert_eq!(w::haar_inverse_int(&s, &d), x, "haar N = {}", x.len());
        let (s, d) = w::d4_forward_int(&x);
        assert_eq!(w::d4_inverse_int(&s, &d), x, "d4 N = {}", x.len());
    }
}

/// The S-transform from its definition: s = ⌊(a + b)/2⌋, d = a − b.
#[test]
fn integer_haar_definition() {
    for x in int_signals() {
        let (s, d) = w::haar_forward_int(&x);
        for (i, p) in x.chunks(2).enumerate() {
            let (a, b) = (i64::from(p[0]), i64::from(p[1]));
            assert_eq!(i64::from(s[i]), (a + b).div_euclid(2));
            assert_eq!(i64::from(d[i]), a - b);
        }
    }
}

/// The error bounds of the integer D4 lifting against exact (real) lifting,
/// for inputs of magnitude at most m: (error of s2, error of d1).
/// ε1 ≤ ½ + m·|K3/2^16 − √3| (s1: one rounding plus constant error);
/// ε2 ≤ ½ + ½·ε1 + (|KA/2^16 − √3/4| + |KB/2^16 − (√3−2)/4|)·S with
/// S = m(1 + √3) + ε1 (d1: one rounding, ε1 through |√3/4| + |(√3−2)/4| = ½,
/// constant errors); s2 errs by ε1 + ε2.
fn lifting_bounds(m: f64) -> (f64, f64) {
    let q = 65536.0;
    let e1 = 0.5 + m * (w::K3 as f64 / q - S3).abs();
    let s = m * (1.0 + S3) + e1;
    let dk = (w::KA as f64 / q - S3 / 4.0).abs() + (w::KB as f64 / q - (S3 - 2.0) / 4.0).abs();
    let e2 = 0.5 + 0.5 * e1 + dk * s;
    (e1 + e2, e2)
}

/// Integer D4 lifting against the f64 filter bank: a[n] = s2[n]·(√3 − 1)/√2
/// and d[n] = −d1[n + 1]·(√3 + 1)/√2, within the rounding bounds above
/// scaled by those factors (plus 1e-9 of the scale for the f64 oracle).
#[test]
fn integer_d4_matches_filter_bank() {
    let (ka, kd) = ((S3 - 1.0) / 2f64.sqrt(), (S3 + 1.0) / 2f64.sqrt());
    for x in int_signals() {
        let xf: Vec<f64> = x.iter().map(|&v| f64::from(v)).collect();
        let m = max_abs(&xf);
        let (es, ed) = lifting_bounds(m);
        let (a, d) = w::d4_forward_f64(&xf);
        let (s2, d1) = w::d4_forward_int(&x);
        let h = s2.len();
        for i in 0..h {
            let ea = (f64::from(s2[i]) * ka - a[i]).abs();
            assert!(ea <= es * ka + 1e-9 * m, "a N = {} n = {i}: {ea}", x.len());
            let edd = (-f64::from(d1[(i + 1) % h]) * kd - d[i]).abs();
            assert!(
                edd <= ed * kd + 1e-9 * m,
                "d N = {} n = {i}: {edd}",
                x.len()
            );
        }
    }
}

/// Integer D4 detail of a ramp away from the boundary (n ≥ 1; d1[0] uses the
/// wrapped samples): zero when the d1 bound is below 1 (ramp within ±8192),
/// and at most the bound at full scale.
#[test]
fn integer_d4_ramp_detail() {
    for (lo, step) in [(-8192i32, 64i32), (-8000, 1), (-32768, 256), (-32767, 1)] {
        let x: Vec<i32> = (0..256)
            .map(|m| lo + step * m)
            .filter(|v| *v <= 32767)
            .collect();
        let x = &x[..x.len() & !1];
        let m = x.iter().map(|v| f64::from(*v).abs()).fold(0.0, f64::max);
        let (_, e2) = lifting_bounds(m);
        let (_, d1) = w::d4_forward_int(x);
        for (n, &v) in d1.iter().enumerate().skip(1) {
            if e2 < 1.0 {
                assert_eq!(v, 0, "lo {lo} step {step} n = {n}");
            } else {
                assert!(f64::from(v.abs()) <= e2, "lo {lo} step {step} n = {n}");
            }
        }
    }
}

/// The integer D4 lifting from the module-doc formulas in `i128` with exact
/// floor division, P(v) = ⌊(v + 2^15)/2^16⌋; also counts the P arguments
/// that sit exactly on the tie v ≡ 2^15 (mod 2^16).
fn d4_reference(x: &[i32]) -> (Vec<i32>, Vec<i32>, usize) {
    let mut ties = 0;
    let mut p = |v: i128| {
        if v.rem_euclid(1 << 16) == 1 << 15 {
            ties += 1;
        }
        (v + (1 << 15)).div_euclid(1 << 16)
    };
    let h = x.len() / 2;
    let e = |n: usize| i128::from(x[2 * n]);
    let o = |n: usize| i128::from(x[2 * n + 1]);
    let (k3, ka, kb) = (i128::from(w::K3), i128::from(w::KA), i128::from(w::KB));
    let s1: Vec<i128> = (0..h).map(|n| e(n) + p(k3 * o(n))).collect();
    let d1: Vec<i128> = (0..h)
        .map(|n| o(n) - p(ka * s1[n] + kb * s1[(n + h - 1) % h]))
        .collect();
    let s2: Vec<i128> = (0..h).map(|n| s1[n] - d1[(n + 1) % h]).collect();
    let narrow = |v: Vec<i128>| v.into_iter().map(|c| c as i32).collect();
    (narrow(s2), narrow(d1), ties)
}

/// Signals whose lifting hits the P tie. K3 = 8·14189 with 14189 odd, so
/// K3·o ≡ 2^15 (mod 2^16) exactly when o is an odd multiple of 4096. With
/// o = 0, s1 = e, and KA·s1[n] + KB·s1[n−1] = 2·(14189·e[n] − 2195·e[n−1])
/// ≡ 2^15 when exactly one of e[n], e[n−1] is an odd multiple of 16384.
fn tie_signals() -> Vec<Vec<i32>> {
    vec![
        [0, 0, 16384, 0].repeat(8),
        [-16384, 0, 0, 0, 0, 0].repeat(4),
        [0, 4096, 5, -12288, 0, 0, 7, 4096].repeat(4),
        [16384, 4096, 0, -4096, -16384, 12288, 0, 0].repeat(3),
    ]
}

/// Integer D4 lifting equals the reference bit for bit on every test signal,
/// including ones that land on the P tie (asserted to occur).
#[test]
fn integer_d4_bit_exact_vs_reference() {
    let mut tie_total = 0;
    for x in int_signals().into_iter().chain(tie_signals()) {
        let (s2, d1, ties) = d4_reference(&x);
        assert_eq!(
            w::d4_forward_int(&x),
            (s2.clone(), d1.clone()),
            "N = {}",
            x.len()
        );
        assert_eq!(w::d4_inverse_int(&s2, &d1), x);
        tie_total += ties;
    }
    for x in tie_signals() {
        assert!(d4_reference(&x).2 > 0, "no tie in {x:?}");
    }
    assert!(tie_total >= tie_signals().len());
}
