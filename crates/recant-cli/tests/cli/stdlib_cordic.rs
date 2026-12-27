//! `std/cordic.rc` (#2131): fixed-point CORDIC against
//! `recant_workloads::cordic` bit for bit on R-MIR and PISA-T, forward and
//! backward. Each program runs `cordic_vector`, `cordic_rotate` and
//! `cordic_cos_sin` on each input in the setup of a `with` whose body adds
//! the outputs to the result arrays, so each step runs once forward and once
//! back. The edge inputs (0, ±π/2, ±π, the axes, the branch cut, full scale)
//! run as `// run:` lines; Tier 2 runs them with random inputs through
//! `recant run --steps`, without and with `--opt`. A direct call keeps the
//! direction bits and the shifted copies in its work. The const references,
//! docs, lint, format and zero erasure are checked too.

use crate::stdlib_fips::{Case, Program, erased, module};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use recant_workloads::cordic::{ATAN_TABLE, HALF_PI, cos_sin, rotate, vector};
use recant_workloads::q16::{ONE, PI, wrap_angle};
use recant_workloads::qgemm::Lcg;

/// One input: the vector `(x, y)` and the angle `t`, Q16.16.
type Input = (i32, i32, i32);

/// The inputs of one run line.
const RUN_LINE_INPUTS: usize = 8;
/// The random inputs of the Tier 2 run.
#[cfg(feature = "opt-in")]
const TIER2_RANDOM: usize = 232;
/// round(π/2·2^16), the Q16.16 π/2.
const Q_HALF_PI: i32 = 102_944;

/// The arrays of a program: the inputs, then the outputs of each mode.
const ARRAYS: [(&str, &str); 9] = [
    ("xs", "i32"),
    ("ys", "i32"),
    ("ts", "i32"),
    ("mags", "i64"),
    ("angs", "i32"),
    ("rxs", "i64"),
    ("rys", "i64"),
    ("cs", "i32"),
    ("ss", "i32"),
];

/// The edge inputs: the origin, the axes at 1 and at full scale, the angles
/// 0, ±π/2 and ±π with their neighbours and full turns, the branch cut, the
/// i32 corners and extremes.
fn edges() -> Vec<Input> {
    let (min, max, h) = (i32::MIN, i32::MAX, Q_HALF_PI);
    vec![
        (0, 0, 0),
        (ONE, 0, h),
        (0, ONE, -h),
        (-ONE, 0, PI),
        (0, -ONE, -PI),
        (max, 0, h - 1),
        (0, max, 1 - h),
        (min, 0, PI + 1),
        (0, min, -PI - 1),
        (min, 1, 1),
        (min, -1, -1),
        (-ONE, 1, 2 * PI),
        (-ONE, -1, -2 * PI),
        (min, min, max),
        (max, max, min),
        (min, max, PI - 1),
        (max, min, 1 - PI),
        (1, 1, h + 1),
        (-1, -1, -h - 1),
        (1, 0, 0),
        (100 * ONE, ONE, 3 * h),
        (100 * ONE, -ONE, -3 * h),
        (3 * ONE, 4 * ONE, 1),
        (-max, max, 0),
    ]
}

/// `n` pseudo-random inputs: vectors at every scale and angles over the
/// whole i32 range or within one turn.
fn random(n: usize) -> Vec<Input> {
    let mut lcg = Lcg(2131);
    (0..n)
        .map(|i| {
            let shift = lcg.next_u32() % 31;
            let x = (lcg.next_u32() as i32) >> shift;
            let y = (lcg.next_u32() as i32) >> shift;
            let t = lcg.next_u32() as i32;
            let t = if i % 2 == 0 { t } else { wrap_angle(t) };
            (x, y, t)
        })
        .collect()
}

fn w32(v: i32) -> Vec<u32> {
    vec![v as u32]
}

fn w64(v: i64) -> Vec<u32> {
    vec![v as u32, (v >> 32) as u32]
}

