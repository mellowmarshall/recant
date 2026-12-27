//! `std/beamform.rc` (#2176): the delay-and-sum beamformer `beamform` and its
//! kept form `beamform_keep` against `recant_workloads::beamform` (`beams`,
//! `powers` and `peak`) bit for bit on R-MIR and PISA-T, forward and
//! backward: zero input (all powers equal, peak 0), full scale with each
//! sign (at -32768 each beam sum and each power is at its bound `M 2^15`
//! and `N M^2 2^30` in the zero-delay row), alternating signs, full-range
//! random input, a table with two equal rows (a tie at a nonzero index),
//! one sensor and one sample, and delays of `N - 1`. Small sizes run as
//! `// run:` lines; Tier 2 runs the app's size (4 sensors, 32 samples, 9
//! beams) on its steering table, with a plane wave at each beam, and on a
//! random table, through `recant run`, both forms with and without `--opt`,
//! with round trips. The const references, the stops on a sample outside
//! Q15 and on a delay of `N` or more in both directions, docs, lint, format
//! and zero erasure are checked too.

use crate::stdlib_fips::{Case, Program, erased, module};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use recant_workloads::beamform;

/// A size: `M` windows of `N` samples and its delay table (`B` rows).
struct Size {
    m: usize,
    n: usize,
    delays: Vec<Vec<usize>>,
}

impl Size {
    fn b(&self) -> usize {
        self.delays.len()
    }
}

/// The sizes of the run lines: one sensor and one sample, four sensors on
/// a steering table, a table with two equal zero rows and a delay of
/// `N - 1`, and two sensors with delays of `N - 1`.
fn sizes() -> Vec<Size> {
    vec![
        Size {
            m: 1,
            n: 1,
            delays: vec![vec![0]],
        },
        Size {
            m: 4,
            n: 8,
            delays: beamform::steering(4, 2),
        },
        Size {
            m: 3,
            n: 5,
            delays: vec![vec![4, 4, 4], vec![0, 0, 0], vec![1, 0, 4], vec![0, 0, 0]],
        },
        Size {
            m: 2,
            n: 16,
            delays: vec![vec![0, 15], vec![15, 0], vec![0, 0]],
        },
    ]
}

/// The app's size on its steering table, and on a random table with a zero
/// row and a delay of `N - 1`.
#[cfg(feature = "opt-in")]
fn tier2_sizes() -> Vec<Size> {
    let mut g = Lcg(2176);
    let mut random: Vec<Vec<usize>> = (0..9)
        .map(|_| (0..4).map(|_| (g.next() as u16 as usize) % 32).collect())
        .collect();
    random[2] = vec![0; 4];
    random[6][1] = 31;
    vec![
        Size {
            m: 4,
            n: 32,
            delays: beamform::steering(4, 4),
        },
        Size {
            m: 4,
            n: 32,
            delays: random,
        },
    ]
}

/// The two ways a program beams.
#[derive(Clone, Copy, Debug)]
enum Form {
    /// `beamform`.
    Plain,
    /// `beamform_keep` in a `with` setup whose body adds the powers and the
    /// peak.
    Keep,
}

const FORMS: [Form; 2] = [Form::Plain, Form::Keep];

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> i16 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 48) as u16 as i16
    }
}

/// `M` windows of `N` samples.
type Windows = Vec<Vec<i16>>;

fn random(m: usize, n: usize, seed: u64) -> Windows {
    let mut g = Lcg(seed);
    (0..m).map(|_| (0..n).map(|_| g.next()).collect()).collect()
}

/// A plane wave of noise at a quarter of full scale that reaches sensor `k`
/// `k s` samples after sensor 0.
#[cfg(feature = "opt-in")]
fn plane_wave(m: usize, n: usize, s: isize, seed: u64) -> Windows {
    let mut g = Lcg(seed);
    let pad = (m - 1) * s.unsigned_abs();
    let src: Vec<i16> = (0..n + 2 * pad).map(|_| g.next() >> 2).collect();
    (0..m as isize)
        .map(|k| {
            let start = pad as isize - k * s;
            (0..n as isize).map(|t| src[(start + t) as usize]).collect()
        })
        .collect()
}

