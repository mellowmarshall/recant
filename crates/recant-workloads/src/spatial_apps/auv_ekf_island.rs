use super::run::{Error, Link, Run, Stage, execute};
use crate::auv_tick::{AuvTick, Loop, TickOut, status};
use crate::ekf_q16::{EkfQ16, RangeBearingQ16};
use crate::pid::GainsQ16;
use crate::qmatrix::{Fmt, QMat};
use crate::spatial_pipelines::{Schedule, SpatialPipelineError as Fault};
use alloc::{vec, vec::Vec};

#[doc = "One range-bearing observation and position command, in Q16.16."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fix {
    #[doc = "Range in metres and bearing in radians."]
    pub measurement: [i32; 2],
    #[doc = "Horizontal position target in metres."]
    pub setpoint: [i32; 2],
}

#[doc = "The command and the complete state to use for the following prediction."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Navigation {
    #[doc = "Thrust, status and measurement kind."]
    pub tick: TickOut,
    #[doc = "Updated estimate, covariance and controller history."]
    pub state: AuvTick,
}

fn matrix(fmt: Fmt, width: usize, words: &[i64]) -> QMat {
    let rows: Vec<_> = words.chunks_exact(width).collect();
    QMat::from_rows(fmt, &rows).expect("fixed-size navigation matrix")
}

fn encode(filter: &EkfQ16) -> Vec<i64> {
    let mut words: Vec<_> = filter.x.iter().copied().map(i64::from).collect();
    words.extend_from_slice(filter.p.as_slice());
    words
}

fn decode(words: &[i64]) -> EkfQ16 {
    let x = words[..4].iter().map(|&x| x as i32).collect();
    EkfQ16::new(x, matrix(Fmt::Q32, 4, &words[4..20]))
}

#[doc = "Run one constant-velocity prediction, range-bearing update and cascaded"]
#[doc = "control tick. Each channel carries the four states, all sixteen covariance"]
#[doc = "entries, and the status words. The fix and setpoint are local sensor inputs."]
pub fn auv_ekf_island(
    initial: &AuvTick,
    fix: Fix,
    schedule: Schedule,
) -> Result<Run<Navigation>, Error> {
    let square = |m: &QMat, n, fmt| (m.rows(), m.cols(), m.fmt()) == (n, n, fmt);
    if initial.ekf.x.len() != 4
        || !square(&initial.ekf.p, 4, Fmt::Q32)
        || !square(&initial.model.f, 4, Fmt::Q16)
        || !square(&initial.model.q, 4, Fmt::Q32)
        || !square(&initial.model.r, 2, Fmt::Q32)
    {
        return Err(Fault::InvalidInput.into());
    }
    let predict = |words: &[i64]| {
        let mut filter = decode(words);
        let code = status(filter.predict(&initial.model));
        let mut result = encode(&filter);
        result.push(i64::from(code));
        result
    };
    let update = |words: &[i64]| {
        let mut state = initial.clone();
        state.ekf = decode(words);
        let (code, kind) = state.measure(fix.measurement);
        let mut result = encode(&state.ekf);
        result.extend([words[20], i64::from(code), i64::from(kind)]);
        result
    };
    execute(
        &encode(&initial.ekf),
        &[
            Stage {
                reads: 20,
                writes: 21,
                link: Link::Wire,
                compute: &predict,
                inverse: None,
            },
            Stage {
                reads: 21,
                writes: 23,
                link: Link::Wire,
                compute: &update,
                inverse: None,
            },
        ],
        23,
        schedule,
        |words| {
            let mut state = initial.clone();
            state.ekf = decode(words);
            let tick = TickOut {
                thrust: state.control(fix.setpoint),
                predict: words[20] as u32,
                update: words[21] as u32,
                kind: words[22] as u32,
            };
            Navigation { tick, state }
        },
    )
}

#[doc = "Baseline A prior, gains and three consecutive fixes of the AUV navigation application."]
pub fn navigation_run() -> (AuvTick, [Fix; 3]) {
    const ONE: i32 = 1 << 16;
    const Q32: i64 = 1 << 32;
    let diagonal = |values: [i64; 4]| {
        let data: [i64; 16] = core::array::from_fn(|i| if i % 5 == 0 { values[i / 5] } else { 0 });
        matrix(Fmt::Q32, 4, &data)
    };
    let model = RangeBearingQ16 {
        f: matrix(
            Fmt::Q16,
            4,
            &[1, 0, 1, 0, 0, 1, 0, 1, 0, 0, 1, 0, 0, 0, 0, 1].map(|x| x * i64::from(ONE)),
        ),
        q: diagonal([Q32 / 100; 4]),
        r: matrix(Fmt::Q32, 2, &[Q32 / 4, 0, 0, Q32 / 10_000]),
        beacon: [0; 2],
    };
    let filter = EkfQ16::new(
        vec![18 * ONE, 12 * ONE, 0, 0],
        diagonal([4 * Q32, 4 * Q32, Q32, Q32]),
    );
    let controller = |kp, ki, kd, out_min, out_max| Loop {
        gains: GainsQ16 { kp, ki, kd },
        out_min,
        out_max,
    };
    let state = AuvTick::new(
        filter,
        model,
        controller(32768, 655, 6554, -16384, 16384),
        controller(524288, 3277, 3277, -32768, 32767),
    );
    let fix = |x, y, setpoint| {
        let polar = crate::cordic::vector(x, y);
        Fix {
            measurement: [polar.magnitude as i32, polar.angle],
            setpoint,
        }
    };
    let goal = [20 * ONE, 10 * ONE];
    (
        state,
        [
            fix(20 * ONE, 10 * ONE, goal),
            fix(21 * ONE + ONE / 2, 9 * ONE, goal),
            fix(23 * ONE, 8 * ONE, [200 * ONE, -200 * ONE]),
        ],
    )
}
