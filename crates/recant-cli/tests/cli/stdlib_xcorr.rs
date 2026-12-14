//! `std/xcorr.rc` (#2128): the direct Q15 cross-correlation and its peak lag
//! against `recant_workloads::xcorr` bit for bit on R-MIR and PISA-T,
//! forward and backward, on full-scale, alternating-sign, impulse,
//! delayed-copy and random inputs. Each program runs `xcorr_direct` with
//! `xcorr_peak_lag` or `xcorr_peak`, or `xcorr_peak_keep` in the setup of a
//! `with` that adds the correlation and the lag to the outputs. The
//! reference sizes (32, 16) and a pair with `NX < NY` run as `// run:`
//! lines; Tier 2 runs them with more random inputs through `recant run`,
//! every form with and without `--opt`, with round trips. The const
//! references, docs, lint, format and zero erasure are checked too.

use crate::stdlib_fips::{Case, Program, erased, module};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use recant_workloads::xcorr;

/// `(NX, NY)`: the reference sizes of `recant-baseline` and a pair with
/// `NX < NY`.
const SIZES: [(usize, usize); 2] = [(32, 16), (5, 9)];

/// The three ways a program computes the correlation and its peak lag.
#[derive(Clone, Copy, Debug)]
enum Form {
    /// `xcorr_direct`, then `xcorr_peak_lag` on its result.
    Direct,
    /// `xcorr_direct`, then `xcorr_peak` on the inputs.
    Peak,
    /// `xcorr_peak_keep` in a `with` setup whose body adds `w.r` and the lag.
    Keep,
}

const FORMS: [Form; 3] = [Form::Direct, Form::Peak, Form::Keep];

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

/// An input pair `(x, y)` with the peak lag it must give, if one is meant.
type Pair = (Vec<i16>, Vec<i16>, Option<isize>);

/// `y` from `seed` at half scale and `x` that is `y` delayed by `delay`
/// samples (zero where no sample of `y` lands), so the peak is at `delay`.
fn delayed(nx: usize, ny: usize, delay: isize, seed: u64) -> Pair {
    let mut g = Lcg(seed);
    let y: Vec<i16> = (0..ny).map(|_| g.next() / 2).collect();
    let x = (0..nx as isize)
        .map(|n| {
            usize::try_from(n - delay)
                .ok()
                .and_then(|m| y.get(m).copied())
        })
        .map(Option::unwrap_or_default)
        .collect();
    (x, y, Some(delay))
}

/// Full-range random sequences from `seed`.
fn random(nx: usize, ny: usize, seed: u64) -> Pair {
    let mut g = Lcg(seed);
    let x = (0..nx).map(|_| g.next()).collect();
    let y = (0..ny).map(|_| g.next()).collect();
    (x, y, None)
}

/// The edge inputs of `(nx, ny)`, then one random pair: full scale with one
/// sign (every product 2^30, ties at the full overlap) and with two (every
/// sum negative, a tie at both ends), alternating signs, two impulses and a
/// delayed copy.
fn inputs(nx: usize, ny: usize) -> Vec<Pair> {
    let alt =
        |n: usize, even: i16, odd: i16| (0..n).map(move |i| if i % 2 == 0 { even } else { odd });
    let impulse = |n: usize, at: usize| (0..n).map(move |i| if i == at { i16::MAX } else { 0 });
    let (px, py) = (nx / 2, ny / 3);
    let delay = if nx > ny { 7 } else { -2 };
    vec![
        (vec![i16::MIN; nx], vec![i16::MIN; ny], None),
        (
            vec![i16::MAX; nx],
            vec![i16::MIN; ny],
            Some(1 - ny as isize),
        ),
        (
            alt(nx, i16::MAX, i16::MIN).collect(),
            alt(ny, i16::MIN, i16::MAX).collect(),
            None,
        ),
        (
            impulse(nx, px).collect(),
            impulse(ny, py).collect(),
            Some(px as isize - py as isize),
        ),
        delayed(nx, ny, delay, 2128),
        random(nx, ny, (nx * 100 + ny) as u64),
    ]
}

/// What one pair becomes: the correlation as 64-bit words, low word first,
/// and the peak lag as a word.
fn expect(x: &[i16], y: &[i16]) -> (Vec<u32>, u32) {
    let c = xcorr::direct(x, y);
    assert_eq!(c.first_lag, 1 - y.len() as isize);
    let words = c
        .values
        .iter()
        .flat_map(|&v| [v as u32, (v >> 32) as u32])
        .collect();
    (words, c.peak_lag() as i32 as u32)
}

fn words(v: &[i16]) -> Vec<u32> {
    v.iter().map(|&s| i32::from(s) as u32).collect()
}

