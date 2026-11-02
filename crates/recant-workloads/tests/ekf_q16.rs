//! The fixed-point EKF of `ekf_q16` (Q16.16 state, Q32.32 covariance):
//!
//! - bit-exact against the independent i128 reference in `q16_ref`
//!   (written from the module-doc formulas) at every step: x, P, the
//!   innovation, S, K and the fallback choice, over 3 models × 2 seeds ×
//!   400 steps of simulated tracking with `gauss` pseudo-noise (tracks
//!   that cross the branch cut), a docking run, a 30-minute outage and a
//!   run through the beacon's 1 m neighbourhood; the model constants equal
//!   the reference's own conversion;
//! - against the f64 EKF of `ekf` on the same measurements, with model
//!   constants that are exact (so only arithmetic differs): from the same
//!   state, one predict + update moves each x_i by at most
//!   √(P⁻_ii − P⁺_ii)·(δθ/σ_θ + δρ/σ_ρ) + ARITH_LSB, with δθ, δρ the
//!   CORDIC bounds (derived; loose: it allows tens to hundreds of LSB),
//!   and P by ONE_STEP_COV relative to √(P_ii·P_jj); run side by side,
//!   the filters stay within RUN_STATE posterior σ and RUN_COV. The
//!   side-by-side checks are the tight ones (bounds and reasons at the
//!   constants);
//! - the Monte Carlo NEES of the f64 test (`ekf_range_bearing`: same
//!   model, seed, 50 runs × 200 steps, same χ² band) holds: ε̄_k in
//!   [3.26, 4.82] at ≥ 90% of the steps, grand mean in [3.8, 4.2];
//! - a 3000-step run out to 13 km neither diverges (time-averaged NEES in
//!   [3.5, 4.5], equal to the f64 filter's to 0.01) nor drifts from the
//!   f64 filter;
//! - docking from 4 m with σ = 5 m recovers like the f64 filter and is
//!   consistent from step 20; the range-only fallback runs within 1 m and
//!   where the bearing part overflows;
//! - a 30-minute outage fits, and P leaves its range only after 90 min;
//! - on the beacon (ρ = 0) there is no measurement update, never an
//!   error;
//! - Q16.16 × Q16.16 → Q32.32 products are exact, and the accumulator
//!   overflows on a partial sum in k order;
//! - the bearing innovation is wrapped across the branch cut;
//! - out-of-range cases are overflow errors and leave the state (x and P)
//!   unchanged.

mod gauss;

#[path = "q16_ref/round.rs"]
mod round;

#[path = "q16_ref/scalar.rs"]
mod scalar;

#[path = "q16_ref/cordic.rs"]
mod cordic_ref;

#[path = "q16_ref/ekf.rs"]
mod ekf_ref;

use core::f64::consts::PI as PI64;
use ekf_ref::{RefEkf, RefModel};
use gauss::Gauss;
use recant_workloads::ekf::{Ekf, Model};
use recant_workloads::ekf_nav::{RangeBearingCv, wrap_angle};
use recant_workloads::ekf_q16::{EkfQ16, RHO_MIN, RangeBearingQ16};
use recant_workloads::matrix::Mat;
use recant_workloads::q16::{ONE, PI, Q16Error, from_f64};
use recant_workloads::qmatrix::{Fmt, QMat};

/// The f64 test's model.
fn model_f64_test() -> RangeBearingCv {
    RangeBearingCv {
        dt: 1.0,
        q: 0.01,
        beacon: [0.0, 0.0],
        sigma_range: 1.0,
        sigma_bearing: 0.01,
    }
}

/// A model whose constants are exact in Q16.16: q/3 = 2^−8, q/2 = 3·2^−9,
/// σ_θ² = 2^−14.
fn model_exact() -> RangeBearingCv {
    RangeBearingCv {
        q: 3.0 / 256.0,
        sigma_bearing: 1.0 / 128.0,
        ..model_f64_test()
    }
}

/// A model with a beacon offset and a short period (constants rounded).
fn model_offset() -> RangeBearingCv {
    RangeBearingCv {
        dt: 0.5,
        q: 0.04,
        beacon: [3.5, -2.25],
        sigma_range: 0.5,
        sigma_bearing: 0.02,
    }
}

/// One simulated run: the prior mean and covariance, then (truth, z) per
/// step, truth from the model with `gauss` noise (as the f64 test).
struct Run {
    x0: Vec<f64>,
    p0: Mat,
    steps: Vec<(Vec<f64>, [f64; 2])>,
}

