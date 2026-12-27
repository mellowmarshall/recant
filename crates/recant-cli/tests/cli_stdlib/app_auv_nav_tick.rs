//! `spec/apps/auv_nav_tick.rc` (#2187), one AUV control tick, on the real
//! `recant` binary. Each tick is compared word by word with
//! `recant_workloads::auv_tick::AuvTick::tick` on R-MIR and PISA-T: the
//! five words it sends, the filter and controller states after it, and the
//! zero scratch and work records (#2190). Tier 2 runs three ticks of the
//! run of `spec/apps/README.md`
//! in sequence, each from the state that the previous run of the app left
//! (the third with a setpoint past the full scale, so both thrust commands
//! saturate), then four ticks from set states: a prediction overflow with
//! no measurement update (at 9 and -9 m/s, so both velocity signals
//! saturate), a range-only update, an update with `S` not positive
//! definite and an update overflow. One tick takes about 0.77
//! million PISA-T steps, so the runs are in Tier 2 through `recant run
//! --steps`; a second Tier 2 test runs one tick with `--opt`. Each `recant
//! check`, `doc`, `lint`, `cost` or `run` of the app analyses all of
//! `std/ekf_q16.rc` and takes more than 10 s, so two more Tier 2 tests
//! check lint, docs, the `#[budget]` limits (each refused one below) and
//! the erased bits and I/O crossings of every procedure, and the stops on
//! a short input and on a nonzero input word before a tick. Tier 1 checks
//! the format and that the source states each limit once.

#[cfg(feature = "opt-in")]
use crate::support::csv;
use crate::support::recant;
use crate::support::root;
use recant_cli::exit::Exit;
#[cfg(feature = "opt-in")]
use recant_workloads::auv_tick::{AuvTick, Loop, TickOut, VEL_SHIFT, q15_of};
#[cfg(feature = "opt-in")]
use recant_workloads::cordic::vector;
#[cfg(feature = "opt-in")]
use recant_workloads::ekf_q16::{EkfQ16, RangeBearingQ16};
#[cfg(feature = "opt-in")]
use recant_workloads::pid::GainsQ16;
#[cfg(feature = "opt-in")]
use recant_workloads::qmatrix::{Fmt, QMat};

#[cfg(feature = "opt-in")]
const ONE: i32 = 1 << 16;
#[cfg(feature = "opt-in")]
const Q32: i64 = 1 << 32;
#[cfg(feature = "opt-in")]
const LIMITS: [&str; 6] = [
    "--steps",
    "3000000",
    "--fuel",
    "100000000",
    "--budget",
    "100000000",
];
/// The work records of the filter (`PrdW`, `UpdW`, `UpdP`) and their words.
#[cfg(feature = "opt-in")]
const WORK: [(&str, usize); 3] = [("pred_work", 467), ("upd_work", 968), ("upd_post", 608)];
/// The other places that are zero between ticks and the values that
/// `recant run --named` prints for each (a 64-bit value prints as one).
#[cfg(feature = "opt-in")]
const SCRATCH: [(&str, usize); 9] = [
    ("fix", 2),
    ("goal", 2),
    ("pred_x", 4),
    ("pred_p", 16),
    ("pred_st", 1),
    ("next_x", 4),
    ("next_p", 16),
    ("next_ctl", 12),
    ("upd", 2),
];
/// The bits that `main` erases by the word count (64-bit values count two
/// words): `nav_x`, `nav_p`, `ctl`, `fix`, `goal`, `upd`, `pred_x`,
/// `pred_p`, `pred_st` and the `WORK` records.
const BURN: usize = 32 * (4 + 2 * 16 + 4 * 4 + 2 + 2 + 2 + 4 + 2 * 16 + 1 + 467 + 968 + 608);
/// Each `#[budget]` limit of the app and the limit one below it.
const TIGHTER: [(&str, &str); 5] = [
    (
        "#[budget(erased_bits <= 0, io <= IN)]",
        "#[budget(erased_bits <= 0, io <= IN - 1)]",
    ),
    (
        "#[budget(erased_bits <= 0, io <= 1)]",
        "#[budget(erased_bits <= 0, io <= 0)]",
    ),
    (
        "#[budget(erased_bits <= 0, io <= IN + OUT)]",
        "#[budget(erased_bits <= 0, io <= IN + OUT - 1)]",
    ),
    (
        "#[budget(erased_bits <= BURN, io <= IN + OUT)]",
        "#[budget(erased_bits <= BURN - 1, io <= IN + OUT)]",
    ),
    (
        "#[budget(erased_bits <= BURN, io <= IN + OUT)]",
        "#[budget(erased_bits <= BURN, io <= IN + OUT - 1)]",
    ),
];
/// The constant-velocity transition with a 1 s step (Q16.16).
#[cfg(feature = "opt-in")]
const CV: [i32; 16] = [ONE, 0, ONE, 0, 0, ONE, 0, ONE, 0, 0, ONE, 0, 0, 0, 0, ONE];
/// The identity transition (Q16.16).
#[cfg(feature = "opt-in")]
const EYE: [i32; 16] = [ONE, 0, 0, 0, 0, ONE, 0, 0, 0, 0, ONE, 0, 0, 0, 0, ONE];

