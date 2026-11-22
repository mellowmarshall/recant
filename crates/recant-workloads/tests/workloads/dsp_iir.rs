//! Q14 biquad checks: closed-form impulse responses (one pole: a^n; a
//! complex pole pair r·e^(±iθ): r^n·sin((n+1)θ)/sin θ), and the Q14 cascade
//! against the f64 cascade on the same coefficients within a derived bound.
//!
//! The bound. Each section's one rounding adds an error e[n] with
//! |e| ≤ ½ to its output, which then feeds back through 1/A(z) of that
//! section and passes through every later section H_j(z). The f64 cascade
//! with the exactly equal coefficients has no rounding, so
//! |y_q[n] − y_f[n]| ≤ Σ_i ½·‖h_i‖₁ with h_i the impulse response of
//! (1/A_i)·Π_{j>i} H_j (Young's inequality), as long as nothing saturates.
//! The norms are summed over a response long enough that its tail is below
//! 10^−12.
//!
//! The Q14 cascade is also checked bit for bit against an `i128` reference
//! written from the module-doc formula, on saturating sections and on inputs
//! at and next to the rounding tie.
//!
//! Pseudo-random inputs come from the Numerical Recipes LCG
//! s ← 1664525·s + 1013904223 (mod 2^32), sample = top 16 bits as `i16`.

use core::f64::consts::PI;
use recant_workloads::iir::{self, Biquad64, BiquadQ14};

struct Lcg(u32);

impl Lcg {
    fn next_i16(&mut self) -> i16 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 16) as u16 as i16
    }
}

fn impulse(amplitude: i16, len: usize) -> Vec<i16> {
    let mut x = vec![0; len];
    x[0] = amplitude;
    x
}

/// One pole at a = 0.75 (exact in Q14): b0 = 1, a1 = −0.75. The impulse
/// response of amplitude A is A·a^n. f64: to 1e-12 relative. Q14: within
/// ½·Σ|a|^n = ½/(1 − a) = 2.
#[test]
fn one_pole_impulse_is_geometric() {
    let a = 0.75;
    let s = BiquadQ14 {
        b: [16384, 0, 0],
        a1: -12288,
        a2: 0,
    };
    assert_eq!(s.to_f64().a1, -a);
    let amp = 30000i16;
    let x = impulse(amp, 200);
    let xf: Vec<f64> = x.iter().map(|&v| f64::from(v)).collect();
    let yf = iir::filter_f64(&[s.to_f64()], &xf);
    let yq = iir::filter_q14(&[s], &x);
    for n in 0..x.len() {
        let exact = f64::from(amp) * a.powi(n as i32);
        assert!(
            (yf[n] - exact).abs() <= 1e-12 * f64::from(amp),
            "f64 n = {n}"
        );
        assert!((f64::from(yq[n]) - exact).abs() <= 2.0, "q14 n = {n}");
    }
}

/// A complex pole pair r·e^(±iθ) (r = 0.95, θ = π/7, rounded to Q14) with
/// b0 = 1: h[n] = r^n·sin((n+1)θ)/sin θ, where r and θ are recovered from
/// the Q14 coefficients (r² = a2, 2r·cos θ = −a1). f64: to 1e-9 of the
/// peak. Q14 with amplitude A: within ½·Σ|h[n]|.
#[test]
fn resonator_impulse_is_damped_sine() {
    let (r0, t0) = (0.95f64, PI / 7.0);
    let s = BiquadQ14::from_f64(&Biquad64 {
        b: [1.0, 0.0, 0.0],
        a1: -2.0 * r0 * t0.cos(),
        a2: r0 * r0,
    });
    let c = s.to_f64();
    let r = c.a2.sqrt();
    let theta = (-c.a1 / (2.0 * r)).acos();
    let h = |n: usize| r.powi(n as i32) * ((n + 1) as f64 * theta).sin() / theta.sin();

    let len = 1500;
    let l1: f64 = (0..len).map(|n| h(n).abs()).sum();
    let tail = r.powi(len as i32) / (theta.sin() * (1.0 - r));
    assert!(tail < 1e-12);
    let peak = (0..len).map(|n| h(n).abs()).fold(0.0, f64::max);

    let amp = 12000i16;
    assert!(f64::from(amp) * peak < 32000.0, "no saturation");
    let x = impulse(amp, len);
    let xf: Vec<f64> = x.iter().map(|&v| f64::from(v)).collect();
    let yf = iir::filter_f64(&[c], &xf);
    let yq = iir::filter_q14(&[s], &x);
    let bound = 0.5 * (l1 + tail);
    for n in 0..len {
        let exact = f64::from(amp) * h(n);
        assert!(
            (yf[n] - exact).abs() <= 1e-9 * f64::from(amp) * peak,
            "f64 n = {n}"
        );
        assert!(
            (f64::from(yq[n]) - exact).abs() <= bound,
            "q14 n = {n}: bound {bound}"
        );
    }
}