fn simulate(m: &RangeBearingCv, g: &mut Gauss, start: [f64; 4], steps: usize) -> Run {
    let q_chol = m.q().cholesky().unwrap();
    let p0 = Mat::diag(&[25.0, 25.0, 1.0, 1.0]);
    let n0: Vec<f64> = (0..4).map(|_| g.normal()).collect();
    let x0 = start
        .iter()
        .zip(p0.cholesky().unwrap().mul_vec(&n0))
        .map(|(t, e)| t + e)
        .collect();
    let mut truth = start.to_vec();
    let mut out = Vec::with_capacity(steps);
    for _ in 0..steps {
        let w: Vec<f64> = (0..4).map(|_| g.normal()).collect();
        truth = m
            .f(&truth, &[])
            .iter()
            .zip(q_chol.mul_vec(&w))
            .map(|(a, b)| a + b)
            .collect();
        let h = m.h(&truth);
        let z = [
            h[0] + m.sigma_range * g.normal(),
            wrap_angle(h[1] + m.sigma_bearing * g.normal()),
        ];
        out.push((truth.clone(), z));
    }
    Run { x0, p0, steps: out }
}

fn q16_vec(v: &[f64]) -> Vec<i32> {
    v.iter().map(|&a| from_f64(a).unwrap()).collect()
}

fn q16_z(z: &[f64; 2]) -> [i32; 2] {
    [from_f64(z[0]).unwrap(), from_f64(z[1]).unwrap()]
}

fn wide(m: &QMat) -> Vec<Vec<i128>> {
    (0..m.rows())
        .map(|i| (0..m.cols()).map(|j| i128::from(m[(i, j)])).collect())
        .collect()
}

fn to_f64_vec(v: &[i32]) -> Vec<f64> {
    v.iter().map(|&a| f64::from(a) / 65536.0).collect()
}

#[test]
fn constants_match_reference() {
    for m in [model_f64_test(), model_exact(), model_offset()] {
        let lib = RangeBearingQ16::from_f64(&m).unwrap();
        let r = RefModel::new(&m);
        assert_eq!(wide(&lib.f), r.f);
        assert_eq!(wide(&lib.q), r.q);
        assert_eq!(wide(&lib.r), r.r);
        assert_eq!(lib.beacon.map(i128::from), r.b);
    }
    // Exact constants really are exact.
    let e = RangeBearingQ16::from_f64(&model_exact()).unwrap();
    assert_eq!(e.q.to_f64(), model_exact().q());
    assert_eq!(e.r[(1, 1)], 1 << 18);
}

/// The number of measurement rows an update used (0, 1 or 2).
fn rows(u: &recant_workloads::ekf_q16::UpdateQ16) -> usize {
    usize::from(u.range_used) + usize::from(u.bearing_used)
}

/// Runs the library and the reference side by side from (x0, P0): a step
/// is a predict and then, if `z` is given, an update. Every x, P,
/// innovation, S, K and fallback choice must agree. Returns the number of
/// range-only updates.
fn lockstep(m: &RangeBearingCv, x0: &[f64], p0: &Mat, steps: &[Option<[f64; 2]>]) -> usize {
    let (lib_m, ref_m) = (RangeBearingQ16::from_f64(m).unwrap(), RefModel::new(m));
    let x0 = q16_vec(x0);
    let p0 = QMat::from_f64(p0, Fmt::Q32).unwrap();
    let mut lib = EkfQ16::new(x0.clone(), p0.clone());
    let mut rf = RefEkf {
        x: x0.iter().map(|&v| vec![i128::from(v)]).collect(),
        p: wide(&p0),
    };
    let mut range_only = 0;
    for (k, z) in steps.iter().enumerate() {
        lib.predict(&lib_m).unwrap();
        rf.predict(&ref_m).unwrap();
        if let Some(z) = z {
            let zq = q16_z(z);
            let u = lib.update(&lib_m, &zq).unwrap();
            let (y, s, kg, used) = rf.update(&ref_m, zq.map(i128::from)).unwrap();
            let uy: Vec<Vec<i128>> = u.innovation.iter().map(|&v| vec![i128::from(v)]).collect();
            assert_eq!((uy, rows(&u)), (y, used), "y at step {k}");
            if used > 0 {
                assert_eq!(wide(&u.s), s, "S at step {k}");
                assert_eq!(wide(&u.gain), kg, "K at step {k}");
            }
            range_only += usize::from(used == 1);
        }
        let lx: Vec<Vec<i128>> = lib.x.iter().map(|&v| vec![i128::from(v)]).collect();
        assert_eq!(lx, rf.x, "x at step {k}");
        assert_eq!(wide(&lib.p), rf.p, "P at step {k}");
    }
    range_only
}