/// `main` on `n` inputs: for input `t`, `cordic_vector`, `cordic_rotate` and
/// `cordic_cos_sin` each run in a `with` setup whose body adds their outputs
/// to element `t` of the result arrays.
fn program(n: usize) -> Program {
    let body = format!(
        "  for t in 0..{n} {{
    with {{
      let x: i32 = xs[t]
      let y: i32 = ys[t]
      let a: i32 = ts[t]
    }} do {{
      with {{
        let w: lib::CordicWork
        let mg: i64 = 0
        let g: i32 = 0
        cant lib::cordic_vector(&x, &y, &mut w, &mut mg, &mut g)
      }} do {{
        mags[t] += mg
        angs[t] += g
      }}
      with {{
        let w: lib::CordicWork
        let px: i64 = 0
        let py: i64 = 0
        cant lib::cordic_rotate(&x, &y, &a, &mut w, &mut px, &mut py)
      }} do {{
        rxs[t] += px
        rys[t] += py
      }}
      with {{
        let w: lib::CordicWork
        let c: i32 = 0
        let s: i32 = 0
        cant lib::cordic_cos_sin(&a, &mut w, &mut c, &mut s)
      }} do {{
        cs[t] += c
        ss[t] += s
      }}
    }}
  }}"
    );
    let arrays: Vec<(&str, &str, usize)> = ARRAYS.iter().map(|&(a, t)| (a, t, n)).collect();
    Program::new("cordic.rc", &arrays, &body)
}

/// The arrays of `program(inputs.len())` before and after `main`.
fn case(inputs: &[Input]) -> Case {
    let (mut before, mut after) = (vec![Vec::new(); 9], vec![Vec::new(); 9]);
    for &(x, y, t) in inputs {
        let p = vector(x, y);
        let (rx, ry) = rotate(x, y, t);
        let (c, s) = cos_sin(t);
        let ins = [w32(x), w32(y), w32(t)];
        let outs = [
            w64(p.magnitude),
            w32(p.angle),
            w64(rx),
            w64(ry),
            w32(c),
            w32(s),
        ];
        let zero = outs.clone().map(|w| vec![0; w.len()]);
        for (k, w) in ins.iter().chain(&zero).enumerate() {
            before[k].extend(w);
        }
        for (k, w) in ins.iter().chain(&outs).enumerate() {
            after[k].extend(w);
        }
    }
    (before, after)
}

