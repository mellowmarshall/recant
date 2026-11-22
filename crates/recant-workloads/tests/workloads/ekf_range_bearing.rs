//! The EKF with the nonlinear range-bearing model of `ekf_nav`:
//!
//! - Q is the exact discretization q·∫₀ᵀ Φ(s)·G·Gᵀ·Φ(s)ᵀ ds of white
//!   acceleration noise (Φ(s) = I + s·A, A the continuous-time
//!   kinematics, G the acceleration input), by Simpson's rule, which is
//!   exact for this quadratic integrand;
//! - the analytic Jacobians match central finite differences
//!   (step 1e−4 m; the bearing difference wrapped) to 1e−6, including
//!   next to the ±π branch cut;
//! - the update equals an independent formulation, the information form
//!   with explicit Gauss–Jordan inverses, P⁺ = (P⁻¹ + Hᵀ·R⁻¹·H)⁻¹,
//!   x⁺ = x + P⁺·Hᵀ·R⁻¹·y, to 1e−10 relative;
//! - the bearing innovation is wrapped: a measurement just across the
//!   branch cut moves the estimate by a fraction of a metre, not by the
//!   2π error;
//! - a Monte Carlo tracking run (50 runs × 200 steps, truth simulated from
//!   the model, pseudo-noise from `gauss`) whose track crosses the branch
//!   cut is consistent: the run-averaged NEES ε̄_k (χ²(200)/50 if the
//!   filter is consistent) lies in its two-sided 95% band [3.26, 4.82]
//!   at ≥ 90% of the steps (95% expected), and the grand mean lies in
//!   [3.8, 4.2] (4 expected). The χ² quantiles are the Wilson–Hilferty
//!   approximation χ²_ν(p) ≈ ν·(1 − 2/(9ν) + z_p·√(2/(9ν)))³, accurate to
//!   about 0.1% at ν = 200.

use crate::gauss;

use core::f64::consts::PI;
use gauss::Gauss;
use recant_workloads::ekf::{Ekf, Model};
use recant_workloads::ekf_nav::{RangeBearingCv, wrap_angle};
use recant_workloads::matrix::Mat;

fn model() -> RangeBearingCv {
    RangeBearingCv {
        dt: 1.0,
        q: 0.01,
        beacon: [0.0, 0.0],
        sigma_range: 1.0,
        sigma_bearing: 0.01,
    }
}

#[test]
fn jacobians_match_central_differences() {
    let m = RangeBearingCv {
        beacon: [3.0, -2.0],
        ..model()
    };
    let states = [
        [120.0, 40.0, 1.0, -2.0],
        [-80.0, 0.001, 0.5, 0.5],
        [-80.0, -0.001, 0.5, 0.5],
        [3.5, -1.0, 0.0, 0.0],
        [-20.0, 300.0, -3.0, 1.0],
    ];
    let e = 1e-4;
    for x in states {
        let (jh, jf) = (m.jac_h(&x), m.jac_f(&x, &[]));
        for j in 0..4 {
            let (mut xp, mut xm) = (x, x);
            xp[j] += e;
            xm[j] -= e;
            let (hp, hm) = (m.h(&xp), m.h(&xm));
            let dh = [
                (hp[0] - hm[0]) / (2.0 * e),
                wrap_angle(hp[1] - hm[1]) / (2.0 * e),
            ];
            for (i, d) in dh.iter().enumerate() {
                assert!(
                    (jh[(i, j)] - d).abs() <= 1e-6,
                    "H[{i}][{j}] at {x:?}: {} vs {d}",
                    jh[(i, j)]
                );
            }
            let (fp, fm) = (m.f(&xp, &[]), m.f(&xm, &[]));
            for i in 0..4 {
                let d = (fp[i] - fm[i]) / (2.0 * e);
                assert!((jf[(i, j)] - d).abs() <= 1e-6, "F[{i}][{j}]");
            }
        }
    }
}

#[test]
fn process_noise_is_exact_discretization() {
    for (dt, q) in [(1.0, 0.01), (0.25, 3.0), (2.0, 0.5)] {
        let m = RangeBearingCv { dt, q, ..model() };
        let mut a = Mat::zeros(4, 4);
        a[(0, 2)] = 1.0;
        a[(1, 3)] = 1.0;
        let g = Mat::from_rows(&[&[0.0, 0.0], &[0.0, 0.0], &[1.0, 0.0], &[0.0, 1.0]]);
        let integrand = |s: f64| {
            let phi = Mat::identity(4).add(&Mat::diag(&[s; 4]).mul(&a));
            let pg = phi.mul(&g);
            pg.mul(&pg.t())
        };
        let (f0, f1, f2) = (integrand(0.0), integrand(dt / 2.0), integrand(dt));
        let simpson = f0.add(&f1).add(&f1).add(&f1).add(&f1).add(&f2);
        let want = Mat::diag(&[q * dt / 6.0; 4]).mul(&simpson);
        assert!(
            max_abs(&m.q().sub(&want)) <= 1e-14 * max_abs(&want),
            "T {dt} q {q}"
        );
        assert_eq!(
            m.jac_f(&[0.0; 4], &[]),
            Mat::identity(4).add(&Mat::diag(&[dt; 4]).mul(&a))
        );
    }
}

