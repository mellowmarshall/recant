//! The control and navigation workloads: the closed-loop PID (#109), the
//! CORDIC polar form, and the fixed-point EKF on its integer model.

use super::{Emit, emit_i32};
use core::hint::black_box;
use recant_workloads::cordic::vector;
use recant_workloads::ekf_q16::{EkfQ16, RangeBearingQ16};
use recant_workloads::pid;
use recant_workloads::qmatrix::{Fmt, QMat};

/// The PID workload: `recant_workloads::pid::PidQ15` in closed loop with a
/// first-order plant. Gains Kp, Ki, Kd in Q16.16: 0.5, 0.125, 0.25.
pub const PID_GAINS_Q16: [i32; 3] = [32_768, 8_192, 16_384];
/// The controller's output range, Q15.
pub const PID_OUTPUT: (i16, i16) = (-32_768, 32_767);
/// The setpoint, Q15: from sample `n` on, the value (a step up at 0 and a
/// step down at 16).
pub const PID_SETPOINTS: [(usize, i16); 2] = [(0, 16_384), (16, -8_192)];
/// The plant: `y[n+1] = y[n] + (u[n] - y[n]) / 2^PID_PLANT_SHIFT`
/// (arithmetic shift), from `y[0] = 0`.
pub const PID_PLANT_SHIFT: u32 = 3;
/// Samples the loop runs; the outputs `u[n]` are the results, two per word.
pub const PID_SAMPLES: usize = 32;

/// The setpoint of sample `n` ([`PID_SETPOINTS`]).
fn setpoint(n: usize) -> i16 {
    PID_SETPOINTS
        .iter()
        .rev()
        .find(|&&(from, _)| n >= from)
        .map_or(0, |&(_, r)| r)
}

/// The PID loop ([`PID_GAINS_Q16`] and the rest): each pair of outputs
/// `u[2k]`, `u[2k+1]` is one word, `u[2k]` in the low half.
pub fn pid(emit: Emit) {
    let [kp, ki, kd] = PID_GAINS_Q16;
    let (lo, hi) = PID_OUTPUT;
    let mut c = pid::PidQ15::new(pid::GainsQ16 { kp, ki, kd }, lo, hi);
    let mut y = 0i16;
    let mut low = None;
    for n in 0..PID_SAMPLES {
        let u = c.step(black_box(setpoint(n)), y);
        let step = (i32::from(u) - i32::from(y)) >> PID_PLANT_SHIFT;
        y = (i32::from(y) + step) as i16;
        match low.take() {
            None => low = Some(u),
            Some(l) => emit(u32::from(l as u16) | (u32::from(u as u16) << 16)),
        }
    }
    if let Some(l) = low {
        emit(u32::from(l as u16));
    }
}

/// Points of the CORDIC workload, Q16.16: one in each quadrant and on each
/// axis, and a few of very different lengths.
pub const CORDIC_POINTS: [(i32, i32); 12] = [
    (3 << 16, 4 << 16),
    (-5 << 16, 12 << 16),
    (-7 << 16, -24 << 16),
    (8 << 16, -15 << 16),
    (1 << 16, 0),
    (0, 1 << 16),
    (-(1 << 16), 0),
    (0, -(1 << 16)),
    (1, 1),
    (30_000 << 16, 1 << 16),
    (12_345, -67_890),
    (-2_000_000_000, 2_000_000_000),
];

/// The CORDIC polar form of each [`CORDIC_POINTS`] point: angle (Q16.16
/// rad), then the magnitude's low and high words.
pub fn cordic(emit: Emit) {
    for &(x, y) in black_box(&CORDIC_POINTS) {
        let p = vector(x, y);
        emit(p.angle as u32);
        emit(p.magnitude as u32);
        emit((p.magnitude >> 32) as u32);
    }
}

/// One in Q16.16.
const ONE: i64 = 1 << 16;
/// One in Q32.32.
const ONE_Q32: i64 = 1 << 32;

/// The EKF workload's model, an input: the constant-velocity model with
/// a 1 s step, process noise 0.01 on every state, range variance 0.25 m²
/// and bearing variance 10⁻⁴ rad², beacon at the origin.
fn ekf_model() -> RangeBearingQ16 {
    let q32 = |rows: &[&[i64]]| QMat::from_rows(Fmt::Q32, rows).expect("Q32.32 constants");
    let f = QMat::from_rows(
        Fmt::Q16,
        &[
            &[ONE, 0, ONE, 0],
            &[0, ONE, 0, ONE],
            &[0, 0, ONE, 0],
            &[0, 0, 0, ONE],
        ],
    )
    .expect("Q16.16 constants");
    let qn = ONE_Q32 / 100;
    RangeBearingQ16 {
        f,
        q: q32(&[
            &[qn, 0, 0, 0],
            &[0, qn, 0, 0],
            &[0, 0, qn, 0],
            &[0, 0, 0, qn],
        ]),
        r: q32(&[&[ONE_Q32 / 4, 0], &[0, ONE_Q32 / 10_000]]),
        beacon: [0, 0],
    }
}

/// The true start [p_x, p_y, v_x, v_y] (Q16.16 m, m/s) of the EKF
/// workload's target, which moves at constant velocity.
pub const EKF_TRUTH: [i32; 4] = [20 << 16, 10 << 16, 1 << 16, -(1 << 15)];
/// The filter's prior mean (Q16.16).
pub const EKF_PRIOR: [i32; 4] = [18 << 16, 12 << 16, 0, 0];
/// The filter's prior variances, the diagonal of P (Q32.32: 4 m², 4 m²,
/// 1 m²/s², 1 m²/s²).
pub const EKF_PRIOR_VAR: [i64; 4] = [4 << 32, 4 << 32, 1 << 32, 1 << 32];
/// Steps of predict and update.
pub const EKF_STEPS: usize = 8;

/// The fixed-point EKF tracking [`EKF_TRUTH`] from [`EKF_PRIOR`]: each
/// step moves the target, takes its range and bearing from the beacon
/// with the CORDIC (noise-free), predicts and updates; the result is the
/// state estimate after each step.
pub fn ekf_q16(emit: Emit) {
    let m = ekf_model();
    let v = black_box(EKF_PRIOR_VAR);
    let p = QMat::from_rows(
        Fmt::Q32,
        &[
            &[v[0], 0, 0, 0],
            &[0, v[1], 0, 0],
            &[0, 0, v[2], 0],
            &[0, 0, 0, v[3]],
        ],
    )
    .expect("Q32.32 prior");
    let mut ekf = EkfQ16::new(black_box(EKF_PRIOR).to_vec(), p);
    let mut truth = black_box(EKF_TRUTH);
    for _ in 0..EKF_STEPS {
        truth[0] += truth[2];
        truth[1] += truth[3];
        let z = vector(truth[0] - m.beacon[0], truth[1] - m.beacon[1]);
        let z = [z.magnitude as i32, z.angle];
        ekf.predict(&m).expect("EKF prediction");
        ekf.update(&m, &z).expect("EKF update");
        emit_i32(emit, ekf.x.iter().copied());
    }
}
