//! The signed derived forms of issue #938 on the machines: the forms
//! `<$`, `<=$`, `>$`, `>=$` and `>>$` (every shift count 0..=31) on the
//! two's-complement corners, and `scoped/pid_struct.rc`, the signed PID
//! controller in closed loop with Baseline A's plant, against
//! `recant_workloads::pid::PidQ15::step` bit for bit. Every start runs
//! forward on the R-MIR interpreter and on the PISA-T emulator to the same
//! result, and backward on both to the exact start; opt-in, the same
//! starts run on core.bend's own `exec` in Bend 2, forward and backward.

use crate::stdlib::Kernel;
use crate::support::example;
use recant_ast::runs::{Outcome, runs};
use recant_workloads::pid::{GainsQ16, PidQ15};

/// The corner words: i32::MIN, i32::MIN + 1, -1, 0, 1, i32::MAX - 1 and
/// i32::MAX.
const CORNERS: [i32; 7] = [i32::MIN, i32::MIN + 1, -1, 0, 1, i32::MAX - 1, i32::MAX];

/// A program whose `main` writes every signed form of `a` and `b`: the
/// words a, b, lt, le, gt, ge, then s0..s31 = a >>$ 0..31.
fn forms() -> String {
    let mut s = String::from("a b lt le gt ge");
    (0..32).for_each(|k| s += &format!(" s{k}"));
    s += "\nprocedure main\n  lt ^= a <$ b;\n  le ^= a <=$ b;\n  gt ^= a >$ b;\n  ge ^= a >=$ b";
    (0..32).for_each(|k| s += &format!(";\n  s{k} ^= a >>$ {k}"));
    s + "\n"
}

/// The start of [`forms`] from a and b.
fn forms_start(a: i32, b: i32) -> Vec<u32> {
    [vec![a as u32, b as u32], vec![0; 36]].concat()
}

/// The i32 results of [`forms`] from a and b.
fn forms_model(a: i32, b: i32) -> Vec<u32> {
    let mut w = vec![
        a as u32,
        b as u32,
        u32::from(a < b),
        u32::from(a <= b),
        u32::from(a > b),
        u32::from(a >= b),
    ];
    w.extend((0..32).map(|k| (a >> k) as u32));
    w
}

#[test]
fn signed_forms_give_the_i32_results_on_every_corner_both_ways_on_both_engines() {
    let k = Kernel::of("signed forms", &forms(), 0, 4, 0);
    assert_eq!(k.vars(), 38);
    for &a in &CORNERS {
        for &b in &CORNERS {
            let end = k.both_ways(&forms_start(a, b));
            assert_eq!(end, forms_model(a, b), "{a} {b}");
        }
    }
}

// ---------------------------------------------------------------- PID

/// Baseline A's `pid` gains Kp, Ki, Kd, Q16.16 (recant-cli's
/// `scorecard_entry_pid::PID_GAINS_Q16`, pinned there to the firmware).
const BASELINE_A_GAINS: [i32; 3] = [32_768, 8_192, 16_384];
/// Baseline A's setpoint: 0.5, then -0.25 from sample 16.
const BASELINE_A_SETPOINTS: [(usize, i16); 2] = [(0, 16_384), (16, -8_192)];
/// Baseline A's integrator after the last sample (2^-31 units;
/// `scorecard_entry_pid::BASELINE_A_PID_FINAL_INTEG`).
const BASELINE_A_FINAL_INTEG: i64 = -583_499_776;
/// The plant: `y[n+1] = y[n] + (u[n] - y[n]) >> PLANT_SHIFT`.
const PLANT_SHIFT: u32 = 3;
/// The samples of `pid_struct.rc`'s loop.
const SAMPLES: usize = 32;
/// The words before `pid_struct.rc`'s data memory: g, st, ten slots.
const PID_VARS: usize = 15;

/// One closed-loop run of the controller.
struct Loop {
    gains: [i32; 3],
    /// The `step(setpoint, measurement)` calls before the loop, which give
    /// the controller its start state.
    warm: &'static [(i16, i16)],
    /// The setpoint steps: from sample `n` on, the value.
    setpoints: &'static [(usize, i16)],
    /// y[0].
    y0: i16,
}

/// The three runs of `pid_struct.rc`'s run lines.
const LOOPS: [Loop; 3] = [
    // Baseline A's 32-sample closed loop from a new controller
    Loop {
        gains: BASELINE_A_GAINS,
        warm: &[],
        setpoints: &BASELINE_A_SETPOINTS,
        y0: 0,
    },
    // four steps of e = 32767 at Ki = 0.25 leave the integrator at exactly
    // 32767 << 16; then small errors near the top clamp it and saturate u
    Loop {
        gains: [16_384, 16_384, 0],
        warm: &[(32_767, 0); 4],
        setpoints: &[
            (0, 32_762),
            (6, 32_763),
            (12, 32_759),
            (16, 32_761),
            (24, 32_763),
        ],
        y0: 32_760,
    },
    // negative setpoints and measurements, negative Ki and Kd
    Loop {
        gains: [49_152, -4_096, -8_192],
        warm: &[],
        setpoints: &[(0, -30_000), (8, 12_000), (16, -1), (24, 0)],
        y0: -20_000,
    },
];

/// The sign-extended word of a Q15 value.
fn q(v: i16) -> u32 {
    i32::from(v) as u32
}

/// The integrator as a word; it must fit (the kernel's domain).
fn integ_word(i: i64) -> u32 {
    i32::try_from(i).expect("the integrator fits a word") as u32
}

impl Loop {
    fn setpoint(&self, n: usize) -> i16 {
        let at = self.setpoints.iter().rev().find(|&&(from, _)| n >= from);
        at.map_or(0, |&(_, r)| r)
    }