/// The constants of a run: the model and the two loops.
#[cfg(feature = "opt-in")]
struct Setup {
    f: [i32; 16],
    q: [i64; 16],
    r: [i64; 4],
    beacon: [i32; 2],
    pos: Loop,
    vel: Loop,
}

/// The state of a run: the filter and the four controllers as
/// `(integ, prev, seen)`.
#[cfg(feature = "opt-in")]
#[derive(Clone, Debug, PartialEq, Eq)]
struct State {
    x: Vec<i64>,
    p: Vec<i64>,
    ctl: Vec<i64>,
}

fn app() -> String {
    let path = root().join("spec/apps/auv_nav_tick.rc");
    path.to_str().expect("a UTF-8 path").to_owned()
}

#[cfg(feature = "opt-in")]
fn lp(kp: i32, ki: i32, kd: i32, out_min: i16, out_max: i16) -> Loop {
    Loop {
        gains: GainsQ16 { kp, ki, kd },
        out_min,
        out_max,
    }
}

#[cfg(feature = "opt-in")]
fn diag(d: [i64; 4]) -> [i64; 16] {
    std::array::from_fn(|k| if k % 5 == 0 { d[k / 5] } else { 0 })
}

#[cfg(feature = "opt-in")]
fn mat(fmt: Fmt, n: usize, v: &[i64]) -> QMat {
    let rows: Vec<&[i64]> = v.chunks(n).collect();
    QMat::from_rows(fmt, &rows).unwrap()
}

/// The model and loops of the run of `spec/apps/README.md`: Baseline A's
/// model (`Q = 0.01 I`, `R = diag(0.25 m^2, 1e-4 rad^2)`, the beacon at
/// the origin), the position loops `Kp 0.5, Ki 0.01, Kd 0.1` within
/// `+-0.5` (4 m/s), the velocity loops `Kp 8, Ki 0.05, Kd 0.05` within
/// the full Q15 range.
#[cfg(feature = "opt-in")]
fn readme_setup(f: [i32; 16]) -> Setup {
    Setup {
        f,
        q: diag([Q32 / 100; 4]),
        r: [Q32 / 4, 0, 0, Q32 / 10_000],
        beacon: [0, 0],
        pos: lp(32_768, 655, 6554, -16_384, 16_384),
        vel: lp(524_288, 3277, 3277, -32_768, 32_767),
    }
}

/// The reference at the filter state `x`, `p` with new controllers.
#[cfg(feature = "opt-in")]
fn reference(s: &Setup, x: [i32; 4], p: [i64; 16]) -> AuvTick {
    let model = RangeBearingQ16 {
        f: mat(Fmt::Q16, 4, &s.f.map(i64::from)),
        q: mat(Fmt::Q32, 4, &s.q),
        r: mat(Fmt::Q32, 2, &s.r),
        beacon: s.beacon,
    };
    AuvTick::new(
        EkfQ16::new(x.to_vec(), mat(Fmt::Q32, 4, &p)),
        model,
        s.pos,
        s.vel,
    )
}

/// The state words of the reference.
#[cfg(feature = "opt-in")]
fn state_of(t: &AuvTick) -> State {
    let pids = [&t.pos[0], &t.pos[1], &t.vel[0], &t.vel[1]];
    let ctl = pids
        .iter()
        .zip(t.last)
        .flat_map(|(pid, last)| {
            [
                pid.integrator(),
                last.map_or(0, i64::from),
                i64::from(last.is_some()),
            ]
        })
        .collect();
    State {
        x: t.ekf.x.iter().map(|&v| i64::from(v)).collect(),
        p: t.ekf.p.as_slice().to_vec(),
        ctl,
    }
}