/// A low-pass section with poles r·e^(±iθ), zeros at z = −1 and unit DC gain.
fn lowpass_section(r: f64, theta: f64) -> Biquad64 {
    let a1 = -2.0 * r * theta.cos();
    let a2 = r * r;
    let g = (1.0 + a1 + a2) / 4.0;
    Biquad64 {
        b: [g, 2.0 * g, g],
        a1,
        a2,
    }
}

/// The ‖·‖₁ bound of the file docs for a Q14 cascade, from f64 impulse
/// responses of length `len` (tail checked below 10^−12).
fn cascade_bound(sections: &[Biquad64], len: usize) -> f64 {
    let mut unit = vec![0.0; len];
    unit[0] = 1.0;
    (0..sections.len())
        .map(|i| {
            let mut path = vec![Biquad64 {
                b: [1.0, 0.0, 0.0],
                ..sections[i]
            }];
            path.extend_from_slice(&sections[i + 1..]);
            let h = iir::filter_f64(&path, &unit);
            assert!(h[len - 50..].iter().all(|v| v.abs() < 1e-12), "tail");
            0.5 * h.iter().map(|v| v.abs()).sum::<f64>()
        })
        .sum()
}

/// A two-section Q14 low-pass cascade against the f64 cascade with the same
/// (exact Q14) coefficients, within the ‖·‖₁ bound, on LCG noise, a
/// step to 20000 and a chirp.
#[test]
fn q14_cascade_within_bound_of_f64() {
    let q: Vec<BiquadQ14> = [lowpass_section(0.9, 0.3), lowpass_section(0.8, 0.6)]
        .iter()
        .map(BiquadQ14::from_f64)
        .collect();
    let exact: Vec<Biquad64> = q.iter().map(BiquadQ14::to_f64).collect();
    let bound = cascade_bound(&exact, 4000);
    assert!(bound < 50.0, "bound {bound}");

    let mut g = Lcg(4242);
    let noise: Vec<i16> = (0..2000).map(|_| g.next_i16() / 4).collect();
    let step: Vec<i16> = (0..600).map(|i| if i < 20 { 0 } else { 20000 }).collect();
    let chirp: Vec<i16> = (0..2000)
        .map(|i| {
            let t = i as f64;
            (15000.0 * (PI * t * t / 4000.0).sin()).round() as i16
        })
        .collect();
    for (what, x) in [("noise", noise), ("step", step), ("chirp", chirp)] {
        let xf: Vec<f64> = x.iter().map(|&v| f64::from(v)).collect();
        let yf = iir::filter_f64(&exact, &xf);
        let yq = iir::filter_q14(&q, &x);
        for n in 0..x.len() {
            assert!(yf[n].abs() < 32000.0, "{what}: no saturation");
            let err = (f64::from(yq[n]) - yf[n]).abs();
            assert!(err <= bound, "{what} n = {n}: {err} > {bound}");
        }
    }
}

