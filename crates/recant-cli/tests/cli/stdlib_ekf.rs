//! `std/ekf_q16.rc` (#2022): the 4-state Q16.16 / Q32.32 EKF against
//! `recant_workloads::ekf_q16` on R-MIR and PISA-T, without and with
//! `--opt`: the module's prediction run lines, generated predictions
//! (`recant test`), and updates by `recant run --steps` with round trips,
//! as one update takes about 1.25 million PISA-T steps, above the run-line
//! limit; random and edge inputs, every status and every update kind; zero
//! erasure. Tier 2 also checks the forward-work forms
//! `ekf_q16_predict_work` and `ekf_q16_update_work` (#2190) on the same
//! vectors: their outputs are those of the zero-erasure forms, and
//! `recant` of a call returns the outputs and the work records to zero.

#[cfg(feature = "opt-in")]
use crate::stdlib_fips::Case;
use crate::stdlib_fips::{Program, erased, field, module};
use crate::support::recant;
use recant_ast::runs::{Outcome, runs};
use recant_cli::exit::Exit;
use recant_workloads::cordic::vector;
use recant_workloads::ekf_q16::{EkfQ16, RangeBearingQ16};
use recant_workloads::q16::Q16Error;
use recant_workloads::qgemm::Lcg;
use recant_workloads::qmatrix::{Fmt, QMat};

const ONE: i32 = 1 << 16;
const Q32: i64 = 1 << 32;
/// The constant-velocity transition with a 1 s step (Q16.16).
const CV: [i32; 16] = [ONE, 0, ONE, 0, 0, ONE, 0, ONE, 0, 0, ONE, 0, 0, 0, 0, ONE];
/// The update cases of one program run.
const CASES: usize = 8;
/// The lines of a program loop that XOR case `k`'s update inputs into
/// `x`, `r`, `p`, `b` and `z`.
const COPY: &str = "    for i in 0..4 {\n      x[i] ^= xs[(k << 2) + i]\n      r[i] ^= rs[(k << 2) + i]\n    }\n    for i in 0..16 {\n      p[i] ^= ps[(k << 4) + i]\n    }\n    for i in 0..2 {\n      b[i] ^= bs[(k << 1) + i]\n      z[i] ^= zs[(k << 1) + i]\n    }\n";
/// `ekf_q16_predict_work` into `nx`, `np`, `st` and the zero record `w`,
/// the outputs copied into `wx`, `wp`, `wst`, the call uncomputed (the
/// `delocal` stops with SAssert unless `w` is zero again), then
/// `ekf_q16_predict` into `nx`, `np`, `st`.
#[cfg(feature = "opt-in")]
const PREDICT_WORK: &str = "  local w: lib::PrdW {\n    cant lib::ekf_q16_predict_work(&mut nx, &mut np, &x, &p, &f, &q, &mut st[0], &mut w)\n    for i in 0..4 {\n      wx[i] ^= nx[i]\n    }\n    for i in 0..16 {\n      wp[i] ^= np[i]\n    }\n    wst[0] ^= st[0]\n    recant lib::ekf_q16_predict_work(&mut nx, &mut np, &x, &p, &f, &q, &mut st[0], &mut w)\n  } delocal w\n  cant lib::ekf_q16_predict(&mut nx, &mut np, &x, &p, &f, &q, &mut st[0])";
/// The call of the update's forward-work form on the zero records `w`, `wq`.
#[cfg(feature = "opt-in")]
const UPDATE_WORK: &str = "lib::ekf_q16_update_work(&mut nx, &mut np, &x, &p, &r, &b, &z, &mut st[0], &mut st[1], &mut w, &mut wq)";

/// A prediction's inputs.
struct Pred {
    x: [i32; 4],
    p: [i64; 16],
    f: [i32; 16],
    q: [i64; 16],
}

/// An update's inputs.
struct Upd {
    x: [i32; 4],
    p: [i64; 16],
    r: [i64; 4],
    b: [i32; 2],
    z: [i32; 2],
}

fn mat(fmt: Fmt, n: usize, v: &[i64]) -> QMat {
    let rows: Vec<&[i64]> = v.chunks(n).collect();
    QMat::from_rows(fmt, &rows).unwrap()
}

fn w32(v: &[i32]) -> Vec<u32> {
    v.iter().map(|&a| a as u32).collect()
}