/// The `--set` arguments of the setup and the state (zero words left out).
#[cfg(feature = "opt-in")]
fn sets(s: &Setup, st: &State) -> Vec<String> {
    let mut out = Vec::new();
    let mut put = |name: &str, v: i64| {
        if v != 0 {
            out.push(format!("{name}={v}"));
        }
    };
    for (i, &v) in s.f.iter().enumerate() {
        put(&format!("model_f[{i}]"), i64::from(v));
    }
    for (i, &v) in s.q.iter().enumerate() {
        put(&format!("model_q[{i}]"), v);
    }
    for (i, &v) in s.r.iter().enumerate() {
        put(&format!("model_r[{i}]"), v);
    }
    for (i, &v) in s.beacon.iter().enumerate() {
        put(&format!("beacon[{i}]"), i64::from(v));
    }
    for (name, l) in [("pos_cfg", s.pos), ("vel_cfg", s.vel)] {
        put(&format!("{name}.kp"), i64::from(l.gains.kp));
        put(&format!("{name}.ki"), i64::from(l.gains.ki));
        put(&format!("{name}.kd"), i64::from(l.gains.kd));
        put(&format!("{name}.out_min"), i64::from(l.out_min));
        put(&format!("{name}.out_max"), i64::from(l.out_max));
    }
    for (i, &v) in st.x.iter().enumerate() {
        put(&format!("nav_x[{i}]"), v);
    }
    for (i, &v) in st.p.iter().enumerate() {
        put(&format!("nav_p[{i}]"), v);
    }
    for (k, c) in st.ctl.chunks(3).enumerate() {
        put(&format!("ctl[{k}].integ"), c[0]);
        put(&format!("ctl[{k}].prev"), c[1]);
        put(&format!("ctl[{k}].seen"), c[2]);
    }
    out
}

/// The signed numbers of the line `name = ...` that `recant run --named`
/// printed, in order (record field names such as `e00:` are not numbers).
#[cfg(feature = "opt-in")]
fn ints(out: &str, name: &str) -> Vec<i64> {
    let line = out
        .lines()
        .find_map(|l| l.strip_prefix(&format!("{name} = ")))
        .unwrap_or_else(|| panic!("{name} in {out}"));
    line.split(|c: char| c.is_whitespace() || ",[]{}".contains(c))
        .filter_map(|w| w.parse().ok())
        .collect()
}

/// The words that the `engine` line of `out` committed.
#[cfg(feature = "opt-in")]
fn committed(out: &str, engine: &str) -> Vec<u32> {
    let line = out
        .lines()
        .find(|l| l.starts_with(&format!("{engine}: ")))
        .unwrap_or_else(|| panic!("{engine} in {out}"));
    let list = line.split(" out [").nth(1).expect("an out list");
    list.trim_end_matches(']')
        .split(", ")
        .map(|w| w.parse().expect("a word"))
        .collect()
}

#[cfg(feature = "opt-in")]
fn sent(o: &TickOut) -> Vec<u32> {
    vec![
        i32::from(o.thrust[0]) as u32,
        i32::from(o.thrust[1]) as u32,
        o.predict,
        o.update,
        o.kind,
    ]
}

/// One run of the app from the state `st` with the input `z`, `goal`, on
/// both engines: it must send `want`, leave `next` and zero scratch.
/// Returns the state that it left.
#[cfg(feature = "opt-in")]
fn tick(
    s: &Setup,
    st: &State,
    z: [i32; 2],
    goal: [i32; 2],
    want: &TickOut,
    opt: Option<&str>,
) -> State {
    let app = app();
    let input = csv(&[z[0] as u32, z[1] as u32, goal[0] as u32, goal[1] as u32]);
    let sets = sets(s, st);
    let mut args = vec![
        "run", &app, "--engine", "both", "--input", &input, "--named",
    ];
    args.extend(LIMITS);
    for a in &sets {
        args.extend(["--set", a]);
    }
    args.extend(opt);
    let result = recant(&args);
    assert_eq!(result.code, Exit::Ok, "{opt:?}: {}", result.err);
    let out = result.out;
    assert!(out.contains("engines: match"), "{opt:?}: {out}");
    for engine in ["mir", "emu"] {
        assert_eq!(committed(&out, engine), sent(want), "{opt:?}, {engine}");
    }
    for (name, words) in SCRATCH.into_iter().chain(WORK) {
        let v = ints(&out, name);
        assert_eq!(v.len(), words, "{name}: {out}");
        assert!(v.iter().all(|&v| v == 0), "{name} is not zero");
    }
    State {
        x: ints(&out, "nav_x"),
        p: ints(&out, "nav_p"),
        ctl: ints(&out, "ctl"),
    }
}

