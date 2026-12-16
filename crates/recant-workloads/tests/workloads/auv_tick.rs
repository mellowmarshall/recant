//! `auv_tick`, the golden model of `spec/apps/auv_nav_tick.rc`: the Q15
//! conversion by hand at its ties and both saturations, and equal to the
//! 32-bit shift form of the Recant app on random words; the status words;
//! and whole ticks whose values are worked by hand: three ticks at rest on
//! the beacon (no measurement update, so the cascade sees fixed signals),
//! both thrust saturations with a setpoint past the full scale, a
//! prediction overflow and an update with `S` not positive definite.

use recant_workloads::auv_tick::{AuvTick, Loop, POS_SHIFT, TickOut, VEL_SHIFT, q15_of, status};
use recant_workloads::ekf_q16::{EkfQ16, RangeBearingQ16};
use recant_workloads::pid::GainsQ16;
use recant_workloads::q16::Q16Error;
use recant_workloads::qmatrix::{Fmt, QMat};

const ONE: i32 = 1 << 16;
const Q32: i64 = 1 << 32;

fn mat(fmt: Fmt, n: usize, v: &[i64]) -> QMat {
    let rows: Vec<&[i64]> = v.chunks(n).collect();
    QMat::from_rows(fmt, &rows).unwrap()
}

fn diag(d: i64) -> Vec<i64> {
    (0..16).map(|k| if k % 5 == 0 { d } else { 0 }).collect()
}

/// A filter at `x` with `P = p I`, under `F = I`, `Q = 0` and
/// `R = diag(0.25, 1e-4)`, with the beacon at `beacon`.
fn still(x: [i32; 4], p: i64, beacon: [i32; 2]) -> (EkfQ16, RangeBearingQ16) {
    let model = RangeBearingQ16 {
        f: QMat::identity(4, Fmt::Q16),
        q: QMat::zeros(4, 4, Fmt::Q32),
        r: mat(Fmt::Q32, 2, &[Q32 / 4, 0, 0, Q32 / 10_000]),
        beacon,
    };
    (EkfQ16::new(x.to_vec(), mat(Fmt::Q32, 4, &diag(p))), model)
}

fn lp(kp: i32, ki: i32, kd: i32, out_min: i16, out_max: i16) -> Loop {
    Loop {
        gains: GainsQ16 { kp, ki, kd },
        out_min,
        out_max,
    }
}

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 32) as u32
    }
}

#[test]
fn auv_tick_q15_of_rounds_half_up_and_saturates() {
    assert_eq!((POS_SHIFT, VEL_SHIFT), (8, 4));
    for (v, s, want) in [
        (128, 8, 1),
        (127, 8, 0),
        (-128, 8, 0),
        (-129, 8, -1),
        (8, 4, 1),
        (7, 4, 0),
        (-8, 4, 0),
        (-9, 4, -1),
        (18 * ONE, 8, 4608),
        (ONE, 4, 4096),
        ((32767 << 8) + 127, 8, 32767),
        ((32767 << 8) + 128, 8, 32767),
        (-32768 << 8, 8, -32768),
        ((-32768 << 8) - 128, 8, -32768),
        ((-32768 << 8) - 129, 8, -32768),
        (i32::MAX, 8, 32767),
        (i32::MIN, 8, -32768),
        (i32::MAX, 4, 32767),
        (i32::MIN, 4, -32768),
        (i32::MAX, 31, 1),
        (i32::MIN, 31, -1),
    ] {
        assert_eq!(q15_of(v, s), want, "{v} >> {s}");
    }
}

/// The app computes `(v >> S) + ((v >> (S - 1)) & 1)` in 32 bits, then
/// saturates: the same value as `q15_of` for every word and shift.
#[test]
fn auv_tick_q15_of_equals_the_32_bit_form_of_the_app() {
    let mut g = Lcg(2187);
    for k in 0..20_000 {
        let v = match k {
            0 => i32::MAX,
            1 => i32::MIN,
            _ => g.next() as i32 >> (g.next() % 24),
        };
        let s = 1 + g.next() % 31;
        let app = ((v >> s) + ((v >> (s - 1)) & 1)).clamp(-32768, 32767) as i16;
        assert_eq!(q15_of(v, s), app, "{v} >> {s}");
    }
}

