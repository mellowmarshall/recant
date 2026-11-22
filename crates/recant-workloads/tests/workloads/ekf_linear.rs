//! The EKF on linear-Gaussian models, where it is the Kalman filter and
//! has closed-form answers:
//!
//! - scalar random walk (F = H = 1): the gain converges to the steady
//!   state of the scalar discrete algebraic Riccati equation (DARE), whose
//!   predicted variance solves P² − q·P − q·r = 0, so
//!   P = (q + √(q² + 4qr)) / 2 and K = P / (P + r);
//! - 2-state constant velocity with position measurements and the
//!   discrete white-noise acceleration Q = σ_w²·Γ·Γᵀ, Γ = [T²/2, T]ᵀ: the
//!   steady gain is K = [α, β/T] with Kalata's closed form in the tracking
//!   index λ = σ_w·T²/σ_v (P. R. Kalata, "The tracking index: a generalized
//!   parameter for α-β and α-β-γ target trackers", IEEE Trans. AES-20(2),
//!   1984): α = −(λ² + 8λ − (λ + 4)·√(λ² + 8λ)) / 8,
//!   β = (λ² + 4λ − λ·√(λ² + 8λ)) / 4; and the converged predicted
//!   covariance satisfies the DARE, written out here entry by entry, to
//!   1e−12 relative;
//! - with Q = 0 the filtered state equals the batch weighted least squares
//!   estimate from the normal equations (with the prior as one more
//!   observation, exactly; with a diffuse prior, the plain WLS);
//! - over a long run with very accurate measurements (R = 1e−10 against
//!   a predicted position variance near 3e5, so K₁ rounds to within an ulp
//!   of 1) the Joseph form keeps P symmetric positive definite at every
//!   step, while the short form (I − K·H)·P written here loses positive
//!   definiteness within a few steps;
//! - the filter follows the documented operation order bit for bit, with
//!   the gain K = (S⁻¹·H·P)ᵀ = Pᵀ·Hᵀ·S⁻¹ and P never symmetrized: from an
//!   asymmetric P the result equals the documented sequence exactly and
//!   differs from both the H·Pᵀ gain and a symmetrized P.

use crate::gauss;

use gauss::Gauss;
use recant_workloads::ekf::{Ekf, LinearModel};
use recant_workloads::matrix::Mat;

fn scalar_model(q: f64, r: f64) -> LinearModel {
    LinearModel {
        f: Mat::identity(1),
        q: Mat::diag(&[q]),
        h: Mat::identity(1),
        r: Mat::diag(&[r]),
    }
}

/// F, H for the constant-velocity model with sample period t.
fn cv(t: f64, q: Mat, r: f64) -> LinearModel {
    LinearModel {
        f: Mat::from_rows(&[&[1.0, t], &[0.0, 1.0]]),
        q,
        h: Mat::from_rows(&[&[1.0, 0.0]]),
        r: Mat::diag(&[r]),
    }
}

#[test]
fn scalar_gain_converges_to_riccati_closed_form() {
    for (q, r) in [
        (0.1, 2.0),
        (1.0, 1.0),
        (1e-3, 10.0),
        (5.0, 0.01),
        (1e4, 1e-3),
    ] {
        let model = scalar_model(q, r);
        let mut ekf = Ekf::new(vec![0.0], Mat::diag(&[10.0]));
        let mut gain = 0.0;
        for k in 0..3000 {
            ekf.predict(&model, &[]);
            gain = ekf.update(&model, &[f64::from(k % 7)]).unwrap().gain[(0, 0)];
        }
        let p = (q + (q * q + 4.0 * q * r).sqrt()) / 2.0;
        let k_ss = p / (p + r);
        assert!(
            (gain - k_ss).abs() <= 1e-12,
            "q {q} r {r}: {gain} vs {k_ss}"
        );
        let post = ekf.p[(0, 0)];
        assert!(
            (post - k_ss * r).abs() <= 1e-12 * (k_ss * r),
            "posterior {post}"
        );
    }
}