/// The edge inputs, then one random input: zero, full scale with each sign,
/// alternating signs.
fn inputs(m: usize, n: usize) -> Vec<Windows> {
    let alt: Windows = (0..m)
        .map(|k| {
            (0..n)
                .map(|t| if (k + t) % 2 == 0 { i16::MIN } else { i16::MAX })
                .collect()
        })
        .collect();
    vec![
        vec![vec![0; n]; m],
        vec![vec![i16::MIN; n]; m],
        vec![vec![i16::MAX; n]; m],
        alt,
        random(m, n, (m * 100 + n) as u64),
    ]
}

/// The powers and the peak of one input, from `recant_workloads`.
fn expect(x: &Windows, delays: &[Vec<usize>]) -> (Vec<u64>, usize) {
    let p = beamform::powers(&beamform::beams(x, delays));
    let peak = beamform::peak(&p);
    (p, peak)
}

fn flat_samples(x: &Windows) -> Vec<u32> {
    x.iter().flatten().map(|&s| i32::from(s) as u32).collect()
}

fn flat_delays(delays: &[Vec<usize>]) -> Vec<u32> {
    delays.iter().flatten().map(|&d| d as u32).collect()
}

fn power_words(p: &[u64]) -> Vec<u32> {
    p.iter()
        .flat_map(|&v| [v as u32, (v >> 32) as u32])
        .collect()
}

/// `main` on the inputs `t` in `0..count`, one after another: each is
/// swapped from `ds`/`xs` into `d`/`x` with its zero powers and peak from
/// `ps`/`pk`, beamed in the form `form`, and swapped back.
fn program(s: &Size, count: usize, form: Form) -> Program {
    let (m, n, b) = (s.m, s.n, s.b());
    let (bm, mn) = (b * m, m * n);
    let swap = format!(
        "      for i in 0..{bm} {{\n        d[i] <=> ds[u * {bm} + (i as u32)]\n      }}\n      for i in 0..{mn} {{\n        x[i] <=> xs[u * {mn} + (i as u32)]\n      }}\n      for i in 0..{b} {{\n        p[i] <=> ps[u * {b} + (i as u32)]\n      }}\n      peak[0] <=> pk[u]\n"
    );
    let call = match form {
        Form::Plain => {
            format!("      cant lib::beamform::<{m}, {n}, {b}>(&d, &x, &mut p, &mut peak[0])\n")
        }
        Form::Keep => format!(
            "      with {{\n        let w: lib::BeamWork<{n}, {b}>\n        cant lib::beamform_keep::<{m}, {n}, {b}>(&d, &x, &mut w)\n      }} do {{\n        for i in 0..{b} {{\n          p[i] += w.p[i]\n        }}\n        peak[0] += w.best\n      }}\n"
        ),
    };
    let body = format!(
        "  for t in 0..{count} {{\n    with {{\n      let u: u32 = t as u32\n    }} do {{\n{swap}{call}{swap}    }}\n  }}"
    );
    Program::new(
        "beamform.rc",
        &[
            ("ds", "u32", count * bm),
            ("xs", "i32", count * mn),
            ("ps", "u64", count * b),
            ("pk", "u32", count),
            ("d", "u32", bm),
            ("x", "i32", mn),
            ("p", "u64", b),
            ("peak", "u32", 1),
        ],
        &body,
    )
}