#[test]
fn bit_exact_against_i128_reference() {
    let mut crossed = false;
    for m in [model_f64_test(), model_exact(), model_offset()] {
        for seed in [96, 7] {
            let mut g = Gauss(seed);
            let run = simulate(&m, &mut g, [-50.0, 150.0, -0.5, -1.5], 400);
            crossed |= run.steps.iter().any(|(_, z)| z[1].abs() > 3.1);
            let zs: Vec<_> = run.steps.iter().map(|(_, z)| Some(*z)).collect();
            assert_eq!(lockstep(&m, &run.x0, &run.p0, &zs), 0);
        }
    }
    assert!(crossed, "no track crossed the branch cut");
    // Hard cases: a docking run that starts 4 m from the beacon (the
    // estimate also starts within 5 m), and a 30-minute outage (3600
    // predictions at T = 0.5 s) followed by fixes. The range-only fallback
    // runs are in `range_only_fallback`.
    let m = model_offset();
    let mut g = Gauss(5);
    let run = simulate(&m, &mut g, docking_start(&m), 300);
    let zs: Vec<_> = run.steps.iter().map(|(_, z)| Some(*z)).collect();
    lockstep(&m, &run.x0, &run.p0, &zs);
    let run = simulate(&m, &mut g, [-50.0, 150.0, -0.5, -1.5], 4400);
    let zs: Vec<_> = (run.steps.iter().enumerate())
        .map(|(k, (_, z))| (!(400..4000).contains(&k)).then_some(*z))
        .collect();
    lockstep(&m, &run.x0, &run.p0, &zs);
}

/// The bearing innovation error of one step, in LSB (Q16.16 rad): CORDIC
/// within 0.63 LSB of atan2 (|d| ≥ 1 m, `cordic` docs) plus one wrap whose
/// circle is 0.833 LSB short of 2π. Derived.
const BEARING_LSB: f64 = 0.63 + 0.834;
/// The range innovation error of one step (CORDIC hypot), LSB. Derived.
const RANGE_LSB: f64 = 0.51;
/// The arithmetic allowance of one step, LSB: ½ LSB in F·x and in K·y.
/// Measured: the largest error (83 LSB) is 13 LSB below the derived
/// innovation term alone. The derived term is loose (it allows tens to
/// hundreds of LSB); the side-by-side bounds below are the tight checks.
const ARITH_LSB: f64 = 8.0;
/// One step's covariance error relative to √(P_ii·P_jj). Measured
/// 3.4·10⁻⁷: a dozen Q32.32 products each rounded ½ LSB (2^−33) and the
/// Q16.16 rounding of ρ and of H's inputs.
const ONE_STEP_COV: f64 = 1e-5;
/// Side by side: state gap in posterior σ. Measured 1.7·10⁻³ over 500
/// steps and 1.9·10⁻³ over 3000 steps out to 13 km: the CORDIC bearing
/// error (about 10⁻⁵ rad, 10⁻³ σ_θ) dominates. The error does not grow:
/// (I − K·H)·F contracts it, so the gap is a few one-step errors.
const RUN_STATE: f64 = 5e-3;
/// Side by side: covariance gap relative to √(P_ii·P_jj). Measured
/// 2.0·10⁻⁵ over 500 steps, 8.1·10⁻⁵ over 3000 steps (P depends on the
/// state through H, so the bearing error reaches it too).
const RUN_COV: f64 = 5e-4;

/// Max over i of |x_q − x_f|_i / √(P_f)_ii.
fn state_gap(xq: &[i32], xf: &[f64], pf: &Mat) -> f64 {
    let xq = to_f64_vec(xq);
    (0..4).fold(0.0, |m, i| m.max((xq[i] - xf[i]).abs() / pf[(i, i)].sqrt()))
}

/// Max over i, j of |P_q − P_f|_ij / √(P_f,ii·P_f,jj).
fn cov_gap(pq: &QMat, pf: &Mat) -> f64 {
    let pq = pq.to_f64();
    let mut m: f64 = 0.0;
    for i in 0..4 {
        for j in 0..4 {
            let d = (pq[(i, j)] - pf[(i, j)]).abs();
            m = m.max(d / (pf[(i, i)] * pf[(j, j)]).sqrt());
        }
    }
    m
}

