//! `std/pid_q15.rc` (#2187): one step of the Q15 PID controller against
//! `recant_workloads::pid::PidQ15::step`, bit for bit, on R-MIR and PISA-T.
//! Every case is one step of a real `PidQ15` run, with the state before it
//! (the integrator and the previous measurement) and the state after it:
//! the first sample, a derivative step, both output saturations, both
//! integrator clamps, the clamp limit hit exactly and missed by one unit,
//! an integrator sum of exactly `-2^47`, outputs past `+-2^31` before the
//! saturation, half-up ties, output ranges that exclude 0 on both sides,
//! and random gains, ranges and signals. One more case starts from the
//! largest integrator of the domain, `2^31 - 1`, which no `PidQ15` run
//! reaches, with an integrator sum of `2^47 - 1`; a run reaches the
//! smallest one, `-2^31`. The cases are `recant test` run lines, forward
//! and backward on both engines, without and with `--opt`. The const
//! references of the module give the same values. Both directions stop
//! with SAssert on an input outside the domain, also on an integrator one
//! unit outside `-2^31..2^31`. The module is canonical, lint-clean and
//! documented, and erases nothing.

use crate::stdlib_fips::{Case, Program, erased, module};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use recant_workloads::pid::{GainsQ16, PidQ15, round_sat};

/// One step of a `PidQ15` run.
struct Step {
    cfg: [i32; 5],
    integ: i64,
    prev: Option<i16>,
    r: i16,
    y: i16,
    u: i16,
    next: i64,
}

impl Step {
    fn state(&self) -> (i32, u32) {
        self.prev.map_or((0, 0), |p| (i32::from(p), 1))
    }

    fn before(&self) -> Vec<Vec<u32>> {
        let (prev, seen) = self.state();
        vec![
            self.cfg.iter().map(|&w| w as u32).collect(),
            w64(self.integ),
            vec![prev as u32],
            vec![seen],
            vec![i32::from(self.r) as u32],
            vec![i32::from(self.y) as u32],
        ]
    }

    fn case(&self) -> Case {
        let mut before = self.before();
        let mut after = before.clone();
        before.extend([vec![0, 0], vec![0], vec![0], vec![0]]);
        after.extend([
            w64(self.next),
            vec![i32::from(self.y) as u32],
            vec![1],
            vec![i32::from(self.u) as u32],
        ]);
        (before, after)
    }
}

fn w64(v: i64) -> Vec<u32> {
    vec![v as u32, (v >> 32) as u32]
}

/// The steps of a new `PidQ15` with the gains `kp, ki, kd` and the range
/// `lo..=hi` on the inputs `(r, y)`.
fn run(k: [i32; 3], lo: i16, hi: i16, inputs: &[(i16, i16)]) -> Vec<Step> {
    let gains = GainsQ16 {
        kp: k[0],
        ki: k[1],
        kd: k[2],
    };
    let mut pid = PidQ15::new(gains, lo, hi);
    let mut prev = None;
    inputs
        .iter()
        .map(|&(r, y)| {
            let integ = pid.integrator();
            let u = pid.step(r, y);
            let step = Step {
                cfg: [k[0], k[1], k[2], i32::from(lo), i32::from(hi)],
                integ,
                prev,
                r,
                y,
                u,
                next: pid.integrator(),
            };
            prev = Some(y);
            step
        })
        .collect()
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

    fn q15(&mut self) -> i16 {
        self.next() as i16
    }
}

const MAX: i16 = i16::MAX;
const MIN: i16 = i16::MIN;

/// The edge runs, then random ones.
fn steps() -> Vec<Step> {
    let full = [(MAX, MIN); 3];
    let mut out = Vec::new();
    out.extend(run([262_144, 65_536, 0], MIN, MAX, &full));
    out.extend(run([262_144, 65_536, 0], MIN, MAX, &[(MIN, MAX); 3]));
    out.extend(run(
        [0, 65_536, 0],
        1000,
        3000,
        &[(100, 0), (-30_000, 0), (MAX, MIN), (0, 0)],
    ));
    out.extend(run(
        [0, 65_536, 0],
        -3000,
        -1000,
        &[(-100, 0), (30_000, 0), (MIN, MAX), (0, 0)],
    ));
    out.extend(run(
        [0, 0, 65_536],
        MIN,
        MAX,
        &[(0, 1000), (0, 1000), (0, -1000), (0, MAX), (0, MIN)],
    ));
    out.extend(run(
        [32_768, 0, 0],
        MIN,
        MAX,
        &[(1, 0), (-1, 0), (0, 1), (0, -1)],
    ));
    out.extend(run([0, 65_537, 0], -1, 1, &[(1, 0)]));
    out.extend(run([0, 65_536, 0], -1, 1, &[(1, 0)]));
    out.extend(run([0, 65_535, 0], -1, 1, &[(1, 0)]));
    out.extend(run([0, 65_537, 0], -1, 1, &[(-1, 0)]));
    out.extend(run([0, 65_536, 0], -1, 1, &[(-1, 0)]));
    out.extend(run(
        [i32::MAX, i32::MIN, i32::MAX],
        MIN,
        MAX,
        &[(0, MAX), (MAX, MIN), (MAX, MIN)],
    ));
    out.extend(run(
        [i32::MAX, i32::MAX, i32::MAX],
        MIN,
        MAX,
        &[(0, MIN), (MIN, MAX)],
    ));
    let mut g = Lcg(2187);
    for _ in 0..4 {
        let k = [g.next() as i32, g.next() as i32 >> 8, g.next() as i32 >> 4];
        let (a, b) = (g.q15(), g.q15());
        let inputs: Vec<(i16, i16)> = (0..6).map(|_| (g.q15(), g.q15())).collect();
        out.extend(run(k, a.min(b), a.max(b), &inputs));
    }
    out
}