#[test]
fn stdlib_cordic_run_lines_match_recant_workloads_on_both_engines() {
    let mut program = program(RUN_LINE_INPUTS);
    let cases: Vec<Case> = edges().chunks(RUN_LINE_INPUTS).map(case).collect();
    program.expect(&cases);
    let result = recant(&["test", program.path(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert!(
        result.out.contains("3/3 vectors passed (0 failed)"),
        "{result:?}"
    );
}

/// The direction bits of the vectoring (`rotation` false) or rotation run of
/// `recant_workloads::cordic` on `(x, y)` and `t`: bit `i` set when step `i`
/// turns the vector counterclockwise.
fn directions(x: i32, y: i32, t: i32, rotation: bool) -> u32 {
    let (mut vx, mut vy) = (i64::from(x) << 16, i64::from(y) << 16);
    let mut z = 0;
    if rotation {
        z = i64::from(wrap_angle(t)) << 16;
        let q = i64::from(z > HALF_PI) - i64::from(z < -HALF_PI);
        (vx, vy, z) = (
            vx - q * q * vx - q * vy,
            vy - q * q * vy + q * vx,
            z - q * HALF_PI,
        );
    } else if x < 0 {
        let q = if y >= 0 { -1 } else { 1 };
        (vx, vy) = (-q * vy, q * vx);
    }
    let mut d = 0;
    for (i, a) in ATAN_TABLE.iter().enumerate() {
        let ccw = if rotation { z >= 0 } else { vy < 0 };
        let s = if ccw { 1 } else { -1 };
        (vx, vy, z) = (vx - s * (vy >> i), vy + s * (vx >> i), z - s * a);
        d |= u32::from(ccw) << i;
    }
    d
}

#[test]
fn stdlib_cordic_direct_calls_keep_their_direction_bits_and_round_trip() {
    let file = Temp::with(
        "std-cordic-keep.rc",
        "edition \"2027\"\nimport \"std/cordic.rc\" as lib\nx: i32\ny: i32\nt: i32\nwv: lib::CordicWork\nwr: lib::CordicWork\nmag: i64\nang: i32\nrx: i64\nry: i64\nfn main() {\n  cant lib::cordic_vector(&x, &y, &mut wv, &mut mag, &mut ang)\n  cant lib::cordic_rotate(&x, &y, &t, &mut wr, &mut rx, &mut ry)\n}\n",
    );
    for (x, y, t) in [(-3 * ONE, -ONE, 3 * Q_HALF_PI), (ONE, 2 * ONE, -77_777)] {
        let sets = [format!("x={x}"), format!("y={y}"), format!("t={t}")];
        let mut args = vec!["run", file.path().to_str().unwrap(), "--engine", "both"];
        for s in &sets {
            args.extend(["--set", s]);
        }
        args.extend(["--round-trip", "--named", "--fuel", "4000000"]);
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        assert_eq!(result.out.matches("roundtrip: ok").count(), 2, "{result:?}");
        let p = vector(x, y);
        let (rx, ry) = rotate(x, y, t);
        for line in [
            format!("mag = {}", p.magnitude),
            format!("ang = {}", p.angle),
            format!("rx = {rx}"),
            format!("ry = {ry}"),
        ] {
            assert!(result.out.lines().any(|l| l == line), "{line}: {result:?}");
        }
        let work = |name: &str| {
            let line = result.out.lines().find(|l| l.starts_with(name)).unwrap();
            let (_, rest) = line.split_once(" d: ").unwrap();
            rest.split(',').next().unwrap().to_owned()
        };
        assert_eq!(work("wv = "), directions(x, y, t, false).to_string());
        assert_eq!(work("wr = "), directions(x, y, t, true).to_string());
        assert!(result.out.contains(&format!(", a: {} }}", wrap_angle(t))));
    }
}

#[test]
fn stdlib_cordic_const_references_match_recant_workloads() {
    let mut source = "edition \"2027\"\nimport \"std/cordic.rc\" as c\n".to_owned();
    for (x, y, t) in edges().into_iter().chain(random(48)) {
        let p = vector(x, y);
        let (rx, ry) = rotate(x, y, t);
        source += &format!(
            "const assert c::cordic_vector_ref({x}, {y}) == ({}, {})\n",
            p.magnitude, p.angle
        );
        source += &format!("const assert c::cordic_rotate_ref({x}, {y}, {t}) == ({rx}, {ry})\n");
        source += &format!(
            "const assert c::cordic_wrap_ref({t}) == {}\n",
            wrap_angle(t)
        );
    }
    source += "x: u32\nfn main() {\n  x ^= 1\n}\n";
    let file = Temp::with("std-cordic-consts.rc", &source);
    let result = recant(&["check", file.path().to_str().unwrap()]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

#[test]
fn stdlib_cordic_is_canonical_lint_clean_documented_and_erases_nothing() {
    let path = module("cordic.rc");
    for args in [
        vec!["doc", &path, "--check", "--deny-missing-docs"],
        vec!["lint", &path, "--json"],
        vec!["fmt", "--check", &path],
        vec!["check", "--library", &path],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let procedures = erased(program(1).path());
    for name in [
        "cordic_vector",
        "cordic_rotate",
        "cordic_cos_sin",
        "cordic_vector_steps",
        "cordic_rotate_steps",
        "cordic_vstep",
        "cordic_rstep",
        "cordic_turn",
        "cordic_round",
        "cordic_scale",
        "cordic_scale32",
        "cordic_start",
    ] {
        assert!(procedures.iter().any(|(p, _)| p.contains(name)), "{name}");
    }
    assert!(
        procedures.iter().all(|(_, bits)| *bits == 0),
        "{procedures:?}"
    );
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Tier 2 workload sweep"]
fn stdlib_cordic_matches_recant_workloads_on_random_inputs_with_and_without_opt() {
    let mut inputs = edges();
    inputs.extend(random(TIER2_RANDOM));
    let program = program(inputs.len());
    let (before, after) = case(&inputs);
    let after = format!("{:?}", program.store(&after));
    for opt in [None, Some("--opt")] {
        let mut extra = vec!["--round-trip"];
        extra.extend(opt);
        let result = program.run(&before, &extra);
        assert_eq!(result.code, Exit::Ok, "{opt:?}: {}", result.err);
        for engine in ["mir", "emu"] {
            let line = format!("{engine}: {after}");
            assert!(result.out.lines().any(|l| l == line), "{opt:?}, {engine}");
        }
        assert_eq!(result.out.matches("roundtrip: ok").count(), 2, "{opt:?}");
        assert!(result.out.contains("engines: match"), "{opt:?}");
    }
}