/// One step from the same state: by Cauchy–Schwarz, an innovation error
/// δy moves x_i by at most √((K·S·Kᵀ)_ii)·‖S^(−½)·δy‖, where
/// K·S·Kᵀ = P⁻ − P⁺ and S ≥ R, so by √(P⁻_ii − P⁺_ii)·(δθ/σ_θ + δρ/σ_ρ).
#[test]
fn tracks_f64_step_by_step() {
    let m = model_exact();
    let mq = RangeBearingQ16::from_f64(&m).unwrap();
    let per = BEARING_LSB / m.sigma_bearing + RANGE_LSB / m.sigma_range;
    let (mut one_p, mut run_x, mut run_p) = (0.0f64, 0.0f64, 0.0f64);
    let (mut worst, mut slack) = (0.0f64, f64::MIN);
    for seed in [1, 2, 3] {
        let mut g = Gauss(seed);
        let run = simulate(&m, &mut g, [-50.0, 150.0, -0.5, -1.5], 500);
        let mut q = EkfQ16::new(q16_vec(&run.x0), QMat::from_f64(&run.p0, Fmt::Q32).unwrap());
        let mut f = Ekf::new(to_f64_vec(&q.x), q.p.to_f64());
        for (k, (_, z)) in run.steps.iter().enumerate() {
            let zq = q16_z(z);
            let zf = to_f64_vec(&zq);
            let mut one = Ekf::new(to_f64_vec(&q.x), q.p.to_f64());
            one.predict(&m, &[]);
            let prior = one.p.clone();
            one.update(&m, &zf).unwrap();
            q.predict(&mq).unwrap();
            assert!(q.update(&mq, &zq).unwrap().bearing_used);
            f.predict(&m, &[]);
            f.update(&m, &zf).unwrap();
            for i in 0..4 {
                let drop = (prior[(i, i)] - one.p[(i, i)]).max(0.0).sqrt();
                let bound = drop * per + ARITH_LSB;
                let err = (f64::from(q.x[i]) - one.x[i] * 65536.0).abs();
                assert!(err <= bound, "x[{i}] at step {k}: {err} LSB > {bound}");
                worst = worst.max(err);
                slack = slack.max(err - drop * per);
            }
            one_p = one_p.max(cov_gap(&q.p, &one.p));
            run_x = run_x.max(state_gap(&q.x, &f.x, &f.p));
            run_p = run_p.max(cov_gap(&q.p, &f.p));
        }
    }
    eprintln!(
        "one step x {worst} LSB ({slack} over the derived term), P {one_p:e}; side by side x {run_x:e} σ, P {run_p:e}"
    );
    assert!(one_p <= ONE_STEP_COV, "one-step P gap {one_p}");
    assert!(run_x <= RUN_STATE, "state gap {run_x} σ");
    assert!(run_p <= RUN_COV, "P gap {run_p}");
}

/// χ²_ν(p) by Wilson–Hilferty; z is the standard normal p-quantile.
fn chi2(nu: f64, z: f64) -> f64 {
    let a = 2.0 / (9.0 * nu);
    nu * (1.0 - a + z * a.sqrt()).powi(3)
}

fn nees(truth: &[f64], x: &[i32], p: &QMat) -> f64 {
    let e: Vec<f64> = truth
        .iter()
        .zip(to_f64_vec(x))
        .map(|(t, x)| t - x)
        .collect();
    let pe = p.to_f64().solve_spd(&Mat::col(&e)).unwrap();
    e.iter().zip(pe.as_slice()).map(|(a, b)| a * b).sum()
}

#[test]
fn monte_carlo_nees_is_consistent() {
    let m = model_f64_test();
    let mq = RangeBearingQ16::from_f64(&m).unwrap();
    let (runs, steps) = (50, 200);
    let mut g = Gauss(84);
    let mut eps = vec![0.0; steps];
    for _ in 0..runs {
        let run = simulate(&m, &mut g, [-50.0, 150.0, -0.5, -1.5], steps);
        let mut q = EkfQ16::new(q16_vec(&run.x0), QMat::from_f64(&run.p0, Fmt::Q32).unwrap());
        for (e, (truth, z)) in eps.iter_mut().zip(&run.steps) {
            q.predict(&mq).unwrap();
            q.update(&mq, &q16_z(z)).unwrap();
            *e += nees(truth, &q.x, &q.p) / runs as f64;
        }
    }
    let nu = 4.0 * runs as f64;
    let (lo, hi) = (
        chi2(nu, -1.959_964) / runs as f64,
        chi2(nu, 1.959_964) / runs as f64,
    );
    let inside = eps.iter().filter(|&&e| (lo..=hi).contains(&e)).count();
    let mean = eps.iter().sum::<f64>() / steps as f64;
    eprintln!("NEES inside {inside}/{steps}, mean {mean}");
    assert!(
        inside * 10 >= steps * 9,
        "{inside}/{steps} in [{lo:.3}, {hi:.3}]"
    );
    assert!((3.8..=4.2).contains(&mean), "mean NEES {mean}");
}