/// The inverse by Gauss–Jordan elimination with partial pivoting.
fn inverse(a: &Mat) -> Mat {
    let n = a.rows();
    let mut w: Vec<Vec<f64>> = (0..n)
        .map(|i| {
            (0..2 * n)
                .map(|j| {
                    if j < n {
                        a[(i, j)]
                    } else {
                        f64::from(u8::from(j - n == i))
                    }
                })
                .collect()
        })
        .collect();
    for c in 0..n {
        let p = (c..n)
            .max_by(|&x, &y| w[x][c].abs().total_cmp(&w[y][c].abs()))
            .unwrap();
        w.swap(c, p);
        let d = w[c][c];
        w[c].iter_mut().for_each(|v| *v /= d);
        for r in 0..n {
            if r != c {
                let f = w[r][c];
                let pivot = w[c].clone();
                w[r].iter_mut().zip(pivot).for_each(|(v, pv)| *v -= f * pv);
            }
        }
    }
    let mut out = Mat::zeros(n, n);
    for i in 0..n {
        for j in 0..n {
            out[(i, j)] = w[i][j + n];
        }
    }
    out
}

fn max_abs(m: &Mat) -> f64 {
    m.as_slice().iter().fold(0.0, |a, v| a.max(v.abs()))
}

#[test]
fn update_equals_information_form() {
    let m = model();
    let priors = [
        ([100.0, 50.0, 1.0, -1.0], [25.0, 16.0, 1.0, 2.0], 0.3),
        ([-60.0, 5.0, 0.0, 2.0], [4.0, 9.0, 0.25, 0.5], -0.2),
        ([10.0, -200.0, -2.0, 0.5], [100.0, 1.0, 4.0, 1.0], 0.5),
    ];
    for (x, var, rho) in priors {
        let mut p = Mat::diag(&var);
        let c = rho * (var[0] * var[2]).sqrt();
        p[(0, 2)] = c;
        p[(2, 0)] = c;
        let truth = [x[0] + 3.0, x[1] - 2.0, x[2], x[3]];
        let z = m.h(&truth);
        let mut ekf = Ekf::new(x.to_vec(), p.clone());
        ekf.update(&m, &z).unwrap();

        let h = m.jac_h(&x);
        let rinv = inverse(&m.r());
        let pinv = inverse(&p);
        let post = inverse(&pinv.add(&h.t().mul(&rinv).mul(&h)));
        let y = m.innovation(&z, &m.h(&x));
        let dx = post.mul(&h.t()).mul(&rinv).mul_vec(&y);
        let scale = max_abs(&p);
        assert!(max_abs(&ekf.p.sub(&post)) <= 1e-10 * scale, "P differs");
        for i in 0..4 {
            assert!(
                (ekf.x[i] - (x[i] + dx[i])).abs() <= 1e-10 * (1.0 + x[i].abs()),
                "x[{i}]"
            );
        }
    }
}