fn kalata(lambda: f64) -> (f64, f64) {
    let root = (lambda * lambda + 8.0 * lambda).sqrt();
    let alpha = -(lambda * lambda + 8.0 * lambda - (lambda + 4.0) * root) / 8.0;
    let beta = (lambda * lambda + 4.0 * lambda - lambda * root) / 4.0;
    (alpha, beta)
}

#[test]
fn cv_gain_matches_kalata_and_dare() {
    for (t, sw, sv) in [
        (1.0, 0.5, 2.0),
        (0.1, 3.0, 0.05),
        (2.0, 0.01, 1.0),
        (0.5, 1.0, 1.0),
    ] {
        let (g0, g1) = (t * t / 2.0, t);
        let s2 = sw * sw;
        let q = Mat::from_rows(&[&[s2 * g0 * g0, s2 * g0 * g1], &[s2 * g1 * g0, s2 * g1 * g1]]);
        let model = cv(t, q.clone(), sv * sv);
        let mut ekf = Ekf::new(vec![0.0, 0.0], Mat::diag(&[100.0, 100.0]));
        let mut gain = Mat::zeros(2, 1);
        for _ in 0..5000 {
            ekf.predict(&model, &[]);
            gain = ekf.update(&model, &[0.0]).unwrap().gain;
        }
        let (alpha, beta) = kalata(sw * t * t / sv);
        let lambda = sw * t * t / sv;
        assert!((beta * beta / (1.0 - alpha) - lambda * lambda).abs() <= 1e-12 * lambda * lambda);
        assert!(
            (gain[(0, 0)] - alpha).abs() <= 1e-12,
            "α: {} vs {alpha}",
            gain[(0, 0)]
        );
        assert!(
            (gain[(1, 0)] - beta / t).abs() <= 1e-12 / t,
            "β/T: {}",
            gain[(1, 0)]
        );

        // The DARE for the predicted covariance P, entry by entry:
        // M = P − P·Hᵀ·H·P / (P₁₁ + r), RHS = F·M·Fᵀ + Q.
        ekf.predict(&model, &[]);
        let p = &ekf.p;
        let (a, b, d) = (p[(0, 0)], p[(0, 1)], p[(1, 1)]);
        let s = a + sv * sv;
        let (m00, m01, m11) = (a - a * a / s, b - a * b / s, d - b * b / s);
        let rhs = [
            m00 + 2.0 * t * m01 + t * t * m11 + q[(0, 0)],
            m01 + t * m11 + q[(0, 1)],
            m11 + q[(1, 1)],
        ];
        let scale = a.abs().max(d.abs());
        for (got, want) in [a, b, d].iter().zip(rhs) {
            assert!(
                (got - want).abs() <= 1e-12 * scale,
                "DARE residual {got} vs {want}"
            );
        }
    }
}

/// 2 × 2 inverse by the adjugate.
fn inv2(m: [[f64; 2]; 2]) -> [[f64; 2]; 2] {
    let det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    [
        [m[1][1] / det, -m[0][1] / det],
        [-m[1][0] / det, m[0][0] / det],
    ]
}

