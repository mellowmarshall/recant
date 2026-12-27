//! `std/wavelet.rc` (#2129): the integer D4 lifting against
//! `recant_workloads::wavelet` bit for bit on R-MIR and PISA-T, with and
//! without `--opt`. `d4_forward` runs on edge inputs (zero, constant, ramp,
//! impulse, the `±2^24` extremes, alternating extremes) and on random inputs
//! in range and over all of `i32`, against `d4_forward_int_inplace` and, in
//! range, `d4_forward_int`; `recant d4_forward` runs on random coefficients
//! against `d4_inverse_int`. `d4_forward_levels` runs against the one-level
//! reference applied again to each approximation. Every run line also runs
//! backward, and Tier 2 runs long signals at every level with
//! `--round-trip`. The const references, the preconditions, docs, lint,
//! format and zero erasure are checked too.

use crate::stdlib_fips::{Case, Program, erased, module};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use recant_workloads::wavelet::{
    MAX_INT_INPUT, d4_forward_int, d4_forward_int_inplace, d4_inverse_int,
};

const RUN_LINE_LENGTHS: [usize; 5] = [4, 6, 8, 16, 64];
const RUN_LINE_LEVELS: [(usize, u32); 4] = [(8, 2), (24, 3), (32, 4), (64, 5)];
#[cfg(feature = "opt-in")]
const STEPS_LEVELS: [(usize, u32); 3] = [(256, 6), (1024, 8), (4096, 10)];

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 32) as u32
    }

    fn within(&mut self, bound: i32) -> i32 {
        let span = 2 * i64::from(bound) + 1;
        (i64::from(self.next()) % span - i64::from(bound)) as i32
    }
}

/// The edge inputs of length `n`, all within `±2^24`: zero, a constant, a
/// ramp, an impulse, both extremes, alternating extremes, a step, and two
/// signals whose every `P` is a tie: odd samples `±4096` give
/// `P(K3 o) = ±7094.5` and `s1 = ±8192` gives `P((KA + KB) s1) = ±2998.5`.
fn edges(n: usize) -> Vec<Vec<i32>> {
    let m = MAX_INT_INPUT;
    let mut impulse = vec![0; n];
    impulse[n / 2 + 1] = m;
    vec![
        vec![0; n],
        vec![-12345; n],
        (0..n).map(|i| 1000 * i as i32 - 7000).collect(),
        impulse,
        vec![m; n],
        vec![-m; n],
        (0..n).map(|i| if i % 2 == 0 { m } else { -m }).collect(),
        (0..n).map(|i| if i < n / 2 { -m } else { m }).collect(),
        (0..n).map(|i| [1097, 4096][i % 2]).collect(),
        (0..n).map(|i| [-1098, -4096][i % 2]).collect(),
    ]
}

/// Random inputs of length `n`: two within `±2^24` and one over all of `i32`.
fn randoms(n: usize) -> Vec<Vec<i32>> {
    let mut lcg = Lcg(n as u64 + 2129);
    vec![
        (0..n).map(|_| lcg.within(MAX_INT_INPUT)).collect(),
        (0..n).map(|_| lcg.within(1 << 12)).collect(),
        (0..n).map(|_| lcg.next() as i32).collect(),
    ]
}

/// One level of `recant_workloads::wavelet::d4_forward_int_inplace`, which
/// equals `d4_forward_int` interleaved within `±2^24`.
fn forward(x: &[i32]) -> Vec<i32> {
    let mut y = x.to_vec();
    d4_forward_int_inplace(&mut y);
    if x.iter().all(|v| v.unsigned_abs() <= MAX_INT_INPUT as u32) {
        let (s, d) = d4_forward_int(x);
        let interleaved: Vec<i32> = s.iter().zip(&d).flat_map(|(&a, &b)| [a, b]).collect();
        assert_eq!(y, interleaved, "the two reference forms agree");
    }
    y
}

/// `levels` levels: level `l` runs [`forward`] on the samples `x[k 2^l]`.
fn forward_levels(x: &[i32], levels: u32) -> Vec<i32> {
    let mut y = x.to_vec();
    for l in 0..levels {
        let s = 1 << l;
        let a: Vec<i32> = y.iter().step_by(s).copied().collect();
        for (i, v) in forward(&a).into_iter().enumerate() {
            y[i * s] = v;
        }
    }
    y
}

fn words(x: &[i32]) -> Vec<Vec<u32>> {
    vec![x.iter().map(|&v| v as u32).collect()]
}

/// A program whose `main` runs `call` on `x: [i32; n]`.
fn program(n: usize, call: &str) -> Program {
    Program::new("wavelet.rc", &[("x", "i32", n)], &format!("  {call}"))
}

#[test]
fn stdlib_wavelet_d4_forward_matches_recant_workloads_on_both_engines() {
    for n in RUN_LINE_LENGTHS {
        let mut p = program(n, &format!("cant lib::d4_forward::<{n}>(&mut x)"));
        let cases: Vec<Case> = edges(n)
            .into_iter()
            .chain(randoms(n))
            .map(|x| (words(&x), words(&forward(&x))))
            .collect();
        p.expect(&cases);
        p.verify();
    }
}