fn w64(v: &[i64]) -> Vec<u32> {
    v.iter()
        .flat_map(|&a| [a as u32, (a >> 32) as u32])
        .collect()
}

fn code(e: Q16Error) -> u32 {
    match e {
        Q16Error::Overflow => 1,
        Q16Error::DivisionByZero => 2,
        Q16Error::NotPositiveDefinite => 3,
    }
}

fn diag(d: [i64; 4]) -> [i64; 16] {
    std::array::from_fn(|k| if k % 5 == 0 { d[k / 5] } else { 0 })
}

/// `EkfQ16::predict`: the state after it and its status.
fn predict(c: &Pred) -> (Vec<i32>, Vec<i64>, u32) {
    let m = RangeBearingQ16 {
        f: mat(Fmt::Q16, 4, &c.f.map(i64::from)),
        q: mat(Fmt::Q32, 4, &c.q),
        r: QMat::zeros(2, 2, Fmt::Q32),
        beacon: [0, 0],
    };
    let mut e = EkfQ16::new(c.x.to_vec(), mat(Fmt::Q32, 4, &c.p));
    let status = e.predict(&m).err().map_or(0, code);
    (e.x, e.p.as_slice().to_vec(), status)
}

/// `EkfQ16::update`: the state after it, its status and its kind (0 no
/// update, 1 range, 2 range and bearing).
fn update(c: &Upd) -> (Vec<i32>, Vec<i64>, [u32; 2]) {
    let m = RangeBearingQ16 {
        f: QMat::identity(4, Fmt::Q16),
        q: QMat::zeros(4, 4, Fmt::Q32),
        r: mat(Fmt::Q32, 2, &c.r),
        beacon: c.b,
    };
    let mut e = EkfQ16::new(c.x.to_vec(), mat(Fmt::Q32, 4, &c.p));
    let out = match e.update(&m, &c.z) {
        Ok(u) => [0, u32::from(u.range_used) + u32::from(u.bearing_used)],
        Err(er) => [code(er), 0],
    };
    (e.x, e.p.as_slice().to_vec(), out)
}

/// A symmetric positive definite matrix `A A^T + s^2 I` with `|A| < s`.
fn spd(g: &mut Lcg, s: i64) -> [i64; 16] {
    let a: Vec<i64> = (0..16)
        .map(|_| i64::from(g.next_i16()) * s / 32768)
        .collect();
    std::array::from_fn(|k| {
        let (i, j) = (k / 4, k % 4);
        let dot: i64 = (0..4).map(|t| a[4 * i + t] * a[4 * j + t]).sum();
        dot + if i == j { s * s } else { 0 }
    })
}

fn predictions() -> Vec<Pred> {
    let mut g = Lcg(2022);
    let mut out = vec![
        Pred {
            x: [18 * ONE, 12 * ONE, 0, 0],
            p: diag([4 * Q32, 4 * Q32, Q32, Q32]),
            f: CV,
            q: diag([Q32 / 100; 4]),
        },
        Pred {
            x: [i32::MAX, 0, ONE, 0],
            p: diag([Q32; 4]),
            f: CV,
            q: diag([0; 4]),
        },
        Pred {
            x: [ONE / 2, -ONE / 2, 3 * ONE / 2, -3 * ONE / 2],
            p: diag([i64::MAX; 4]),
            f: CV,
            q: diag([0; 4]),
        },
        Pred {
            x: [32768, -32768, 98304, -98304],
            p: std::array::from_fn(|k| if k % 2 == 0 { 1 << 31 } else { -(1 << 31) }),
            f: [1; 16],
            q: diag([i64::MAX; 4]),
        },
    ];
    for k in 0..4 {
        let wide = k % 2 == 1;
        let s = if wide { 1 << 30 } else { 1 << 20 };
        out.push(Pred {
            x: std::array::from_fn(|_| g.next_u32() as i32 >> if wide { 0 } else { 8 }),
            p: spd(&mut g, s),
            f: std::array::from_fn(|_| i32::from(g.next_i16()) * if wide { 64 } else { 4 }),
            q: std::array::from_fn(|_| i64::from(g.next_u32() >> 4)),
        });
    }
    out
}