/// `main` on the pairs `t` in `0..count`, one after another: each pair is
/// swapped from `xs`/`ys` into `x`/`y` with its zero outputs from `rs` and
/// `peaks`, correlated in the form `form`, and swapped back.
fn program(nx: usize, ny: usize, count: usize, form: Form) -> Program {
    let l = nx + ny - 1;
    let swap = format!(
        "      for i in 0..{nx} {{\n        x[i] <=> xs[u * {nx} + (i as u32)]\n      }}\n      for j in 0..{ny} {{\n        y[j] <=> ys[u * {ny} + (j as u32)]\n      }}\n      for k in 0..{l} {{\n        r[k] <=> rs[u * {l} + (k as u32)]\n      }}\n      peak[0] <=> peaks[u]\n"
    );
    let call = match form {
        Form::Direct => format!(
            "      cant lib::xcorr_direct::<{nx}, {ny}>(&x, &y, &mut r)\n      cant lib::xcorr_peak_lag::<{nx}, {ny}>(&r, &mut peak[0])\n"
        ),
        Form::Peak => format!(
            "      cant lib::xcorr_direct::<{nx}, {ny}>(&x, &y, &mut r)\n      cant lib::xcorr_peak::<{nx}, {ny}>(&x, &y, &mut peak[0])\n"
        ),
        Form::Keep => format!(
            "      with {{\n        let w: lib::XcorrWork<{nx}, {ny}>\n        let p: i32 = 0\n        cant lib::xcorr_peak_keep::<{nx}, {ny}>(&x, &y, &mut w, &mut p)\n      }} do {{\n        r += w.r\n        peak[0] += p\n      }}\n"
        ),
    };
    let body = format!(
        "  for t in 0..{count} {{\n    with {{\n      let u: u32 = t as u32\n    }} do {{\n{swap}{call}{swap}    }}\n  }}"
    );
    Program::new(
        "xcorr.rc",
        &[
            ("xs", "i32", count * nx),
            ("ys", "i32", count * ny),
            ("rs", "i64", count * l),
            ("peaks", "i32", count),
            ("x", "i32", nx),
            ("y", "i32", ny),
            ("r", "i64", l),
            ("peak", "i32", 1),
        ],
        &body,
    )
}

/// The arrays of `program(nx, ny, pairs.len(), _)` before and after `main`.
fn case(nx: usize, ny: usize, pairs: &[Pair]) -> Case {
    let (mut before, mut after) = (vec![Vec::new(); 8], vec![Vec::new(); 8]);
    for (x, y, lag) in pairs {
        let (r, peak) = expect(x, y);
        if let Some(lag) = lag {
            assert_eq!(
                peak, *lag as i32 as u32,
                "the pair is meant to peak at {lag}"
            );
        }
        for (k, w) in [words(x), words(y), vec![0; r.len()], vec![0]]
            .into_iter()
            .enumerate()
        {
            before[k].extend(w);
        }
        for (k, w) in [words(x), words(y), r, vec![peak]].into_iter().enumerate() {
            after[k].extend(w);
        }
    }
    for (k, len) in [(4, nx), (5, ny), (6, 2 * (nx + ny - 1)), (7, 1)] {
        before[k] = vec![0; len];
        after[k] = vec![0; len];
    }
    (before, after)
}

#[test]
fn stdlib_xcorr_run_lines_match_recant_workloads_on_both_engines() {
    for (nx, ny) in SIZES {
        let pairs = inputs(nx, ny);
        for form in FORMS {
            let mut program = program(nx, ny, 1, form);
            let cases: Vec<Case> = pairs
                .iter()
                .map(|p| case(nx, ny, std::slice::from_ref(p)))
                .collect();
            program.expect(&cases);
            let result = recant(&["test", program.path(), "--engine", "both"]);
            let at = format!("({nx}, {ny}), {form:?}");
            assert_eq!(result.code, Exit::Ok, "{at}: {result:?}");
            let passed = format!("{n}/{n} vectors passed (0 failed)", n = cases.len());
            assert!(result.out.contains(&passed), "{at}: {result:?}");
        }
    }
}

#[test]
#[ignore = "tier2"]
fn tier2_stdlib_xcorr_matches_recant_workloads_with_and_without_opt() {
    let _budget = recant_meter_budgets::budget!();
    for (nx, ny) in SIZES {
        let mut pairs = inputs(nx, ny);
        pairs.extend((0..4).map(|s| random(nx, ny, 2128 + s)));
        let (before, after) = case(nx, ny, &pairs);
        for form in FORMS {
            let program = program(nx, ny, pairs.len(), form);
            let after = format!("{:?}", program.store(&after));
            for opt in [None, Some("--opt")] {
                let mut extra = vec!["--round-trip"];
                extra.extend(opt);
                let result = program.run(&before, &extra);
                let at = format!("({nx}, {ny}), {form:?}, {opt:?}");
                assert_eq!(result.code, Exit::Ok, "{at}: {}", result.err);
                for engine in ["mir", "emu"] {
                    let line = format!("{engine}: {after}");
                    assert!(result.out.lines().any(|l| l == line), "{at}, {engine}");
                }
                assert_eq!(result.out.matches("roundtrip: ok").count(), 2, "{at}");
                assert!(result.out.contains("engines: match"), "{at}");
            }
        }
    }
}

#[test]
fn stdlib_xcorr_const_references_match_recant_workloads() {
    let mut source = "edition \"2027\"\nimport \"std/xcorr.rc\" as xc\n".to_owned();
    for (nx, ny) in SIZES {
        for (x, y, _) in inputs(nx, ny) {
            let c = xcorr::direct(&x, &y);
            source += &format!(
                "const assert xc::xcorr_ref::<{nx}, {ny}>({x:?}, {y:?}) == {:?}\n",
                c.values
            );
            source += &format!(
                "const assert xc::xcorr_peak_ref::<{nx}, {ny}>({:?}) == {}\n",
                c.values,
                c.peak_lag()
            );
        }
    }
    source += "x: u32\nfn main() {\n  x ^= 1\n}\n";
    let file = Temp::with("std-xcorr-consts.rc", &source);
    let result = recant(&["check", file.path().to_str().unwrap()]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

#[test]
fn stdlib_xcorr_is_canonical_lint_clean_documented_and_erases_nothing() {
    let path = module("xcorr.rc");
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
        procedures.extend(erased(program(5, 9, 1, form).path()));
    }
    for name in [
        "xcorr_direct",
        "xcorr_argmax",
        "xcorr_peak_lag",
        "xcorr_fill",
        "xcorr_peak_keep",
        "xcorr_peak",
    ] {
        assert!(procedures.iter().any(|(p, _)| p.contains(name)), "{name}");
    }
    assert!(
        procedures.iter().all(|(_, bits)| *bits == 0),
        "{procedures:?}"
    );
}