#[test]
fn stdlib_wavelet_d4_inverse_matches_recant_workloads_on_both_engines() {
    for n in RUN_LINE_LENGTHS {
        let mut p = program(n, &format!("recant lib::d4_forward::<{n}>(&mut x)"));
        let mut lcg = Lcg(n as u64);
        let cases: Vec<Case> = (0..4)
            .map(|_| {
                let s: Vec<i32> = (0..n / 2).map(|_| lcg.within(1 << 24)).collect();
                let d: Vec<i32> = (0..n / 2).map(|_| lcg.within(1 << 24)).collect();
                let c: Vec<i32> = s.iter().zip(&d).flat_map(|(&a, &b)| [a, b]).collect();
                (words(&c), words(&d4_inverse_int(&s, &d)))
            })
            .collect();
        p.expect(&cases);
        p.verify();
    }
}

#[test]
fn stdlib_wavelet_d4_forward_levels_matches_recant_workloads_on_both_engines() {
    for (n, levels) in RUN_LINE_LEVELS {
        let call = format!("cant lib::d4_forward_levels::<{n}, {levels}>(&mut x)");
        let mut p = program(n, &call);
        let cases: Vec<Case> = edges(n)
            .into_iter()
            .chain(randoms(n))
            .map(|x| (words(&x), words(&forward_levels(&x, levels))))
            .collect();
        p.expect(&cases);
        p.verify();
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Tier 2 workload sweep"]
fn stdlib_wavelet_long_signals_match_recant_workloads_with_and_without_opt() {
    for (n, levels) in STEPS_LEVELS {
        for l in [1, levels] {
            let call = format!("cant lib::d4_forward_levels::<{n}, {l}>(&mut x)");
            let p = program(n, &call);
            for x in randoms(n) {
                let after = format!("{:?}", p.store(&words(&forward_levels(&x, l))));
                for opt in [None, Some("--opt")] {
                    let mut extra = vec!["--round-trip"];
                    extra.extend(opt);
                    let result = p.run(&words(&x), &extra);
                    let at = format!("N = {n}, L = {l}, {opt:?}");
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
}

#[test]
fn stdlib_wavelet_const_references_match_recant_workloads() {
    let mut source = "edition \"2027\"\nimport \"std/wavelet.rc\" as wv\n".to_owned();
    source += "const assert wv::D4_K3 == 113512 && wv::D4_KA == 28378 && wv::D4_KB == -4390\n";
    for (n, levels) in RUN_LINE_LENGTHS
        .map(|n| (n, 1))
        .into_iter()
        .chain(RUN_LINE_LEVELS)
    {
        for x in edges(n).into_iter().chain(randoms(n)) {
            source += &format!(
                "const assert wv::d4_forward_ref::<{n}, {levels}>({x:?}) == {:?}\n",
                forward_levels(&x, levels)
            );
        }
    }
    source += "x: u32\nfn main() {\n  x ^= 1\n}\n";
    let file = Temp::with("std-wavelet-consts.rc", &source);
    let result = recant(&["check", file.path().to_str().unwrap()]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

#[test]
fn stdlib_wavelet_preconditions_stop_with_sassert_in_both_directions() {
    let cases = [
        (2, "cant lib::d4_forward::<2>(&mut x)"),
        (5, "cant lib::d4_forward::<5>(&mut x)"),
        (12, "cant lib::d4_forward_levels::<12, 3>(&mut x)"),
        (8, "cant lib::d4_forward_levels::<8, 3>(&mut x)"),
    ];
    for (n, call) in cases {
        let p = program(n, call);
        for extra in [&[][..], &["--backward"]] {
            p.stops(&[vec![0; n]], extra, "SAssert");
        }
    }
    let none = Temp::with(
        "std-wavelet-levels0.rc",
        "edition \"2027\"\nimport \"std/wavelet.rc\" as lib\nx: [i32; 8]\nfn main() {\n  cant lib::d4_forward_levels::<8, 0>(&mut x)\n}\n",
    );
    let result = recant(&["check", none.path().to_str().unwrap()]);
    assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
    assert!(result.err.contains("R-WF-010"), "{result:?}");
}

#[test]
fn stdlib_wavelet_is_canonical_lint_clean_documented_and_erases_nothing() {
    let path = module("wavelet.rc");
    for args in [
        vec!["doc", &path, "--check", "--deny-missing-docs"],
        vec!["lint", &path, "--json"],
        vec!["fmt", "--check", &path],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
    }
    let mut procedures = erased(program(8, "cant lib::d4_forward::<8>(&mut x)").path());
    procedures.extend(erased(
        program(8, "cant lib::d4_forward_levels::<8, 2>(&mut x)").path(),
    ));
    for name in ["d4_forward", "d4_forward_levels", "d4_level"] {
        assert!(procedures.iter().any(|(p, _)| p.contains(name)), "{name}");
    }
    assert!(
        procedures.iter().all(|(_, bits)| *bits == 0),
        "{procedures:?}"
    );
}