/// 3000 steps out to about 12 km: the time-averaged NEES stays near 4
/// (the samples are correlated over the filter's memory, about 10 steps,
/// so about 300 independent ones: σ ≈ √(8/300) ≈ 0.16 and the band
/// [3.5, 4.5] is about ±3σ), equals the f64 filter's to 0.01, and the
/// state and covariance gaps stay within RUN_STATE and RUN_COV.
#[test]
fn long_run_does_not_diverge() {
    let m = model_exact();
    let mq = RangeBearingQ16::from_f64(&m).unwrap();
    let steps = 3000;
    let mut g = Gauss(2026);
    let run = simulate(&m, &mut g, [-50.0, 150.0, -0.5, -1.5], steps);
    let mut q = EkfQ16::new(q16_vec(&run.x0), QMat::from_f64(&run.p0, Fmt::Q32).unwrap());
    let mut f = Ekf::new(to_f64_vec(&q.x), q.p.to_f64());
    let (mut sum_q, mut sum_f, mut gap, mut cgap, mut far) = (0.0, 0.0, 0.0f64, 0.0f64, 0.0f64);
    for (truth, z) in &run.steps {
        let zq = q16_z(z);
        q.predict(&mq).unwrap();
        q.update(&mq, &zq).unwrap();
        f.predict(&m, &[]);
        f.update(&m, &to_f64_vec(&zq)).unwrap();
        sum_q += nees(truth, &q.x, &q.p);
        let e: Vec<f64> = truth.iter().zip(&f.x).map(|(t, x)| t - x).collect();
        let pe = f.p.solve_spd(&Mat::col(&e)).unwrap();
        sum_f += e.iter().zip(pe.as_slice()).map(|(a, b)| a * b).sum::<f64>();
        gap = gap.max(state_gap(&q.x, &f.x, &f.p));
        cgap = cgap.max(cov_gap(&q.p, &f.p));
        far = far.max(truth[0].hypot(truth[1]));
    }
    let (mean_q, mean_f) = (sum_q / steps as f64, sum_f / steps as f64);
    eprintln!("long run: NEES {mean_q} (f64 {mean_f}), gap {gap:e} σ, P {cgap:e}, range {far}");
    assert!(far > 5000.0, "the track stayed within {far} m");
    assert!((3.5..=4.5).contains(&mean_q), "mean NEES {mean_q}");
    assert!((mean_q - mean_f).abs() <= 0.01, "{mean_q} vs {mean_f}");
    assert!(gap <= RUN_STATE, "state gap {gap} σ");
    assert!(cgap <= RUN_COV, "P gap {cgap}");
}

#[test]
fn bearing_innovation_is_wrapped() {
    let m = RangeBearingQ16::from_f64(&model_f64_test()).unwrap();
    // z = −π + 0.01, ẑ = π − 0.01: the innovation is +0.02 rad, not −2π.
    let d = 655;
    let y = m
        .innovation(&[10 * ONE, -PI + d], &[10 * ONE, PI - d])
        .unwrap();
    assert_eq!(y, [0, 2 * d]);
    let y = m.innovation(&[0, PI - d], &[0, -PI + d]).unwrap();
    assert_eq!(y, [0, -2 * d]);
    let y = m.innovation(&[0, d], &[0, -d]).unwrap();
    assert_eq!(y, [0, 2 * d]);
    // A target just above the negative x axis, measured just below it.
    let x = q16_vec(&[-100.0, 1.0, 0.0, 0.0]);
    let p = QMat::from_f64(&Mat::diag(&[4.0, 4.0, 1.0, 1.0]), Fmt::Q32).unwrap();
    let mut ekf = EkfQ16::new(x.clone(), p);
    let z = [100 * ONE, from_f64(-PI64 + 0.005).unwrap()];
    ekf.update(&m, &z).unwrap();
    let (dx, dy) = (
        f64::from(ekf.x[0] - x[0]) / 65536.0,
        f64::from(ekf.x[1] - x[1]) / 65536.0,
    );
    assert!(dx.hypot(dy) < 2.0 && ekf.x[1] < ONE, "moved to {:?}", ekf.x);
}

#[test]
fn overflow_is_detected_and_state_kept() {
    let m = RangeBearingQ16::from_f64(&model_f64_test()).unwrap();
    let q32 = |d: &[f64]| QMat::from_f64(&Mat::diag(d), Fmt::Q32).unwrap();
    let p = q32(&[25.0, 25.0, 1.0, 1.0]);
    let check = |x: &[f64], p: &QMat, m: &RangeBearingQ16, z: [i32; 2], want, predict| {
        let mut e = EkfQ16::new(q16_vec(x), p.clone());
        let before = e.clone();
        let got = if predict {
            e.predict(m)
        } else {
            e.update(m, &z).map(|_| ())
        };
        assert_eq!(got, Err(want), "{x:?}");
        assert_eq!(e, before, "state changed on error");
    };
    let z = [100 * ONE, 0];
    // p + T·v leaves the range.
    let x = [32000.0, 0.0, 1000.0, 0.0];
    check(&x, &p, &m, z, Q16Error::Overflow, true);
    // P_pp + 2·P_pv + P_vv leaves the Q32.32 range.
    let big = q32(&[1.2e9, 1.0, 1.2e9, 1.0]);
    check(&[0.0; 4], &big, &m, z, Q16Error::Overflow, true);
    // The beacon offset leaves the range.
    let far = RangeBearingQ16 {
        beacon: [-10000 * ONE, 0],
        ..m.clone()
    };
    let x = [30000.0, 0.0, 0.0, 0.0];
    check(&x, &p, &far, z, Q16Error::Overflow, false);
    // The range leaves the range (√2·25000 m).
    let x = [25000.0, 25000.0, 0.0, 0.0];
    check(&x, &p, &m, z, Q16Error::Overflow, false);
    // A negative variance makes S indefinite.
    let (neg, x) = (q32(&[-4.0, -4.0, 1.0, 1.0]), [100.0, 0.0, 0.0, 0.0]);
    check(&x, &neg, &m, z, Q16Error::NotPositiveDefinite, false);
    // The covariance step overflows while x⁺ alone would fit: a (non-PSD)
    // position-velocity cross term of 10⁸ m²/s gives K_v ≈ 3.8·10⁶, so a
    // 1 LSB range innovation moves v_x by 58 m/s, and (A·P)·Aᵀ leaves the
    // range. x must stay unchanged too.
    let mut cross = Mat::diag(&[25.0, 25.0, 1.0, 1.0]);
    cross[(0, 2)] = 1e8;
    cross[(2, 0)] = 1e8;
    let cross = QMat::from_f64(&cross, Fmt::Q32).unwrap();
    check(
        &x,
        &cross,
        &m,
        [100 * ONE + 1, 0],
        Q16Error::Overflow,
        false,
    );
    // Exactly singular and indefinite matrices.
    let r = |a: i64, b: i64| QMat::from_rows(Fmt::Q32, &[&[a, b], &[b, a]]).unwrap();
    let one = 1i64 << 32;
    assert_eq!(r(one, one).cholesky(), Err(Q16Error::NotPositiveDefinite));
    assert_eq!(
        r(one, 2 * one).cholesky(),
        Err(Q16Error::NotPositiveDefinite)
    );
    assert_eq!(r(1, 1).cholesky(), Err(Q16Error::NotPositiveDefinite));
    assert!(r(2, 1).cholesky().is_ok());
    // The same cases inside the range succeed.
    let mut e = EkfQ16::new(q16_vec(&[31000.0, 0.0, 1000.0, 0.0]), p.clone());
    assert_eq!(e.predict(&m), Ok(()));
    let mut e = EkfQ16::new(q16_vec(&[0.0; 4]), q32(&[1e9, 1.0, 1e8, 1.0]));
    assert_eq!(e.predict(&m), Ok(()));
    let mut e = EkfQ16::new(q16_vec(&[20000.0, 20000.0, 0.0, 0.0]), p.clone());
    assert!(e.update(&m, &[28284 * ONE, 51472]).is_ok());
}