/// Run the Q = 0 filter over measurements z_k (k = 0..N) of position from
/// prior (x̄, p0·I); compare x̂_{N−1} with F^{N−1}·x̂₀ where x̂₀ solves the
/// normal equations (info·I_prior + Σ A_kᵀA_k / r)·x₀ = info·x̄ + Σ A_kᵀ z_k / r,
/// A_k = H·F^k = [1, k·T].
fn wls_case(p0: f64, prior_info: f64, tol: f64) {
    let (t, r) = (0.5, 0.04);
    let model = cv(t, Mat::zeros(2, 2), r);
    let truth = [3.0, -0.7];
    let mut g = Gauss(21);
    let n = 60;
    let z: Vec<f64> = (0..n)
        .map(|k| truth[0] + k as f64 * t * truth[1] + r.sqrt() * g.normal())
        .collect();
    let prior = [0.25, 0.1];
    let mut ekf = Ekf::new(prior.to_vec(), Mat::diag(&[p0, p0]));
    for (k, &zk) in z.iter().enumerate() {
        if k > 0 {
            ekf.predict(&model, &[]);
        }
        ekf.update(&model, &[zk]).unwrap();
    }
    let mut info = [[prior_info, 0.0], [0.0, prior_info]];
    let mut rhs = [prior_info * prior[0], prior_info * prior[1]];
    for (k, &zk) in z.iter().enumerate() {
        let a = [1.0, k as f64 * t];
        for i in 0..2 {
            rhs[i] += a[i] * zk / r;
            for j in 0..2 {
                info[i][j] += a[i] * a[j] / r;
            }
        }
    }
    let cov0 = inv2(info);
    let x0 = [
        cov0[0][0] * rhs[0] + cov0[0][1] * rhs[1],
        cov0[1][0] * rhs[0] + cov0[1][1] * rhs[1],
    ];
    let span = (n - 1) as f64 * t;
    let want = [x0[0] + span * x0[1], x0[1]];
    for (i, (got, want)) in ekf.x.iter().zip(want).enumerate() {
        assert!((got - want).abs() <= tol, "p0 {p0}: x[{i}] {got} vs {want}");
    }
    // Covariance: F^{N−1}·info⁻¹·F^{N−1}ᵀ.
    let c = cov0;
    let pn = [
        c[0][0] + 2.0 * span * c[0][1] + span * span * c[1][1],
        c[0][1] + span * c[1][1],
        c[1][1],
    ];
    for (got, want) in [ekf.p[(0, 0)], ekf.p[(0, 1)], ekf.p[(1, 1)]].iter().zip(pn) {
        assert!(
            (got - want).abs() <= tol * want.abs().max(1e-3),
            "P {got} vs {want}"
        );
    }
}

#[test]
fn zero_process_noise_equals_batch_least_squares() {
    wls_case(100.0, 1.0 / 100.0, 1e-10);
    wls_case(1e10, 0.0, 1e-6);
}

/// The short-form covariance update, for the contrast only.
fn short_form(p: &Mat, m: &LinearModel) -> Mat {
    let hp = m.h.mul(p);
    let s = hp.mul(&m.h.t()).add(&m.r);
    let k = s.solve_spd(&hp).unwrap().t();
    Mat::identity(2).sub(&k.mul(&m.h)).mul(p)
}

fn max_asymmetry(p: &Mat) -> f64 {
    (p[(0, 1)] - p[(1, 0)]).abs() / p[(0, 0)].abs().max(p[(1, 1)].abs())
}

#[test]
fn joseph_form_stays_positive_definite_where_short_form_does_not() {
    let (t, q, r) = (1.0, 1e6, 1e-10);
    let qm = Mat::from_rows(&[
        &[q * t * t * t / 3.0, q * t * t / 2.0],
        &[q * t * t / 2.0, q * t],
    ]);
    let model = cv(t, qm, r);
    let mut ekf = Ekf::new(vec![0.0, 0.0], Mat::identity(2));
    let mut short = Mat::identity(2);
    let mut short_failed_at = None;
    for step in 0..2000 {
        ekf.predict(&model, &[]);
        ekf.update(&model, &[0.0])
            .expect("S stays positive definite");
        assert!(
            ekf.p.cholesky().is_some(),
            "Joseph P indefinite at step {step}"
        );
        assert!(
            max_asymmetry(&ekf.p) <= 1e-15,
            "Joseph P asymmetric at step {step}"
        );
        assert!(
            (ekf.p[(0, 0)] - r).abs() <= 1e-6 * r,
            "P₁₁ = {}",
            ekf.p[(0, 0)]
        );
        if short_failed_at.is_none() {
            short = short_form(&model.f.mul(&short).mul(&model.f.t()).add(&model.q), &model);
            if short.cholesky().is_none() {
                short_failed_at = Some(step);
            }
        }
    }
    let at = short_failed_at.expect("the short form stayed positive definite");
    assert!(at < 20, "short form failed only at step {at}");
    assert!(max_asymmetry(&short) > 1e-16, "short form stayed symmetric");
}