#[test]
fn bearing_innovation_is_wrapped() {
    assert_eq!(wrap_angle(0.5), 0.5);
    assert!((wrap_angle(3.0 * PI) + PI).abs() < 1e-15);
    assert!((wrap_angle(-7.0) - (-7.0 + 2.0 * PI)).abs() < 1e-15);
    assert_eq!(wrap_angle(-PI), -PI);
    assert_eq!(wrap_angle(PI), -PI);
    // The f64 just below π: a + π rounds to 2π, so the first step lands
    // below −π; the correction brings it back to a itself.
    let below_pi = f64::from_bits(PI.to_bits() - 1);
    assert_eq!(wrap_angle(below_pi), below_pi);
    assert_eq!(wrap_angle(-below_pi), -below_pi);
    let mut a: f64 = -40.0;
    while a < 40.0 {
        for v in [
            a,
            f64::from_bits(a.to_bits() + 1),
            f64::from_bits(a.to_bits() - 1),
        ] {
            let w = wrap_angle(v);
            assert!((-PI..PI).contains(&w), "wrap({v:e}) = {w:e}");
        }
        a += PI / 64.0;
    }
    for k in (-10_001..=10_001).step_by(2) {
        let c = PI * f64::from(k);
        for d in 0..64u64 {
            let v = f64::from_bits(c.to_bits() + d - 32);
            let w = wrap_angle(v);
            assert!((-PI..PI).contains(&w), "wrap({v:e}) = {w:e}");
        }
    }
    for k in -20..=20 {
        for v in [PI, below_pi, -below_pi] {
            let w = wrap_angle(v + 2.0 * PI * f64::from(k));
            assert!((-PI..PI).contains(&w), "wrap({v} + 2π·{k}) = {w:e}");
        }
    }
    for k in -5..=5 {
        let a = 0.3 + 2.0 * PI * f64::from(k);
        assert!((wrap_angle(a) - 0.3).abs() < 1e-12, "{a}");
    }
    let m = model();
    let y = m.innovation(&[10.0, -PI + 0.01], &[10.0, PI - 0.01]);
    assert!((y[0]).abs() < 1e-15 && (y[1] - 0.02).abs() < 1e-12, "{y:?}");
    // A target just above the negative x axis, measured just below it.
    let x = vec![-100.0, 1.0, 0.0, 0.0];
    let mut ekf = Ekf::new(x.clone(), Mat::diag(&[4.0, 4.0, 1.0, 1.0]));
    ekf.update(&m, &[100.0, -PI + 0.005]).unwrap();
    let moved = (ekf.x[0] - x[0]).hypot(ekf.x[1] - x[1]);
    assert!(
        moved < 2.0 && ekf.x[1] < 1.0,
        "moved {moved} m to {:?}",
        ekf.x
    );
}

/// χ²_ν(p) by Wilson–Hilferty; z is the standard normal p-quantile.
fn chi2(nu: f64, z: f64) -> f64 {
    let a = 2.0 / (9.0 * nu);
    nu * (1.0 - a + z * a.sqrt()).powi(3)
}

#[test]
fn monte_carlo_nees_is_consistent() {
    let m = model();
    let (runs, steps) = (50, 200);
    let q_chol = m.q().cholesky().unwrap();
    let p0 = Mat::diag(&[25.0, 25.0, 1.0, 1.0]);
    let p0_chol = p0.cholesky().unwrap();
    let mut g = Gauss(84);
    let mut nees = vec![0.0; steps];
    let mut crossed = false;
    for _ in 0..runs {
        let mut truth = vec![-50.0, 150.0, -0.5, -1.5];
        let n0: Vec<f64> = (0..4).map(|_| g.normal()).collect();
        let x0: Vec<f64> = truth
            .iter()
            .zip(p0_chol.mul_vec(&n0))
            .map(|(t, e)| t + e)
            .collect();
        let mut ekf = Ekf::new(x0, p0.clone());
        for eps in nees.iter_mut() {
            let w: Vec<f64> = (0..4).map(|_| g.normal()).collect();
            truth = m
                .f(&truth, &[])
                .iter()
                .zip(q_chol.mul_vec(&w))
                .map(|(a, b)| a + b)
                .collect();
            let h = m.h(&truth);
            crossed |= h[1].abs() > 3.1;
            let z = [
                h[0] + m.sigma_range * g.normal(),
                wrap_angle(h[1] + m.sigma_bearing * g.normal()),
            ];
            ekf.predict(&m, &[]);
            ekf.update(&m, &z).unwrap();
            let e: Vec<f64> = truth.iter().zip(&ekf.x).map(|(t, x)| t - x).collect();
            let pe = ekf.p.solve_spd(&Mat::col(&e)).unwrap();
            *eps += e.iter().zip(pe.as_slice()).map(|(a, b)| a * b).sum::<f64>() / runs as f64;
        }
    }
    assert!(crossed, "the track never crossed the branch cut");
    let nu = 4.0 * runs as f64;
    let (lo, hi) = (
        chi2(nu, -1.959_964) / runs as f64,
        chi2(nu, 1.959_964) / runs as f64,
    );
    assert!(
        (lo - 3.255).abs() < 0.01 && (hi - 4.821).abs() < 0.01,
        "band [{lo}, {hi}]"
    );
    let inside = nees.iter().filter(|&&e| (lo..=hi).contains(&e)).count();
    let mean = nees.iter().sum::<f64>() / steps as f64;
    assert!(
        inside * 10 >= steps * 9,
        "{inside}/{steps} steps in [{lo:.3}, {hi:.3}]"
    );
    assert!((3.8..=4.2).contains(&mean), "mean NEES {mean}");
}