/// Truth starting (4, −1) m from the beacon, moving away at about 1 m/s.
fn docking_start(m: &RangeBearingCv) -> [f64; 4] {
    [m.beacon[0] + 4.0, m.beacon[1] - 1.0, 1.0, -0.25]
}

fn nees64(truth: &[f64], f: &Ekf) -> f64 {
    let e: Vec<f64> = truth.iter().zip(&f.x).map(|(t, x)| t - x).collect();
    let pe = f.p.solve_spd(&Mat::col(&e)).unwrap();
    e.iter().zip(pe.as_slice()).map(|(a, b)| a * b).sum()
}

/// Docking: truth starts 4 m from the beacon with P = diag(25, 25, 1, 1)
/// (the estimate drawn from it) and moves away. Every update succeeds.
/// Both filters are inconsistent for the first steps, where the bearing
/// linearization at a few metres with σ = 5 m fails (ε̄_0 in the
/// thousands, and one estimate starts within RHO_MIN, so its first update
/// is range-only); from step 20 on, the run-averaged NEES ε̄_k (50 runs)
/// equals the f64 filter's to 1% (measured 0.19%), is in the χ²(200)/50
/// 95% band at ≥ 90% of the steps and has mean in [3.8, 4.2], as in the
/// far-field test.
#[test]
fn docking_recovers_and_stays_consistent() {
    let m = model_offset();
    let mq = RangeBearingQ16::from_f64(&m).unwrap();
    let (runs, steps) = (50, 300);
    let mut g = Gauss(4);
    let (mut eps, mut epsf) = (vec![0.0; steps], vec![0.0; steps]);
    let mut range_only = 0;
    for _ in 0..runs {
        let run = simulate(&m, &mut g, docking_start(&m), steps);
        let mut q = EkfQ16::new(q16_vec(&run.x0), QMat::from_f64(&run.p0, Fmt::Q32).unwrap());
        let mut f = Ekf::new(to_f64_vec(&q.x), q.p.to_f64());
        for (k, (truth, z)) in run.steps.iter().enumerate() {
            let zq = q16_z(z);
            q.predict(&mq).unwrap();
            let u = q.update(&mq, &zq).unwrap();
            range_only += usize::from(!u.bearing_used);
            f.predict(&m, &[]);
            f.update(&m, &to_f64_vec(&zq)).unwrap();
            eps[k] += nees(truth, &q.x, &q.p) / runs as f64;
            epsf[k] += nees64(truth, &f) / runs as f64;
        }
    }
    let gap = (20..steps)
        .map(|k| (eps[k] - epsf[k]).abs() / epsf[k])
        .fold(0.0f64, f64::max);
    eprintln!("docking: NEES gap to f64 from step 20 {gap:e}");
    assert!(gap <= 0.01, "NEES differs from f64 by {gap} (relative)");
    assert!(range_only > 0, "no estimate came within RHO_MIN");
    assert!(eps[0] > 100.0, "the start is not hard: {}", eps[0]);
    let nu = 4.0 * runs as f64;
    let (lo, hi) = (
        chi2(nu, -1.959_964) / runs as f64,
        chi2(nu, 1.959_964) / runs as f64,
    );
    let late = &eps[20..];
    let inside = late.iter().filter(|&&e| (lo..=hi).contains(&e)).count();
    let mean = late.iter().sum::<f64>() / late.len() as f64;
    eprintln!(
        "docking: {range_only} range-only, {inside}/{} in band, mean {mean}",
        late.len()
    );
    assert!(
        inside * 10 >= late.len() * 9,
        "{inside}/{} in band",
        late.len()
    );
    assert!((3.8..=4.2).contains(&mean), "mean NEES {mean}");
}