#[test]
fn auv_tick_status_words() {
    assert_eq!(status(Ok(())), 0);
    assert_eq!(status(Err(Q16Error::Overflow)), 1);
    assert_eq!(status(Err(Q16Error::DivisionByZero)), 2);
    assert_eq!(status(Err(Q16Error::NotPositiveDefinite)), 3);
}

/// At rest on the beacon the filter does not change, so each tick sees
/// x at 10 m (2560) with 0.5 m/s (2048) and y at -20 m with 0 m/s, setpoint
/// (20, -20) m. Position loop Kp 0.5, Ki 0.25, Kd 1; velocity loop Kp 2.
/// Tick n (from 0): the velocity setpoint of x is 1280 + 640 n and its
/// thrust 2 (1280 + 640 n - 2048); y has zero error and zero thrust.
#[test]
fn auv_tick_cascade_at_rest_on_the_beacon_by_hand() {
    let x = [10 * ONE, -20 * ONE, ONE / 2, 0];
    let (ekf, model) = still(x, Q32, [10 * ONE, -20 * ONE]);
    let mut t = AuvTick::new(
        ekf,
        model,
        lp(32768, 16384, 65536, -16384, 16384),
        lp(131072, 0, 0, -32768, 32767),
    );
    for (n, want) in [-1536, -256, 1024].into_iter().enumerate() {
        let out = t.tick([5 * ONE, 0], [20 * ONE, -20 * ONE]);
        assert_eq!(
            out,
            TickOut {
                thrust: [want, 0],
                predict: 0,
                update: 0,
                kind: 0,
            },
            "tick {n}"
        );
        assert_eq!(t.ekf.x, x);
        assert_eq!(t.pos[0].integrator(), 41_943_040 * (n as i64 + 1));
        assert_eq!(t.pos[1].integrator(), 0);
        assert_eq!(t.last, [Some(2560), Some(-5120), Some(2048), Some(0)]);
    }
}

/// A setpoint of 200 m is past the 128 m full scale, so its signal
/// saturates to 32767 (not wraps); both cascades saturate, x up and y
/// down.
#[test]
fn auv_tick_thrust_saturates_both_ways() {
    let x = [10 * ONE, -20 * ONE, ONE / 2, 0];
    let (ekf, model) = still(x, Q32, [10 * ONE, -20 * ONE]);
    let mut t = AuvTick::new(
        ekf,
        model,
        lp(65536, 0, 0, -16384, 16384),
        lp(262144, 0, 0, -32768, 32767),
    );
    let out = t.tick([0, 0], [200 * ONE, -127 * ONE]);
    assert_eq!(out.thrust, [32767, -32768]);
}

/// A position at `i32::MAX` overflows `p + T v`: the prediction is status
/// 1 and the state is unchanged; the estimate is on the beacon, so there
/// is no update, and the position signal saturates.
#[test]
fn auv_tick_prediction_overflow_keeps_the_state() {
    let x = [i32::MAX, 0, ONE, 0];
    let (ekf, mut model) = still(x, Q32, [i32::MAX, 0]);
    model.f = mat(
        Fmt::Q16,
        4,
        &[1, 0, 1, 0, 0, 1, 0, 1, 0, 0, 1, 0, 0, 0, 0, 1].map(|v| v * i64::from(ONE)),
    );
    let mut t = AuvTick::new(ekf, model, Loop::default(), Loop::default());
    let out = t.tick([ONE, 0], [0, 0]);
    assert_eq!((out.predict, out.update, out.kind), (1, 0, 0));
    assert_eq!(t.ekf.x, x);
    assert_eq!(t.last[0], Some(32767));
}

/// With `P = 0` and `R = 0`, `S = 0` is not positive definite: status 3,
/// kind 0, and the state stays as predicted.
#[test]
fn auv_tick_update_not_positive_definite() {
    let x = [9 * ONE, 9 * ONE, 0, 0];
    let (ekf, mut model) = still(x, 0, [0, 0]);
    model.r = QMat::zeros(2, 2, Fmt::Q32);
    let mut t = AuvTick::new(ekf, model, Loop::default(), Loop::default());
    let out = t.tick([12 * ONE, 51_472], [0, 0]);
    assert_eq!((out.predict, out.update, out.kind), (0, 3, 0));
    assert_eq!(t.ekf.x, x);
}