/// Baseline A's first update (its target moved to `(21, 9.5)` m), then the
/// edges: the bearing angle across
/// `PI`, range only below 1 m, the estimate on the beacon, a one-LSB range,
/// `S` not positive definite, an offset overflow and a bearing row that
/// does not fit.
fn updates() -> Vec<Upd> {
    let mut g = Lcg(46);
    let r = [Q32 / 4, 0, 0, Q32 / 10_000];
    let (x, p, _) = predict(&predictions()[0]);
    let z = vector(21 * ONE, 19 * ONE / 2);
    vec![
        Upd {
            x: x.try_into().unwrap(),
            p: p.try_into().unwrap(),
            r,
            b: [0, 0],
            z: [z.magnitude as i32, z.angle],
        },
        Upd {
            x: [-40 * ONE, ONE / 1000, ONE, 0],
            p: spd(&mut g, 1 << 18),
            r,
            b: [0, 0],
            z: [40 * ONE, -205_000],
        },
        Upd {
            x: [3 * ONE + ONE / 3, -2 * ONE, ONE, -ONE],
            p: spd(&mut g, 1 << 17),
            r,
            b: [3 * ONE, -2 * ONE - ONE / 2],
            z: [ONE / 2, 9_000],
        },
        Upd {
            x: [5 * ONE, 7 * ONE, ONE, ONE],
            p: spd(&mut g, 1 << 16),
            r,
            b: [5 * ONE, 7 * ONE],
            z: [ONE, 0],
        },
        Upd {
            x: [-ONE + 1, 4 * ONE, 0, 0],
            p: diag([Q32; 4]),
            r: [1, 0, 0, 1],
            b: [-ONE, 4 * ONE],
            z: [0, 0],
        },
        Upd {
            x: [9 * ONE, 9 * ONE, 0, 0],
            p: [0; 16],
            r: [0, 0, 0, 0],
            b: [0, 0],
            z: [12 * ONE, 51_472],
        },
        Upd {
            x: [i32::MIN, 0, 0, 0],
            p: diag([Q32; 4]),
            r,
            b: [1 << 20, 0],
            z: [0, 0],
        },
        Upd {
            x: [ONE, 0, 0, 0],
            p: diag([Q32, i64::MAX - Q32 + 1, Q32, Q32]),
            r: [Q32 / 4, 0, 0, Q32],
            b: [0, 0],
            z: [ONE, 0],
        },
    ]
}