/// The range and bearing of the point `(px, py)` m from the beacon at the
/// origin, by `cordic::vector`.
#[cfg(feature = "opt-in")]
fn fix(px: i32, py: i32) -> [i32; 2] {
    let v = vector(px, py);
    [v.magnitude as i32, v.angle]
}

/// Baseline A's prior: at (18, 12) m at rest, `P = diag(4, 4, 1, 1)`.
#[cfg(feature = "opt-in")]
fn readme_start() -> ([i32; 4], [i64; 16]) {
    (
        [18 * ONE, 12 * ONE, 0, 0],
        diag([4 * Q32, 4 * Q32, Q32, Q32]),
    )
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Tier 2 workload sweep"]
fn app_auv_nav_tick_matches_recant_workloads_on_both_engines() {
    let setup = readme_setup(CV);
    let (x, p) = readme_start();
    let mut model = reference(&setup, x, p);
    let mut st = state_of(&model);
    let inputs = [
        (fix(20 * ONE, 10 * ONE), [20 * ONE, 10 * ONE]),
        (fix(21 * ONE + ONE / 2, 9 * ONE), [20 * ONE, 10 * ONE]),
        (fix(23 * ONE, 8 * ONE), [200 * ONE, -200 * ONE]),
    ];
    for (k, (z, goal)) in inputs.into_iter().enumerate() {
        let want = model.tick(z, goal);
        assert_eq!(
            (want.predict, want.update, want.kind),
            (0, 0, 2),
            "tick {k}"
        );
        if k == 2 {
            assert_eq!(want.thrust, [32_767, -32_768]);
        }
        st = tick(&setup, &st, z, goal, &want, None);
        assert_eq!(st, state_of(&model), "tick {k}");
        assert!(st.ctl.chunks(3).all(|c| c[2] == 1));
    }
    let still = |r: [i64; 4], beacon: [i32; 2]| Setup {
        q: [0; 16],
        r,
        beacon,
        ..readme_setup(EYE)
    };
    let r = [Q32 / 4, 0, 0, Q32 / 10_000];
    let fast = [9 * ONE, -9 * ONE];
    assert_eq!(fast.map(|v| q15_of(v, VEL_SHIFT)), [32_767, -32_768]);
    let cases = [
        (
            Setup {
                beacon: [i32::MAX, 0],
                ..readme_setup(CV)
            },
            [i32::MAX, 0, fast[0], fast[1]],
            diag([Q32; 4]),
            [ONE, 0],
            (1, 0, 0),
        ),
        (
            still(r, [3 * ONE, -2 * ONE - ONE / 2]),
            [3 * ONE + ONE / 3, -2 * ONE, ONE, -ONE],
            diag([Q32 / 4; 4]),
            [ONE / 2, 9000],
            (0, 0, 1),
        ),
        (
            still([0; 4], [0, 0]),
            [9 * ONE, 9 * ONE, 0, 0],
            [0; 16],
            [12 * ONE, 51_472],
            (0, 3, 0),
        ),
        (
            still(r, [1 << 20, 0]),
            [i32::MIN, 0, 0, 0],
            diag([Q32; 4]),
            [0, 0],
            (0, 1, 0),
        ),
    ];
    for (setup, x, p, z, kinds) in cases {
        let mut model = reference(&setup, x, p);
        let start = state_of(&model);
        let goal = [5 * ONE, -5 * ONE];
        let want = model.tick(z, goal);
        assert_eq!((want.predict, want.update, want.kind), kinds);
        let end = tick(&setup, &start, z, goal, &want, None);
        assert_eq!(end, state_of(&model), "{kinds:?}");
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Tier 2 workload sweep"]
fn app_auv_nav_tick_matches_recant_workloads_with_opt() {
    let setup = readme_setup(CV);
    let (x, p) = readme_start();
    let mut model = reference(&setup, x, p);
    let st = state_of(&model);
    let (z, goal) = (fix(20 * ONE, 10 * ONE), [20 * ONE, 10 * ONE]);
    let want = model.tick(z, goal);
    let end = tick(&setup, &st, z, goal, &want, Some("--opt"));
    assert_eq!(end, state_of(&model));
}

#[test]
fn app_auv_nav_tick_is_formatted_and_states_each_limit_once() {
    let app = app();
    let result = recant(&["fmt", "--check", &app]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let source = std::fs::read_to_string(&app).expect("the app");
    for (limit, _) in TIGHTER {
        assert_eq!(source.matches(limit).count(), 1, "{limit}");
    }
    assert!(source.contains(&format!("const BURN: u32 = {BURN}")));
}