/// The fallback itself: within RHO_MIN of the beacon, and where the
/// bearing part overflows, the update is range-only, and equals the
/// reference.
#[test]
fn range_only_fallback() {
    let m = model_offset();
    let (mq, rm) = (RangeBearingQ16::from_f64(&m).unwrap(), RefModel::new(&m));
    let b = m.beacon;
    let near = |d: f64| [b[0] + d, b[1], 0.0, 0.0];
    let both = |x: [f64; 4], p: &Mat, z: [f64; 2]| {
        let (x, p) = (q16_vec(&x), QMat::from_f64(p, Fmt::Q32).unwrap());
        let mut lib = EkfQ16::new(x.clone(), p.clone());
        let mut rf = RefEkf {
            x: x.iter().map(|&v| vec![i128::from(v)]).collect(),
            p: wide(&p),
        };
        let u = lib.update(&mq, &q16_z(&z));
        let r = rf.update(&rm, q16_z(&z).map(i128::from));
        assert_eq!(u.is_ok(), r.is_some());
        if let (Ok(u), Some((_, s, _, used))) = (&u, &r) {
            assert_eq!((wide(&u.s), rows(u)), (s.clone(), *used));
            assert_eq!(wide(&lib.p), rf.p);
        }
        u.map(|u| u.bearing_used)
    };
    let p = Mat::diag(&[0.25, 0.25, 1.0, 1.0]);
    let rho_min = f64::from(RHO_MIN) / 65536.0;
    assert_eq!(both(near(0.99 * rho_min), &p, [1.0, 0.0]), Ok(false));
    assert_eq!(both(near(rho_min), &p, [1.0, 0.0]), Ok(true));
    assert_eq!(both(near(1.01 * rho_min), &p, [1.0, 0.0]), Ok(true));
    // ρ = 1 m at 45°; P_xx = P_yy = 1.6·10⁹, P_xy = −1.59·10⁹: the range
    // row of B is 7·10⁶, the bearing row 2.26·10⁹ (overflow).
    let mut big = Mat::diag(&[1.6e9, 1.6e9, 1.0, 1.0]);
    big[(0, 1)] = -1.59e9;
    big[(1, 0)] = -1.59e9;
    let h = core::f64::consts::FRAC_1_SQRT_2;
    let x = [b[0] + h, b[1] + h, 0.0, 0.0];
    assert_eq!(both(x, &big, [1.0, PI64 / 4.0]), Ok(false));
    // A run through the beacon's neighbourhood, bit-exact, with range-only
    // steps while ρ < 1 m.
    let mut g = Gauss(9);
    let start = [b[0] + 0.3, b[1] - 0.2, 0.05, 0.02];
    let run = simulate(&m, &mut g, start, 200);
    let zs: Vec<_> = run.steps.iter().map(|(_, z)| Some(*z)).collect();
    let n = lockstep(&m, &start, &run.p0, &zs);
    assert!(n > 0, "no range-only step");
}

/// A 30-minute outage (3600 predictions at T = 0.5 s, q = 0.04) after
/// 400 tracked steps fits: σ reaches about 8.9 km, P equals the f64
/// prediction to 10⁻⁸ (relative), and the covariance leaves the Q32.32
/// range only after 90 minutes of predictions, as documented
/// ((3·2^31/q)^⅓ = 91 min). Updates afterwards succeed. (Re-acquisition
/// from a 9 km prior is outside the EKF's linear regime, in f64 too: the
/// NEES after the outage is not checked.)
#[test]
fn thirty_minute_outage_fits() {
    let m = model_offset();
    let mq = RangeBearingQ16::from_f64(&m).unwrap();
    let mut g = Gauss(31);
    let run = simulate(&m, &mut g, [-50.0, 150.0, -0.5, -1.5], 4400);
    let mut q = EkfQ16::new(q16_vec(&run.x0), QMat::from_f64(&run.p0, Fmt::Q32).unwrap());
    let (mut f_p, mut cgap, mut sigma, mut limit) = (Mat::zeros(4, 4), 0.0f64, 0.0f64, 0);
    let f = m.jac_f(&[], &[]);
    for (k, (_, z)) in run.steps.iter().enumerate() {
        if k == 400 {
            let mut e = q.clone();
            // At most 3 h of predictions: the documented limit is 91 min.
            while limit < 21_600 && e.predict(&mq).is_ok() {
                limit += 1;
            }
            f_p = q.p.to_f64();
        }
        q.predict(&mq).unwrap();
        if (400..4000).contains(&k) {
            f_p = f.mul(&f_p).mul(&f.t()).add(&m.q());
            cgap = cgap.max(cov_gap(&q.p, &f_p));
            sigma = sigma.max(q.p.to_f64()[(0, 0)].sqrt());
        } else {
            q.update(&mq, &q16_z(z)).unwrap();
        }
    }
    let minutes = f64::from(limit) * m.dt / 60.0;
    eprintln!("outage: P gap {cgap:e}, σ {sigma} m, limit {minutes} min");
    assert!(cgap <= 1e-8, "P gap {cgap}");
    assert!(sigma > 8000.0, "σ {sigma}");
    assert!((88.0..=92.0).contains(&minutes), "limit {minutes} min");
}