/// The Q14 conversion rule: round(c·2^14) half away from zero, saturated.
#[test]
fn q14_conversion_rule() {
    assert_eq!(iir::to_q14(1.0), 16384);
    assert_eq!(iir::to_q14(-1.9), -31130);
    assert_eq!(iir::to_q14(2.5), 32767);
    assert_eq!(iir::to_q14(-2.0), -32768);
    assert_eq!(iir::to_q14(0.5 / 16384.0), 1);
    assert_eq!(iir::to_q14(-0.5 / 16384.0), -1);
}

/// The module-doc formula, one whole section at a time: acc in `i128`,
/// y = clamp(⌊(acc + 2^13) / 2^14⌋), and the clamped y fed back.
fn reference_q14(sections: &[BiquadQ14], x: &[i16]) -> Vec<i16> {
    let mut v: Vec<i128> = x.iter().map(|&s| i128::from(s)).collect();
    for s in sections {
        let [b0, b1, b2] = s.b.map(i128::from);
        let (a1, a2) = (i128::from(s.a1), i128::from(s.a2));
        let (mut x1, mut x2, mut y1, mut y2) = (0i128, 0i128, 0i128, 0i128);
        for xn in v.iter_mut() {
            let acc = b0 * *xn + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
            let y = (acc + 8192).div_euclid(16384).clamp(-32768, 32767);
            (x2, x1, y2, y1) = (x1, *xn, y1, y);
            *xn = y;
        }
    }
    v.into_iter().map(|t| t as i16).collect()
}

/// Bit for bit against the reference: an aggressive resonant section
/// (a1 = −30000, a2 = 15000 in Q14) that saturates and whose feedback then
/// holds the clamped value; that section cascaded with a low-pass; random
/// coefficient sections; and a pass-through section (b0 = 1 in Q14 units,
/// so acc = x) fed values at, just below and just above the tie
/// acc ≡ 2^13 (mod 2^14), of both signs.
#[test]
fn q14_bit_exact_vs_reference() {
    let hot = BiquadQ14 {
        b: [16384, -20000, 9000],
        a1: -30000,
        a2: 15000,
    };
    let low = BiquadQ14::from_f64(&lowpass_section(0.9, 0.3));
    let mut g = Lcg(777);
    let random: Vec<BiquadQ14> = (0..3)
        .map(|_| BiquadQ14 {
            b: [g.next_i16(), g.next_i16(), g.next_i16()],
            a1: g.next_i16() / 2,
            a2: g.next_i16() / 4,
        })
        .collect();
    let noise: Vec<i16> = (0..800).map(|_| g.next_i16()).collect();
    let mut step = vec![0i16; 10];
    step.extend(vec![30000i16; 300]);
    step.extend(vec![-32768i16; 300]);
    let ties: Vec<i16> = [-2i32, -1, 0, 1]
        .iter()
        .flat_map(|m| [8191, 8192, 8193].map(|t| (m * 16384 + t) as i16))
        .chain([-8191, -8192, -8193])
        .collect();
    let pass = BiquadQ14 {
        b: [1, 0, 0],
        a1: 0,
        a2: 0,
    };
    let cases: Vec<(&str, Vec<BiquadQ14>, &[i16])> = vec![
        ("hot noise", vec![hot], &noise),
        ("hot step", vec![hot], &step),
        ("hot+low", vec![hot, low], &noise),
        ("random", random.clone(), &noise),
        ("random step", random, &step),
        ("ties", vec![pass], &ties),
        ("ties through hot", vec![pass, hot], &ties),
    ];
    for (what, secs, x) in cases {
        let y = iir::filter_q14(&secs, x);
        assert_eq!(y, reference_q14(&secs, x), "{what}");
    }
    let y = iir::filter_q14(&[hot], &step);
    assert!(y.contains(&i16::MAX) && y.contains(&i16::MIN));
    let t = iir::filter_q14(&[pass], &ties);
    assert_eq!(&t[..6], &[-2, -1, -1, -1, 0, 0]);
}