/// The arrays of `program(s, xs.len(), _)` before and after `main`.
fn case(s: &Size, xs: &[Windows]) -> Case {
    let (mut before, mut after) = (vec![Vec::new(); 8], vec![Vec::new(); 8]);
    for x in xs {
        let (p, peak) = expect(x, &s.delays);
        let d = flat_delays(&s.delays);
        let w = flat_samples(x);
        for (a, words) in [d.clone(), w.clone(), vec![0; 2 * s.b()], vec![0]]
            .into_iter()
            .enumerate()
        {
            before[a].extend(words);
        }
        for (a, words) in [d, w, power_words(&p), vec![peak as u32]]
            .into_iter()
            .enumerate()
        {
            after[a].extend(words);
        }
    }
    for (a, len) in [(4, s.b() * s.m), (5, s.m * s.n), (6, 2 * s.b()), (7, 1)] {
        before[a] = vec![0; len];
        after[a] = vec![0; len];
    }
    (before, after)
}

/// The bounds of the module docs, `M 2^15` for a beam sum and
/// `N M^2 2^30` for a power, are each reached by every sample at -32768 in
/// a zero-delay row, and nothing is above them.
fn reaches_the_bounds(s: &Size) {
    let (m, n) = (s.m as i64, s.n as u64);
    let zero_row = s.delays.iter().position(|r| r.iter().all(|&d| d == 0));
    let row = zero_row.expect("a zero-delay row");
    for (fill, sum) in [(i16::MIN, -m << 15), (i16::MAX, m * 32767)] {
        let x = vec![vec![fill; s.n]; s.m];
        let y = beamform::beams(&x, &s.delays);
        assert!(y[row].iter().all(|&v| i64::from(v) == sum), "{fill}");
        let p = beamform::powers(&y);
        assert_eq!(p[row], n * (sum * sum) as u64, "{fill}");
    }
    let x = vec![vec![i16::MIN; s.n]; s.m];
    let p = beamform::powers(&beamform::beams(&x, &s.delays));
    assert_eq!(p.iter().max(), Some(&(n * (m * m) as u64 * (1 << 30))));
}