fn run_lines_pass(opt: Option<&str>) {
    let path = module("ekf_q16.rc");
    let mut args = vec!["test", &path, "--engine", "both"];
    args.extend(opt);
    let result = recant(&args);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert!(
        result.out.contains("3/3 vectors passed (0 failed)"),
        "{result:?}"
    );
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Tier 2 workload sweep"]
fn stdlib_ekf_run_lines_pass_with_opt_on_both_engines() {
    run_lines_pass(Some("--opt"));
}

/// The forward-work forms on the vectors of the zero-erasure tests: the
/// eight predictions as `recant test` run lines (forward and backward),
/// the eight updates by `recant run --steps` with a round trip, on both
/// engines. Each gives the outputs of the zero-erasure form and of
/// `recant_workloads`, and `recant` of the call returns the outputs and the
/// work records to zero. The zero-erasure tests run the same forward
/// procedures (`prd_fwd`, `upd_fwd`) with `--opt`.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Tier 2 workload sweep"]
fn stdlib_ekf_work_forms_match_and_return_to_zero_on_both_engines() {
    let arrays = [
        ("x", "i32", 4),
        ("p", "i64", 16),
        ("f", "i32", 16),
        ("q", "i64", 16),
        ("nx", "i32", 4),
        ("np", "i64", 16),
        ("st", "u32", 1),
        ("wx", "i32", 4),
        ("wp", "i64", 16),
        ("wst", "u32", 1),
    ];
    let mut program = Program::new("ekf_q16.rc", &arrays, PREDICT_WORK);
    let cases: Vec<Case> = predictions()
        .iter()
        .map(|c| {
            let (x, p, status) = predict(c);
            let inputs = vec![w32(&c.x), w64(&c.p), w32(&c.f), w64(&c.q)];
            let out = [w32(&x), w64(&p), vec![status]];
            let mut before = inputs.clone();
            before.extend([vec![0; 4], vec![0; 32], vec![0]]);
            before.extend([vec![0; 4], vec![0; 32], vec![0]]);
            let mut after = inputs;
            after.extend(out.clone());
            after.extend(out);
            (before, after)
        })
        .collect();
    program.expect(&cases);
    let result = recant(&["test", program.path(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let passed = format!("{n}/{n} vectors passed (0 failed)", n = cases.len());
    assert!(result.out.contains(&passed), "{result:?}");
    run_update_work(&updates());
}

/// `cases` in one program: each by `ekf_q16_update_work` on zero `UpdW`
/// and `UpdP` records, its outputs copied into `rx`, `rp`, `rst` and the
/// call uncomputed (each `delocal` stops with SAssert unless its record is
/// zero again), then by `ekf_q16_update` into `ex`, `ep`, `est`. Both must
/// be `EkfQ16::update`, on both engines, with a round trip.
#[cfg(feature = "opt-in")]
fn run_update_work(cases: &[Upd]) {
    let n = cases.len();
    let arrays = [
        ("xs", "i32", 4 * n),
        ("ps", "i64", 16 * n),
        ("rs", "i64", 4 * n),
        ("bs", "i32", 2 * n),
        ("zs", "i32", 2 * n),
        ("rx", "i32", 4 * n),
        ("rp", "i64", 16 * n),
        ("rst", "u32", 2 * n),
        ("ex", "i32", 4 * n),
        ("ep", "i64", 16 * n),
        ("est", "u32", 2 * n),
        ("x", "i32", 4),
        ("p", "i64", 16),
        ("r", "i64", 4),
        ("b", "i32", 2),
        ("z", "i32", 2),
        ("nx", "i32", 4),
        ("np", "i64", 16),
        ("st", "u32", 2),
    ];
    let body = format!(
        "  for k in 0..{n} {{\n{COPY}    local w: lib::UpdW {{\n      local wq: lib::UpdP {{\n        cant {UPDATE_WORK}\n        for i in 0..4 {{\n          rx[(k << 2) + i] ^= nx[i]\n        }}\n        for i in 0..16 {{\n          rp[(k << 4) + i] ^= np[i]\n        }}\n        rst[k << 1] ^= st[0]\n        rst[(k << 1) + 1] ^= st[1]\n        recant {UPDATE_WORK}\n      }} delocal wq\n    }} delocal w\n    cant lib::ekf_q16_update(&mut nx, &mut np, &x, &p, &r, &b, &z, &mut st[0], &mut st[1])\n    for i in 0..4 {{\n      nx[i] <=> ex[(k << 2) + i]\n    }}\n    for i in 0..16 {{\n      np[i] <=> ep[(k << 4) + i]\n    }}\n    st[0] <=> est[k << 1]\n    st[1] <=> est[(k << 1) + 1]\n{COPY}  }}"
    );
    let program = Program::new("ekf_q16.rc", &arrays, &body);
    let mut start = vec![Vec::new(); 5];
    let mut want = vec![Vec::new(); 3];
    for c in cases {
        start[0].extend(w32(&c.x));
        start[1].extend(w64(&c.p));
        start[2].extend(w64(&c.r));
        start[3].extend(w32(&c.b));
        start[4].extend(w32(&c.z));
        let (x, p, out) = update(c);
        want[0].extend(w32(&x));
        want[1].extend(w64(&p));
        want[2].extend(out);
    }
    let mut store = start.clone();
    for _ in 0..2 {
        store.extend([vec![0; 4 * n], vec![0; 32 * n], vec![0; 2 * n]]);
    }
    store.extend([vec![0; 4], vec![0; 32], vec![0; 8], vec![0; 2], vec![0; 2]]);
    store.extend([vec![0; 4], vec![0; 32], vec![0; 2]]);
    let end = program.arrays(&program.round_trip(&store, &[]));
    assert_eq!(end[..5], start[..], "inputs kept");
    assert_eq!(end[5..8], want[..], "forward-work form");
    assert_eq!(end[8..11], want[..], "zero-erasure form");
    assert!(end[11..].iter().flatten().all(|&w| w == 0));
}

/// The module's run lines are its prediction on Baseline A's prior and two
/// more, each `EkfQ16::predict`, on both engines.
#[test]
fn stdlib_ekf_run_lines_are_recant_workloads_predictions_on_both_engines() {
    let path = module("ekf_q16.rc");
    let result = recant(&["check", &path]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    run_lines_pass(None);
    let vars = field(&recant(&["build", &path, "--stats", "--json"]).out, "vars");
    let lines = runs(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(lines.len(), 3);
    for run in &lines {
        let Outcome::Ok(end) = &run.want else {
            panic!("{run:?}")
        };
        let m = &run.start[vars..];
        let i32s =
            |at: usize, n: usize| -> Vec<i32> { m[at..at + n].iter().map(|&w| w as i32).collect() };
        let i64s = |s: &[u32], at: usize, n: usize| -> Vec<i64> {
            (0..n)
                .map(|k| i64::from(s[at + 2 * k]) | (i64::from(s[at + 2 * k + 1]) << 32))
                .collect()
        };
        let c = Pred {
            x: i32s(0, 4).try_into().unwrap(),
            p: i64s(m, 4, 16).try_into().unwrap(),
            f: i32s(36, 16).try_into().unwrap(),
            q: i64s(m, 52, 16).try_into().unwrap(),
        };
        let (x, p, status) = predict(&c);
        let e = &end[vars..];
        assert_eq!(e[..84], m[..84], "inputs kept");
        assert_eq!(e[84..88], w32(&x)[..]);
        assert_eq!(i64s(e, 88, 16), p);
        assert_eq!(e[120], status);
    }
}

/// Eight predictions, Baseline A's first and the edges (a position past
/// the Q16.16 range, `F P F^T` and `+ Q` past Q32.32, half-up ties) and
/// four random ones, as `recant test` run lines on both engines without and
/// with `--opt`.
#[test]
fn stdlib_ekf_predict_matches_recant_workloads_on_both_engines() {
    let arrays = [
        ("x", "i32", 4),
        ("p", "i64", 16),
        ("f", "i32", 16),
        ("q", "i64", 16),
        ("nx", "i32", 4),
        ("np", "i64", 16),
        ("st", "u32", 1),
    ];
    let mut program = Program::new(
        "ekf_q16.rc",
        &arrays,
        "  cant lib::ekf_q16_predict(&mut nx, &mut np, &x, &p, &f, &q, &mut st[0])",
    );
    let mut cases = Vec::new();
    let mut statuses = Vec::new();
    for c in predictions() {
        let (x, p, status) = predict(&c);
        let inputs = vec![w32(&c.x), w64(&c.p), w32(&c.f), w64(&c.q)];
        let mut before = inputs.clone();
        before.extend([vec![0; 4], vec![0; 32], vec![0]]);
        let mut after = inputs;
        after.extend([w32(&x), w64(&p), vec![status]]);
        cases.push((before, after));
        statuses.push(status);
    }
    assert!(
        statuses.contains(&0) && statuses.contains(&1),
        "{statuses:?}"
    );
    program.expect(&cases);
    program.verify();
}

/// `cases` in one program, each the native `EkfQ16::update`, by `recant
/// run --steps` on both engines without and with `--opt`, with a round
/// trip; each case's status and kind.
fn run_updates(cases: &[Upd]) -> Vec<[u32; 2]> {
    let n = cases.len();
    let arrays = [
        ("xs", "i32", 4 * n),
        ("ps", "i64", 16 * n),
        ("rs", "i64", 4 * n),
        ("bs", "i32", 2 * n),
        ("zs", "i32", 2 * n),
        ("rx", "i32", 4 * n),
        ("rp", "i64", 16 * n),
        ("rst", "u32", 2 * n),
        ("x", "i32", 4),
        ("p", "i64", 16),
        ("r", "i64", 4),
        ("b", "i32", 2),
        ("z", "i32", 2),
        ("nx", "i32", 4),
        ("np", "i64", 16),
        ("st", "u32", 2),
    ];
    let body = format!(
        "  for k in 0..{n} {{\n{COPY}    cant lib::ekf_q16_update(&mut nx, &mut np, &x, &p, &r, &b, &z, &mut st[0], &mut st[1])\n    for i in 0..4 {{\n      nx[i] <=> rx[(k << 2) + i]\n    }}\n    for i in 0..16 {{\n      np[i] <=> rp[(k << 4) + i]\n    }}\n    st[0] <=> rst[k << 1]\n    st[1] <=> rst[(k << 1) + 1]\n{COPY}  }}"
    );
    let program = Program::new("ekf_q16.rc", &arrays, &body);
    let mut start = vec![Vec::new(); 5];
    let mut want = vec![Vec::new(); 3];
    let mut kinds = Vec::new();
    for c in cases {
        start[0].extend(w32(&c.x));
        start[1].extend(w64(&c.p));
        start[2].extend(w64(&c.r));
        start[3].extend(w32(&c.b));
        start[4].extend(w32(&c.z));
        let (x, p, out) = update(c);
        want[0].extend(w32(&x));
        want[1].extend(w64(&p));
        want[2].extend(out);
        kinds.push(out);
    }
    let mut store = start.clone();
    store.extend([vec![0; 4 * n], vec![0; 32 * n], vec![0; 2 * n]]);
    store.extend([vec![0; 4], vec![0; 32], vec![0; 8], vec![0; 2], vec![0; 2]]);
    store.extend([vec![0; 4], vec![0; 32], vec![0; 2]]);
    let out = program.round_trip(&store, &[]);
    let end = program.arrays(&out);
    assert_eq!(end[..5], start[..], "inputs kept");
    assert_eq!(end[5..8], want[..], "{kinds:?}");
    assert!(end[8..].iter().flatten().all(|&w| w == 0));
    kinds
}

/// Eight updates: range and bearing, range only, no update, `S` not
/// positive definite and overflow.
#[test]
fn stdlib_ekf_update_matches_recant_workloads_on_both_engines() {
    let cases = updates();
    assert_eq!(cases.len(), CASES);
    let kinds = run_updates(&cases);
    for k in [[0, 2], [0, 1], [0, 0], [3, 0], [1, 0]] {
        assert!(kinds.contains(&k), "{k:?} in {kinds:?}");
    }
}

/// With `P = 0`, `S = R`: an `L10` past Q32.32 is an overflow (status 1)
/// before the second pivot is tested, and a second pivot not above zero is
/// status 3, in `EkfQ16::update`'s order.
#[test]
fn stdlib_ekf_update_statuses_come_in_recant_workloads_order() {
    let cases = [[1, 0, 1 << 47, 0], [1, 7, 1 << 46, Q32], [Q32, 0, Q32, Q32]].map(|r| Upd {
        x: [3 * ONE, 0, 0, 0],
        p: [0; 16],
        r,
        b: [0, 0],
        z: [3 * ONE, 0],
    });
    assert_eq!(run_updates(&cases), [[1, 0], [3, 0], [3, 0]]);
}

/// Every procedure of the module and of a program that imports it and
/// calls both procedures (one filter step) erases nothing; the module is
/// canonical, lint-clean and documented.
#[test]
fn stdlib_ekf_has_zero_erasure_and_is_canonical_and_documented() {
    let path = module("ekf_q16.rc");
    let step = Program::new(
        "ekf_q16.rc",
        &[
            ("x", "i32", 4),
            ("p", "i64", 16),
            ("f", "i32", 16),
            ("q", "i64", 16),
            ("r", "i64", 4),
            ("b", "i32", 2),
            ("z", "i32", 2),
            ("mx", "i32", 4),
            ("mp", "i64", 16),
            ("nx", "i32", 4),
            ("np", "i64", 16),
            ("st", "u32", 3),
        ],
        "  cant lib::ekf_q16_predict(&mut mx, &mut mp, &x, &p, &f, &q, &mut st[0])\n  cant lib::ekf_q16_update(&mut nx, &mut np, &mx, &mp, &r, &b, &z, &mut st[1], &mut st[2])",
    );
    for p in [path.as_str(), step.path()] {
        let costs = erased(p);
        assert!(costs.len() >= 2, "{costs:?}");
        for (name, bits) in costs {
            assert_eq!(bits, 0, "{p}: {name}");
        }
    }
    let result = recant(&["fmt", "--check", &path]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let result = recant(&["lint", &path]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert!(
        result.out.contains("1 files, 0 unfixed lints"),
        "{result:?}"
    );
    let docs = recant(&["doc", &path, "--json"]);
    assert_eq!(docs.code, Exit::Ok, "{docs:?}");
    for name in ["ekf_q16_predict", "ekf_q16_update", "wrap_ref", "polar_ref"] {
        assert!(docs.out.contains(&format!("\"{name}\"")), "{name} missing");
    }
    assert!(docs.out.contains("zero erasure"), "{docs:?}");
}
