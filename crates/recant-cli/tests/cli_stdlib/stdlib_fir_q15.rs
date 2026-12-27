//! `std/fir_q15.rc` (#2171): the block Q15 FIR `fir_q15` and its kept form
//! `fir_q15_keep` against `recant_workloads::fir::filter` and `filter_into`
//! bit for bit on R-MIR and PISA-T, forward and backward: full-scale taps
//! and samples that saturate high and low, the rounding ties (`acc + 2^14`
//! a multiple of `2^15`, with negative sums), alternating signs, more taps
//! than samples, one tap and random inputs. Sizes up to 16 samples run as
//! `// run:` lines; Tier 2 runs 32 samples with the 13 taps of
//! `spec/apps/leak_locator.rc` and with 32 taps on more random inputs
//! through `recant run`, both forms with and without `--opt`, with round
//! trips. The const references, the stops on a word outside Q15 in both
//! directions, docs, lint, format and zero erasure are checked too.

use crate::stdlib_fips::{Case, Program, erased, module};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use recant_workloads::fir;

/// `(N, K)` of the run lines: 16 samples with 15 taps, more taps than
/// samples, one tap, and 16 samples with 4 taps.
const SIZES: [(usize, usize); 4] = [(16, 15), (5, 9), (8, 1), (16, 4)];

/// `(N, K)` in Tier 2: the app's window and filter, and 32 taps.
#[cfg(feature = "opt-in")]
const TIER2_SIZES: [(usize, usize); 2] = [(32, 13), (32, 32)];