/// The step from the largest integrator of the domain, `2^31 - 1`, with
/// the largest integrator sum, `2^47 - 1`. No `PidQ15` run reaches this
/// state: the output is `round_sat` of the integrator (`Kp` and `Kd` are
/// 0) and the next integrator is the upper clamp limit.
fn top() -> Step {
    let integ = (1 << 31) - 1;
    Step {
        cfg: [0, i32::MIN, 0, i32::from(MIN), i32::from(MAX)],
        integ,
        prev: None,
        r: MIN,
        y: MAX,
        u: round_sat(integ, MIN, MAX),
        next: i64::from(MAX) << 16,
    }
}

fn program() -> Program {
    let arrays = [
        ("cfg", "i32", 5),
        ("si", "i64", 1),
        ("sv", "i32", 1),
        ("ss", "u32", 1),
        ("rq", "i32", 1),
        ("yq", "i32", 1),
        ("ni", "i64", 1),
        ("nv", "i32", 1),
        ("nn", "u32", 1),
        ("uq", "i32", 1),
    ];
    let body = "  with {\n    let c: lib::PidQ15Cfg\n    c.kp ^= cfg[0]\n    c.ki ^= cfg[1]\n    c.kd ^= cfg[2]\n    c.out_min ^= cfg[3]\n    c.out_max ^= cfg[4]\n    let s: lib::PidQ15State\n    s.integ ^= si[0]\n    s.prev ^= sv[0]\n    s.seen ^= ss[0]\n    let ns: lib::PidQ15State\n    let v: i32 = 0\n    cant lib::pid_q15_step(&c, &s, &rq[0], &yq[0], &mut ns, &mut v)\n  } do {\n    ni[0] ^= ns.integ\n    nv[0] ^= ns.prev\n    nn[0] ^= ns.seen\n    uq[0] ^= v\n  }";
    Program::new("pid_q15.rc", &arrays, body)
}

/// The edges are where they should be: each saturation and clamp, the
/// clamp limit hit exactly and by one unit over, the sum of `-2^47`.
#[test]
fn stdlib_pid_q15_cases_reach_every_limit() {
    let steps = steps();
    let hi = |s: &Step| i64::from(s.cfg[4].max(0)) << 16;
    let lo = |s: &Step| i64::from(s.cfg[3].min(0)) << 16;
    assert!(steps.iter().any(|s| s.prev.is_none() && s.cfg[2] != 0));
    assert!(
        steps
            .iter()
            .any(|s| i32::from(s.u) == s.cfg[4] && s.cfg[4] == 32767)
    );
    assert!(
        steps
            .iter()
            .any(|s| i32::from(s.u) == s.cfg[3] && s.cfg[3] == -32768)
    );
    assert!(steps.iter().any(|s| s.next == hi(s) && hi(s) > 0));
    assert!(steps.iter().any(|s| s.next == lo(s) && lo(s) < 0));
    assert!(steps.iter().any(|s| s.cfg[3] > 0 && s.next == 0));
    assert!(steps.iter().any(|s| s.cfg[4] < 0 && s.next == 0));
    assert!(
        steps
            .iter()
            .any(|s| s.cfg[3] > 0 && i32::from(s.u) == s.cfg[3])
    );
    let raw = |s: &Step| s.integ + i64::from(s.cfg[1]) * i64::from(i32::from(s.r) - i32::from(s.y));
    assert!(steps.iter().any(|s| raw(s) == hi(s) + 1 && s.next == hi(s)));
    assert!(steps.iter().any(|s| raw(s) == hi(s) && s.next == hi(s)));
    assert!(steps.iter().any(|s| raw(s) == lo(s) - 1 && s.next == lo(s)));
    assert!(steps.iter().any(|s| raw(s) == -(1 << 47)));
    assert!(steps.iter().any(|s| s.integ == -(1 << 31)));
    let top = top();
    assert_eq!((top.integ, raw(&top)), ((1 << 31) - 1, (1 << 47) - 1));
    assert_eq!((top.u, top.next), (MAX, hi(&top)));
    let acc = |s: &Step| {
        let (prev, seen) = s.state();
        let dy = if seen == 1 {
            i64::from(s.y) - i64::from(prev)
        } else {
            0
        };
        i64::from(s.cfg[0]) * (i64::from(s.r) - i64::from(s.y)) + s.integ - i64::from(s.cfg[2]) * dy
            + 32768
    };
    assert!(steps.iter().any(|s| acc(s) >= 1 << 47));
    assert!(steps.iter().any(|s| acc(s) < -(1 << 47)));
    assert!(
        steps
            .iter()
            .any(|s| s.cfg[0] == 32_768 && s.r == -1 && s.y == 0 && s.u == 0)
    );
}