    /// The start store of `pid_struct.rc` and the result `PidQ15::step`
    /// gives for it, each sample's output fed through the plant, with the
    /// outputs and the clamp excesses.
    fn golden(&self) -> (Vec<u32>, Vec<u32>, Vec<i16>, Vec<i64>) {
        let [kp, ki, kd] = self.gains;
        let mut pid = PidQ15::new(GainsQ16 { kp, ki, kd }, i16::MIN, i16::MAX);
        self.warm.iter().for_each(|&(r, y)| _ = pid.step(r, y));
        let prev0 = self.warm.last().map_or(self.y0, |&(_, y)| y);
        let gains = [kp as u32, ki as u32, kd as u32];
        let head = |integ: i64, prev: i16| {
            let mut w = [&gains[..], &[integ_word(integ), q(prev)]].concat();
            w.resize(PID_VARS, 0);
            w
        };
        let start_integ = pid.integrator();
        let sp: Vec<u32> = (0..SAMPLES).map(|n| q(self.setpoint(n))).collect();
        let (mut meas, mut out, mut prevs, mut excess) = (vec![self.y0], vec![], vec![], vec![]);
        let mut prev = prev0;
        for n in 0..SAMPLES {
            let (r, y) = (self.setpoint(n), meas[n]);
            let before = pid.integrator();
            let u = pid.step(r, y);
            let raw = before + i64::from(ki) * (i64::from(r) - i64::from(y));
            excess.push(raw - pid.integrator());
            out.push(u);
            prevs.push(prev);
            prev = y;
            let step = (i32::from(u) - i32::from(y)) >> PLANT_SHIFT;
            meas.push(i16::try_from(i32::from(y) + step).expect("the plant stays Q15"));
        }
        let qs = |v: &[i16]| v.iter().map(|&x| q(x)).collect::<Vec<u32>>();
        let mut start = head(start_integ, prev0);
        start.extend(&sp);
        start.extend(qs(&meas[..1]));
        start.resize(PID_VARS + 5 * SAMPLES + 1, 0);
        let mut end = head(pid.integrator(), prev);
        end.extend(&sp);
        end.extend(qs(&meas));
        end.extend(qs(&out));
        end.extend(qs(&prevs));
        end.extend(excess.iter().map(|&e| integ_word(e)));
        (start, end, out, excess)
    }
}

#[test]
fn pid_struct_runs_baseline_a_closed_loop_bit_exact_against_pid_q15() {
    let k = Kernel::new("pid_struct.rc", 161, 4, 31);
    assert_eq!(k.vars(), PID_VARS);
    let src = example("scoped/pid_struct.rc");
    let lines = runs(&src).expect("run lines");
    assert_eq!(lines.len(), LOOPS.len(), "one run line per loop");
    for (i, (l, line)) in LOOPS.iter().zip(&lines).enumerate() {
        let (start, want, out, excess) = l.golden();
        assert_eq!(k.both_ways(&start), want, "loop {i}");
        // the run line states exactly PidQ15's loop
        assert_eq!(line.start, start, "loop {i}: run line start");
        assert_eq!(line.want, Outcome::Ok(want.clone()), "loop {i}: run line");
        assert_eq!(
            line.budget, 31,
            "loop {i}: one iteration per sample past the first"
        );
        let saturated = out.iter().filter(|&&u| u == i16::MAX).count();
        let clamped = excess.iter().filter(|&&e| e != 0).count();
        match i {
            0 => {
                assert_eq!(want[3] as i32, BASELINE_A_FINAL_INTEG as i32);
                assert!(out.iter().any(|&u| u < 0), "negative outputs");
                assert_eq!((saturated, clamped), (0, 0));
            }
            1 => assert_eq!((saturated, clamped), (29, 24), "{out:?} {excess:?}"),
            _ => assert!(out.iter().filter(|&&u| u < 0).count() > 10, "{out:?}"),
        }
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn signed_forms_and_pid_struct_hold_on_core_bend_forward_and_backward() {
    use recant_ast::corebend::Exec;
    use recant_ast::corebend::exec_all;
    let mut execs = Vec::new();
    let mut add = |src: &str, start: Vec<u32>, want: Vec<u32>, budget: u32| {
        let t =
            recant_ast::lower::lower(&recant_syntax::parse(src).expect("parses")).expect("lowers");
        let x = Exec {
            procs: t.procs,
            prog: t.prog,
            inverse: false,
            and_back: true,
            fuel: 4,
            budget,
            start,
            vars: t.vars,
        };
        execs.push((want, x));
    };
    let pid = example("scoped/pid_struct.rc");
    for l in &LOOPS {
        let (start, want, ..) = l.golden();
        add(&pid, start, want, 31);
    }
    let f = forms();
    for &a in &CORNERS {
        for &b in &CORNERS {
            add(&f, forms_start(a, b), forms_model(a, b), 0);
        }
    }
    let root = crate::support::examples_dir().join("../../..");
    let core = std::fs::read_to_string(root.join("spec/core/core.bend")).expect("core.bend");
    let runs: Vec<Exec> = execs.iter().map(|(_, x)| x.clone()).collect();
    let got = exec_all(&core, &runs, "recant-cli-signed-bend").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(got.len(), execs.len());
    for ((want, x), got) in execs.iter().zip(&got) {
        let name = format!("{:x?}", &x.start[..2]);
        assert_eq!(got[0], Outcome::Ok(want.clone()), "{name}: forward");
        assert_eq!(got[1], Outcome::Ok(x.start.clone()), "{name}: backward");
    }
}