/// The two ways a program filters.
#[derive(Clone, Copy, Debug)]
enum Form {
    /// `fir_q15`.
    Plain,
    /// `fir_q15_keep` in a `with` setup whose body adds the output.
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

/// Taps and samples.
type Pair = (Vec<i16>, Vec<i16>);

/// Full-range random taps and samples from `seed`.
fn random(n: usize, k: usize, seed: u64) -> Pair {
    let mut g = Lcg(seed);
    let taps = (0..k).map(|_| g.next()).collect();
    let x = (0..n).map(|_| g.next()).collect();
    (taps, x)
}

/// The edge inputs of `(n, k)`, then one random pair: one half tap on odd
/// samples (every sum a rounding tie, half of them negative), full scale
/// with one sign (high saturation) and with two (low saturation), the
/// minimum times the minimum (each product `2^30`), and alternating signs.
fn inputs(n: usize, k: usize) -> Vec<Pair> {
    let ties = [1, -1, 3, -3, 32767, -32767, -32768, 5];
    let alt = |len: usize, even: i16, odd: i16| -> Vec<i16> {
        (0..len)
            .map(|i| if i % 2 == 0 { even } else { odd })
            .collect()
    };
    let mut half = vec![0; k];
    half[0] = 16384;
    vec![
        (half, (0..n).map(|i| ties[i % ties.len()]).collect()),
        (vec![i16::MAX; k], vec![i16::MAX; n]),
        (vec![i16::MAX; k], vec![i16::MIN; n]),
        (vec![i16::MIN; k], vec![i16::MIN; n]),
        (alt(k, i16::MAX, i16::MIN), alt(n, i16::MIN, i16::MAX)),
        random(n, k, (n * 100 + k) as u64),
    ]
}

/// The exact sums of `filter(taps, x)` before rounding.
fn sums(taps: &[i16], x: &[i16]) -> Vec<i64> {
    (0..x.len())
        .map(|n| {
            (0..taps.len().min(n + 1))
                .map(|k| i64::from(taps[k]) * i64::from(x[n - k]))
                .sum()
        })
        .collect()
}

/// The output of one pair, from `filter`, checked against `filter_into`.
fn expect(taps: &[i16], x: &[i16]) -> Vec<i16> {
    let y = fir::filter(taps, x);
    let mut into = vec![0; x.len()];
    fir::filter_into(taps, x, &mut into);
    assert_eq!(y, into);
    y
}

fn words(v: &[i16]) -> Vec<u32> {
    v.iter().map(|&s| i32::from(s) as u32).collect()
}

/// `main` on the pairs `t` in `0..count`, one after another: each pair is
/// swapped from `hs`/`xs` into `h`/`x` with its zero output from `ys`,
/// filtered in the form `form`, and swapped back.
fn program(n: usize, k: usize, count: usize, form: Form) -> Program {
    let swap = format!(
        "      for i in 0..{k} {{\n        h[i] <=> hs[u * {k} + (i as u32)]\n      }}\n      for i in 0..{n} {{\n        x[i] <=> xs[u * {n} + (i as u32)]\n        y[i] <=> ys[u * {n} + (i as u32)]\n      }}\n"
    );
    let call = match form {
        Form::Plain => format!("      cant lib::fir_q15::<{n}, {k}>(&h, &x, &mut y)\n"),
        Form::Keep => format!(
            "      with {{\n        let w: lib::FirWork<{n}>\n        let f: [i32; {n}]\n        cant lib::fir_q15_keep::<{n}, {k}>(&h, &x, &mut w, &mut f)\n      }} do {{\n        y += f\n      }}\n"
        ),
    };
    let body = format!(
        "  for t in 0..{count} {{\n    with {{\n      let u: u32 = t as u32\n    }} do {{\n{swap}{call}{swap}    }}\n  }}"
    );
    Program::new(
        "fir_q15.rc",
        &[
            ("hs", "i32", count * k),
            ("xs", "i32", count * n),
            ("ys", "i32", count * n),
            ("h", "i32", k),
            ("x", "i32", n),
            ("y", "i32", n),
        ],
        &body,
    )
}

/// The arrays of `program(n, k, pairs.len(), _)` before and after `main`.
fn case(n: usize, k: usize, pairs: &[Pair]) -> Case {
    let (mut before, mut after) = (vec![Vec::new(); 6], vec![Vec::new(); 6]);
    for (taps, x) in pairs {
        let y = expect(taps, x);
        for (a, w) in [words(taps), words(x), vec![0; n]].into_iter().enumerate() {
            before[a].extend(w);
        }
        for (a, w) in [words(taps), words(x), words(&y)].into_iter().enumerate() {
            after[a].extend(w);
        }
    }
    for (a, len) in [(3, k), (4, n), (5, n)] {
        before[a] = vec![0; len];
        after[a] = vec![0; len];
    }
    (before, after)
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
fn stdlib_fir_q15_run_lines_match_recant_workloads_on_both_engines() {
    let (mut high, mut low, mut ties) = (false, false, false);
    for (n, k) in SIZES {
        let pairs = inputs(n, k);
        for (taps, x) in &pairs {
            for acc in sums(taps, x) {
                let q = (acc + (1 << 14)) >> 15;
                high |= q > 32767;
                low |= q < -32768;
                ties |= acc < 0 && (acc + (1 << 14)) % (1 << 15) == 0;
            }
        }
        for form in FORMS {
            let cases: Vec<Case> = pairs
                .iter()
                .map(|p| case(n, k, std::slice::from_ref(p)))
                .collect();
            test_run_lines(
                program(n, k, 1, form),
                &cases,
                &format!("({n}, {k}), {form:?}"),
            );
        }
    }
    assert!(
        high && low && ties,
        "the inputs reach both saturations and a negative tie"
    );
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Tier 2 workload sweep"]
fn stdlib_fir_q15_matches_recant_workloads_with_and_without_opt() {
    for (n, k) in TIER2_SIZES {
        let mut pairs = inputs(n, k);
        pairs.extend((0..4).map(|s| random(n, k, 2171 + s)));
        let (before, after) = case(n, k, &pairs);
        for form in FORMS {
            let program = program(n, k, pairs.len(), form);
            for opt in [None, Some("--opt")] {
                let at = format!("({n}, {k}), {form:?}, {opt:?}");
                check_run(&program, &before, &after, opt.as_slice(), &at);
            }
        }
    }
}

#[test]
fn stdlib_fir_q15_const_references_match_recant_workloads() {
    let mut source = "edition \"2027\"\nimport \"std/fir_q15.rc\" as lib\n".to_owned();
    for (n, k) in SIZES {
        for (taps, x) in inputs(n, k) {
            source += &format!(
                "const assert lib::fir_q15_ref::<{n}, {k}>({taps:?}, {x:?}) == {:?}\n",
                expect(&taps, &x)
            );
            for acc in sums(&taps, &x) {
                source += &format!(
                    "const assert lib::fir_round_sat_q15_ref({acc}) == {}\n",
                    fir::round_sat_q15(acc)
                );
            }
        }
    }
    source += "x: u32\nfn main() {\n  x ^= 1\n}\n";
    let file = Temp::with("std-fir-q15-consts.rc", &source);
    let result = recant(&["check", file.path().to_str().unwrap()]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

#[test]
fn stdlib_fir_q15_stops_on_a_word_outside_q15_in_both_directions() {
    let (n, k) = (4, 3);
    let (taps, x) = random(n, k, 2171);
    for form in FORMS {
        let program = program(n, k, 1, form);
        let (start, end) = case(n, k, &[(taps.clone(), x.clone())]);
        program.round_trip(&start, &[]);
        for (array, at, word) in [
            (0, 0, 32768),
            (0, k - 1, 0xFFFF_7FFF),
            (1, 0, 0xFFFF_7FFF),
            (1, n - 1, 32768),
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
fn stdlib_fir_q15_is_canonical_lint_clean_documented_and_erases_nothing() {
    let path = module("fir_q15.rc");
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
        "fir_q15_check",
        "fir_q15_acc",
        "fir_round_sat_q15",
        "fir_q15_round",
        "fir_q15_keep",
        "fir_q15",
    ] {
        assert!(procedures.iter().any(|(p, _)| p.contains(name)), "{name}");
    }
    assert!(
        procedures.iter().all(|(_, bits)| *bits == 0),
        "{procedures:?}"
    );
}