#[test]
fn stdlib_pid_q15_matches_recant_workloads_on_both_engines_with_and_without_opt() {
    let mut program = program();
    let mut cases: Vec<Case> = steps().iter().map(Step::case).collect();
    cases.push(top().case());
    program.expect(&cases);
    program.verify();
}

#[test]
fn stdlib_pid_q15_const_references_match_recant_workloads() {
    let mut source = "edition \"2027\"\nimport \"std/pid_q15.rc\" as lib\n".to_owned();
    for s in steps().into_iter().chain([top()]) {
        let (prev, seen) = s.state();
        source += &format!(
            "const assert lib::pid_q15_step_ref({:?}, {}, {prev}, {seen}, {}, {}) == ({}, {}, {})\n",
            s.cfg, s.integ, s.r, s.y, s.u, s.next, s.y
        );
    }
    source += "x: u32\nfn main() {\n  x ^= 1\n}\n";
    let file = Temp::with("std-pid-q15-consts.rc", &source);
    let result = recant(&["check", file.path().to_str().unwrap()]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

/// Each input outside the domain stops both directions with SAssert:
/// `out_min > out_max`, a limit, `r`, `y` or the previous measurement
/// outside Q15, `seen` 2, `seen` 0 with a nonzero previous measurement,
/// and an integrator outside `-2^31..2^31`: one unit outside each limit,
/// `+-2^48` and the two `i64` limits.
#[test]
fn stdlib_pid_q15_stops_outside_its_domain() {
    let program = program();
    let base = run([65_536, 0, 0], -100, 100, &[(5, 3), (5, 3)]).remove(1);
    assert_eq!((base.prev, base.u), (Some(3), 2));
    let good = base.before();
    let mut bad: Vec<Vec<Vec<u32>>> = Vec::new();
    let mut set = |at: usize, k: usize, w: u32| {
        let mut b = good.clone();
        b[at][k] = w;
        bad.push(b);
    };
    set(0, 3, 101);
    set(0, 3, (-32_769i32) as u32);
    set(0, 4, 32_768);
    set(4, 0, 32_768);
    set(5, 0, (-32_769i32) as u32);
    set(2, 0, 40_000);
    set(3, 0, 2);
    set(3, 0, 0);
    for integ in [
        1 << 31,
        -(1 << 31) - 1,
        1 << 48,
        -(1 << 48),
        i64::MAX,
        i64::MIN,
    ] {
        let mut b = good.clone();
        b[1] = w64(integ);
        bad.push(b);
    }
    for b in bad {
        let mut start = b;
        start.extend([vec![0, 0], vec![0], vec![0], vec![0]]);
        program.stops(&start, &[], "SAssert");
        program.stops(&start, &["--backward"], "SAssert");
    }
    let mut start = good;
    start.extend([vec![0, 0], vec![0], vec![0], vec![0]]);
    let out = program.round_trip(&start, &[]);
    assert!(out.lines().any(|l| l == "uq = [2]"), "{out}");
}

#[test]
fn stdlib_pid_q15_is_canonical_lint_clean_documented_and_erases_nothing() {
    let path = module("pid_q15.rc");
    for args in [
        vec!["doc", &path, "--check", "--deny-missing-docs"],
        vec!["lint", &path, "--json"],
        vec!["fmt", "--check", &path],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let source = std::fs::read_to_string(&path).unwrap();
    assert!(!source.contains("fn main") && !source.contains("// run:"));
    let procedures = erased(program().path());
    for name in ["pid_q15_step", "pid_q15_check", "main"] {
        assert!(procedures.iter().any(|(p, _)| p.contains(name)), "{name}");
    }
    assert!(
        procedures.iter().all(|(_, bits)| *bits == 0),
        "{procedures:?}"
    );
}