/// The documented update sequence, written out with the same `Mat`
/// operations: B = H·P, S = B·Hᵀ ⊕ R, K = solve_spd(S, B)ᵀ, x ⊕ K·y,
/// A = I ⊖ K·H, P = (A·P)·Aᵀ ⊕ (K·R)·Kᵀ. `b_of` picks B (H·P as
/// documented, or an alternative for the contrast).
fn documented_update(
    m: &LinearModel,
    x: &[f64],
    p: &Mat,
    z: &[f64],
    b_of: impl Fn(&Mat, &Mat) -> Mat,
) -> (Vec<f64>, Mat, Mat) {
    let y: Vec<f64> = z.iter().zip(m.h.mul_vec(x)).map(|(a, b)| a - b).collect();
    let b = b_of(&m.h, p);
    let s = b.mul(&m.h.t()).add(&m.r);
    let k = s.solve_spd(&b).unwrap().t();
    let x: Vec<f64> = x.iter().zip(k.mul_vec(&y)).map(|(a, d)| a + d).collect();
    let a = Mat::identity(x.len()).sub(&k.mul(&m.h));
    let p = a.mul(p).mul(&a.t()).add(&k.mul(&m.r).mul(&k.t()));
    (x, p, k)
}

fn symmetrized(p: &Mat) -> Mat {
    let mut s = p.clone();
    for i in 0..p.rows() {
        for j in 0..p.cols() {
            s[(i, j)] = (p[(i, j)] + p[(j, i)]) / 2.0;
        }
    }
    s
}

#[test]
fn update_follows_documented_operation_order() {
    let m = LinearModel {
        f: Mat::from_rows(&[&[1.0, 0.1, 0.005], &[0.0, 1.0, 0.1], &[0.0, 0.0, 0.98]]),
        q: Mat::diag(&[1e-4, 2e-3, 3e-2]),
        h: Mat::from_rows(&[&[1.0, 0.0, 0.0], &[0.3, 0.0, 1.0]]),
        r: Mat::from_rows(&[&[0.5, 0.1], &[0.1, 0.7]]),
    };
    // A deliberately asymmetric covariance: the choice between Pᵀ and P
    // (and between symmetrizing or not) is then visible in the bits.
    let p0 = Mat::from_rows(&[&[2.0, 0.31, 0.1], &[0.3, 1.5, 0.21], &[0.1, 0.2, 0.9]]);
    let mut ekf = Ekf::new(vec![0.5, -0.2, 0.1], p0);
    let hp = |h: &Mat, p: &Mat| h.mul(p);
    let mut g = Gauss(9);
    for step in 0..50 {
        let (x0, p0) = (ekf.x.clone(), ekf.p.clone());
        ekf.predict(&m, &[]);
        let fp = m.f.mul(&p0).mul(&m.f.t()).add(&m.q);
        assert_eq!(ekf.x, m.f.mul_vec(&x0), "predict x, step {step}");
        assert_eq!(ekf.p, fp, "predict P, step {step}");
        let z = [g.normal(), g.normal()];
        let (xp, pp) = (ekf.x.clone(), ekf.p.clone());
        let up = ekf.update(&m, &z).unwrap();
        let (x1, p1, k1) = documented_update(&m, &xp, &pp, &z, hp);
        assert_eq!(
            (&ekf.x, &ekf.p, &up.gain),
            (&x1, &p1, &k1),
            "update, step {step}"
        );
        if step < 5 {
            assert_ne!(ekf.p, symmetrized(&ekf.p), "P was symmetrized, step {step}");
        }
        if step == 0 {
            let alt = documented_update(&m, &xp, &pp, &z, |h, p| h.mul(&p.t()));
            assert_ne!(alt.2, k1, "the H·Pᵀ gain must differ from the H·P gain");
        }
    }
}