/// On the beacon (ρ = 0) there is no measurement update: a filter at rest
/// there keeps its predicted state on every step (P grows as in pure
/// prediction) and never errors; one that is moving takes measurements
/// again from the next step. Both runs are bit-exact with the reference.
#[test]
fn on_the_beacon_no_measurement_update() {
    let m = model_offset();
    let mq = RangeBearingQ16::from_f64(&m).unwrap();
    let b = m.beacon;
    let p0 = Mat::diag(&[25.0, 25.0, 1.0, 1.0]);
    let at_rest = [b[0], b[1], 0.0, 0.0];
    let mut e = EkfQ16::new(q16_vec(&at_rest), QMat::from_f64(&p0, Fmt::Q32).unwrap());
    let mut pred = e.clone();
    for _ in 0..50 {
        e.predict(&mq).unwrap();
        pred.predict(&mq).unwrap();
        let u = e.update(&mq, &q16_z(&[3.0, 0.5])).unwrap();
        assert!(!u.range_used && !u.bearing_used && u.innovation.is_empty());
        assert_eq!((u.s.rows(), u.gain.rows(), u.gain.cols()), (0, 4, 0));
        assert_eq!(e, pred);
    }
    let zs = vec![Some([3.0, 0.5]); 50];
    assert_eq!(lockstep(&m, &at_rest, &p0, &zs), 0);
    // Moving through the beacon: the first update is skipped, then fixes.
    let mut g = Gauss(12);
    let run = simulate(&m, &mut g, [b[0] - 0.5, b[1], 1.0, 0.0], 100);
    let zs: Vec<_> = run.steps.iter().map(|(_, z)| Some(*z)).collect();
    let mut e = EkfQ16::new(
        q16_vec(&[b[0] - 0.5, b[1], 1.0, 0.0]),
        QMat::from_f64(&p0, Fmt::Q32).unwrap(),
    );
    e.predict(&mq).unwrap();
    assert!(!e.update(&mq, &q16_z(&zs[0].unwrap())).unwrap().range_used);
    e.predict(&mq).unwrap();
    assert!(e.update(&mq, &q16_z(&zs[1].unwrap())).unwrap().range_used);
    lockstep(&m, &[b[0] - 0.5, b[1], 1.0, 0.0], &p0, &zs);
}

/// Product formats: Q16.16 × Q16.16 → Q32.32 is exact (shift 0). The
/// accumulator is the running sum in k order: with the same four terms
/// (two of 2^126, two of −2^126 + 2^63, exact sum 2^64), the order
/// [+, +, −, −] overflows at the second partial sum and the order
/// [+, −, +, −] gives 2^64 / 2^32 = 2^32.
#[test]
fn product_formats_and_accumulation() {
    let a = QMat::from_rows(Fmt::Q16, &[&[3 << 16 | 1, -7]]).unwrap();
    let b = QMat::from_rows(Fmt::Q16, &[&[5], &[1 << 20]]).unwrap();
    let want = i64::from((3 << 16 | 1) * 5) - 7 * (1 << 20);
    assert_eq!(a.mul(&b, Fmt::Q32).unwrap().as_slice(), &[want]);
    let q16 = (want + (1 << 15)) >> 16;
    assert_eq!(a.mul(&b, Fmt::Q16).unwrap().as_slice(), &[q16]);
    let (lo, hi) = (i64::MIN, i64::MAX);
    let row = QMat::from_rows(Fmt::Q32, &[&[lo, lo, lo, lo]]).unwrap();
    let col =
        |v: [i64; 4]| QMat::from_rows(Fmt::Q32, &[&[v[0]], &[v[1]], &[v[2]], &[v[3]]]).unwrap();
    assert_eq!(
        row.mul(&col([lo, lo, hi, hi]), Fmt::Q32),
        Err(Q16Error::Overflow)
    );
    let ok = row.mul(&col([lo, hi, lo, hi]), Fmt::Q32).unwrap();
    assert_eq!(ok.as_slice(), &[1 << 32]);
}