/// One run line for each case of `cases` on `program`, then `recant test`
/// on both engines, forward and backward.
fn test_run_lines(mut program: Program, cases: &[Case], at: &str) {
    program.expect(cases);
    let result = recant(&["test", program.path(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{at}: {result:?}");
    let passed = format!("{n}/{n} vectors passed (0 failed)", n = cases.len());
    assert!(result.out.contains(&passed), "{at}: {result:?}");
}

/// `recant run` of `program` from `before` with round trips and `extra`
/// flags ends on both engines with the store `after`.
#[cfg(feature = "opt-in")]
fn check_run(program: &Program, before: &[Vec<u32>], after: &[Vec<u32>], extra: &[&str], at: &str) {
    let after = format!("{:?}", program.store(after));
    let mut flags = vec!["--round-trip"];
    flags.extend(extra);
    let result = program.run(before, &flags);
    assert_eq!(result.code, Exit::Ok, "{at}: {}", result.err);
    for engine in ["mir", "emu"] {
        let line = format!("{engine}: {after}");
        assert!(result.out.lines().any(|l| l == line), "{at}, {engine}");
    }
    assert_eq!(result.out.matches("roundtrip: ok").count(), 2, "{at}");
    assert!(result.out.contains("engines: match"), "{at}");
}

#[test]
fn stdlib_beamform_run_lines_match_recant_workloads_on_both_engines() {
    let mut tie = false;
    for s in sizes() {
        reaches_the_bounds(&s);
        let xs = inputs(s.m, s.n);
        for x in &xs {
            let (p, peak) = expect(x, &s.delays);
            tie |= peak > 0 && p[peak + 1..].contains(&p[peak]);
        }
        for form in FORMS {
            let cases: Vec<Case> = xs
                .iter()
                .map(|x| case(&s, std::slice::from_ref(x)))
                .collect();
            let at = format!("({}, {}, {}), {form:?}", s.m, s.n, s.b());
            test_run_lines(program(&s, 1, form), &cases, &at);
        }
    }
    assert!(tie, "an input ties two beams at a nonzero peak");
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Tier 2 workload sweep"]
fn stdlib_beamform_matches_recant_workloads_with_and_without_opt() {
    for (k, s) in tier2_sizes().iter().enumerate() {
        reaches_the_bounds(s);
        let mut xs = inputs(s.m, s.n);
        xs.extend((0..2).map(|t| random(s.m, s.n, 2176 + t)));
        if k == 0 {
            for (b, shift) in (-4..=4).enumerate() {
                let x = plane_wave(s.m, s.n, shift, 7 + b as u64);
                assert_eq!(expect(&x, &s.delays).1, b, "the wave peaks at beam {b}");
                xs.push(x);
            }
        }
        let (before, after) = case(s, &xs);
        for form in FORMS {
            let program = program(s, xs.len(), form);
            for opt in [None, Some("--opt")] {
                let at = format!("table {k}, {form:?}, {opt:?}");
                check_run(&program, &before, &after, opt.as_slice(), &at);
            }
        }
    }
}

#[test]
fn stdlib_beamform_const_references_match_recant_workloads() {
    let mut source = "edition \"2027\"\nimport \"std/beamform.rc\" as lib\n".to_owned();
    for s in sizes() {
        let (m, n, b) = (s.m, s.n, s.b());
        for x in inputs(m, n) {
            let (p, peak) = expect(&x, &s.delays);
            let xs: Vec<i32> = x.iter().flatten().map(|&v| i32::from(v)).collect();
            source += &format!(
                "const assert lib::beam_powers_ref::<{m}, {n}, {b}>({xs:?}, {:?}) == {p:?}\n",
                flat_delays(&s.delays)
            );
            source += &format!("const assert lib::beam_peak_ref::<{b}>({p:?}) == {peak}\n");
        }
    }
    source += "x: u32\nfn main() {\n  x ^= 1\n}\n";
    let file = Temp::with("std-beamform-consts.rc", &source);
    let result = recant(&["check", file.path().to_str().unwrap()]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

#[test]
fn stdlib_beamform_stops_on_a_sample_outside_q15_or_a_delay_of_n_in_both_directions() {
    let s = Size {
        m: 2,
        n: 4,
        delays: vec![vec![0, 3], vec![1, 0], vec![0, 0]],
    };
    let x = random(s.m, s.n, 2176);
    let last_x = s.m * s.n - 1;
    let last_d = s.b() * s.m - 1;
    for form in FORMS {
        let program = program(&s, 1, form);
        let (start, end) = case(&s, std::slice::from_ref(&x));
        program.round_trip(&start, &[]);
        for (array, at, word) in [
            (1, 0, 32768),
            (1, last_x, 0xFFFF_7FFF),
            (1, 0, 0x8000_0000),
            (0, 0, 4),
            (0, last_d, 4),
            (0, 1, 9),
        ] {
            let mut bad = start.clone();
            bad[array][at] = word;
            program.stops(&bad, &[], "SAssert");
            let mut bad = end.clone();
            bad[array][at] = word;
            program.stops(&bad, &["--backward"], "SAssert");
        }
    }
}

#[test]
fn stdlib_beamform_is_canonical_lint_clean_documented_and_erases_nothing() {
    let path = module("beamform.rc");
    for args in [
        vec!["doc", &path, "--check", "--deny-missing-docs"],
        vec!["lint", &path, "--json"],
        vec!["fmt", "--check", &path],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let mut procedures = Vec::new();
    for form in FORMS {
        procedures.extend(erased(program(&sizes()[2], 1, form).path()));
    }
    for name in [
        "beam_check",
        "beam_sum",
        "beam_power",
        "beam_argmax",
        "beamform_keep",
        "beamform",
    ] {
        assert!(procedures.iter().any(|(p, _)| p.contains(name)), "{name}");
    }
    assert!(
        procedures.iter().all(|(_, bits)| *bits == 0),
        "{procedures:?}"
    );
}
