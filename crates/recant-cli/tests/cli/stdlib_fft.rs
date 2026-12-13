//! `std/fft.rc` (#2009): the radix-2 Q15 FFT against
//! `recant_workloads::fft::fft_q15` bit for bit on R-MIR and PISA-T, forward
//! and backward, on a single tone, 50 Hz and 60 Hz fundamentals with
//! harmonics 3, 5 and 7, an impulse and random inputs; `harmonic_mag2` and
//! `fft_bitrev` in the same runs. N = 8, 16 and 32 fit `recant test`'s
//! default emulator step limit and run as `// run:` lines; N = 64, 128 and
//! 256 do not. Tier 2 runs every N on all five inputs at once through
//! `recant run --steps`, with and without `--opt`. The const references, the
//! twiddle table, the preconditions, docs, lint, format and zero erasure are
//! checked too.

use crate::stdlib_fips::{Case, Program, erased, module};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use recant_workloads::fft::{Cq15, fft_q15, quarter_cos_q15, twiddle_q15};

const RUN_LINE_LENGTHS: [usize; 3] = [8, 16, 32];
const STEPS_LENGTHS: [usize; 3] = [64, 128, 256];

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 32) as u32
    }
}

fn q15(v: f64) -> i16 {
    (v * 32767.0).round() as i16
}

/// A grid waveform with 16 samples per cycle of the fundamental (800 Hz for
/// 50 Hz, 960 Hz for 60 Hz): harmonics 1, 3, 5 and 7 with amplitudes `amp`
/// and phases `phase`, so harmonic `h` lands on bin `h * N / 16`.
fn grid(n: usize, amp: [f64; 4], phase: [f64; 4]) -> Vec<Cq15> {
    (0..n)
        .map(|i| {
            let t = i as f64;
            let v = [1.0, 3.0, 5.0, 7.0]
                .iter()
                .zip(amp.iter().zip(phase))
                .map(|(h, (a, p))| a * (std::f64::consts::TAU * h * t / 16.0 + p).cos())
                .sum();
            Cq15 { re: q15(v), im: 0 }
        })
        .collect()
}

/// The five inputs of length `n`, in order: a complex tone on bin
/// `3n / 16 + 1`, the 50 Hz and 60 Hz grid waveforms, an impulse and full-range
/// random values (which reach the saturation).
fn inputs(n: usize) -> [Vec<Cq15>; 5] {
    let k = (3 * n / 16 + 1) as f64;
    let tone = (0..n)
        .map(|i| {
            let a = std::f64::consts::TAU * k * i as f64 / n as f64;
            Cq15 {
                re: q15(0.9 * a.cos()),
                im: q15(-0.9 * a.sin()),
            }
        })
        .collect();
    let mut impulse = vec![Cq15::default(); n];
    impulse[0].re = i16::MAX;
    let mut lcg = Lcg(n as u64);
    let random = (0..n)
        .map(|_| Cq15 {
            re: lcg.next() as i16,
            im: (lcg.next() >> 16) as i16,
        })
        .collect();
    [
        tone,
        grid(n, [0.6, 0.15, 0.08, 0.04], [0.0, 0.5, 1.0, 1.5]),
        grid(n, [0.5, 0.1, 0.12, 0.06], [0.3, 2.0, 0.7, 2.6]),
        impulse,
        random,
    ]
}

/// The bins of harmonics 1, 3, 5 and 7 of the grid inputs.
fn bins(n: usize) -> [u32; 4] {
    [1, 3, 5, 7].map(|h| (h * n / 16) as u32)
}

fn words(xs: &[Cq15]) -> [Vec<u32>; 2] {
    [
        xs.iter().map(|c| i32::from(c.re) as u32).collect(),
        xs.iter().map(|c| i32::from(c.im) as u32).collect(),
    ]
}

/// What one input becomes: its bit-reversed order (`fft_bitrev`), the
/// transform (`fft_q15`) and the squared magnitudes of `bins` (`harmonic_mag2`).
fn expect(x: &[Cq15]) -> (Vec<Cq15>, Vec<Cq15>, Vec<u32>) {
    let n = x.len();
    let y = fft_q15(x);
    let mag2 = bins(n)
        .iter()
        .map(|&b| {
            let (re, im) = (i64::from(y[b as usize].re), i64::from(y[b as usize].im));
            (re * re + im * im) as u32
        })
        .collect();
    let rev = (0..n)
        .map(|i| x[i.reverse_bits() >> (usize::BITS - n.trailing_zeros())])
        .collect();
    (rev, y, mag2)
}

/// `main` on the inputs `t` in `0..count`, one after another: each input is
/// swapped from `xsr`/`xsi` into the work arrays with its zero result arrays
/// from `ysr`/`ysi`/`mags`, transformed, measured and bit-reversed, and
/// swapped back.
fn program(n: usize, count: usize) -> Program {
    let swap = format!(
        "      for i in 0..{n} {{\n        xr[i] <=> xsr[u * {n} + (i as u32)]\n        xi[i] <=> xsi[u * {n} + (i as u32)]\n        yr[i] <=> ysr[u * {n} + (i as u32)]\n        yi[i] <=> ysi[u * {n} + (i as u32)]\n      }}\n      for k in 0..4 {{\n        mag2[k] <=> mags[u * 4 + (k as u32)]\n      }}\n"
    );
    let body = format!(
        "  for t in 0..{count} {{\n    with {{\n      let u: u32 = t as u32\n    }} do {{\n{swap}      cant lib::fft_q15::<{n}>(&xr, &xi, &mut yr, &mut yi)\n      cant lib::harmonic_mag2::<{n}, 4>(&yr, &yi, &bins, &mut mag2)\n      cant lib::fft_bitrev::<{n}>(&mut xr, &mut xi)\n{swap}    }}\n  }}"
    );
    let all = count * n;
    Program::new(
        "fft.rc",
        &[
            ("xsr", "i32", all),
            ("xsi", "i32", all),
            ("ysr", "i32", all),
            ("ysi", "i32", all),
            ("bins", "u32", 4),
            ("mags", "u32", 4 * count),
            ("xr", "i32", n),
            ("xi", "i32", n),
            ("yr", "i32", n),
            ("yi", "i32", n),
            ("mag2", "u32", 4),
        ],
        &body,
    )
}

/// The arrays of `program(n, inputs.len())` before and after `main`.
fn case(n: usize, inputs: &[Vec<Cq15>]) -> Case {
    let (mut before, mut after) = (vec![Vec::new(); 11], vec![Vec::new(); 11]);
    for x in inputs {
        let (rev, y, mag2) = expect(x);
        let zero = vec![Cq15::default(); n];
        for (i, w) in [words(x), words(&zero)].concat().into_iter().enumerate() {
            before[i].extend(w);
        }
        for (i, w) in [words(&rev), words(&y)].concat().into_iter().enumerate() {
            after[i].extend(w);
        }
        before[5].extend([0; 4]);
        after[5].extend(mag2);
    }
    before[4] = bins(n).to_vec();
    after[4] = bins(n).to_vec();
    for k in 6..11 {
        let len = if k == 10 { 4 } else { n };
        before[k] = vec![0; len];
        after[k] = vec![0; len];
    }
    (before, after)
}

#[test]
fn stdlib_fft_q15_run_lines_match_recant_workloads_on_both_engines() {
    for n in RUN_LINE_LENGTHS {
        let mut program = program(n, 1);
        let cases: Vec<Case> = inputs(n)
            .iter()
            .map(|x| case(n, std::slice::from_ref(x)))
            .collect();
        program.expect(&cases);
        let result = recant(&["test", program.path(), "--engine", "both"]);
        assert_eq!(result.code, Exit::Ok, "N = {n}: {result:?}");
        assert!(
            result.out.contains("5/5 vectors passed (0 failed)"),
            "N = {n}: {result:?}"
        );
    }
}

#[test]
#[ignore = "tier2"]
fn tier2_stdlib_fft_q15_matches_recant_workloads_for_every_length_with_and_without_opt() {
    let _budget = recant_meter_budgets::budget!();
    for n in RUN_LINE_LENGTHS.into_iter().chain(STEPS_LENGTHS) {
        let inputs = inputs(n);
        let program = program(n, inputs.len());
        let (before, after) = case(n, &inputs);
        let after = format!("{:?}", program.store(&after));
        for opt in [None, Some("--opt")] {
            let mut extra = vec!["--round-trip"];
            extra.extend(opt);
            let result = program.run(&before, &extra);
            assert_eq!(result.code, Exit::Ok, "N = {n}, {opt:?}: {}", result.err);
            for engine in ["mir", "emu"] {
                let line = format!("{engine}: {after}");
                assert!(
                    result.out.lines().any(|l| l == line),
                    "N = {n}, {opt:?}, {engine}"
                );
            }
            assert_eq!(result.out.matches("roundtrip: ok").count(), 2, "N = {n}");
            assert!(result.out.contains("engines: match"), "N = {n}");
        }
    }
}

#[test]
fn stdlib_fft_const_references_and_twiddles_match_recant_workloads() {
    let mut source = "edition \"2027\"\nimport \"std/fft.rc\" as fft\n".to_owned();
    for m in 0..=64 {
        let c = quarter_cos_q15(16 * m);
        source += &format!("const assert fft::FFT_QCOS[{m}] == {c}\n");
    }
    for k in 0..128 {
        let (c, s) = twiddle_q15(16 * k);
        source += &format!(
            "const assert fft::FFT_TW_RE[{k}] == {c} && fft::FFT_TW_IM[{k}] == {}\n",
            -s
        );
    }
    for n in RUN_LINE_LENGTHS.into_iter().chain(STEPS_LENGTHS) {
        let x = &inputs(n)[4];
        let y = fft_q15(x);
        let part = |v: &[Cq15], re: bool| {
            let w: Vec<i16> = v.iter().map(|c| if re { c.re } else { c.im }).collect();
            format!("{w:?}")
        };
        source += &format!(
            "const assert fft::fft_q15_ref::<{n}>({}, {}) == ({}, {})\n",
            part(x, true),
            part(x, false),
            part(&y, true),
            part(&y, false),
        );
    }
    source += "x: u32\nfn main() {\n  x ^= 1\n}\n";
    let file = Temp::with("std-fft-consts.rc", &source);
    let result = recant(&["check", file.path().to_str().unwrap()]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

#[test]
fn stdlib_fft_preconditions_stop_with_sassert_in_both_directions() {
    let length = Program::new(
        "fft.rc",
        &[
            ("xr", "i32", 4),
            ("xi", "i32", 4),
            ("yr", "i32", 4),
            ("yi", "i32", 4),
        ],
        "  cant lib::fft_q15::<4>(&xr, &xi, &mut yr, &mut yi)",
    );
    let bin = Program::new(
        "fft.rc",
        &[
            ("xr", "i32", 8),
            ("xi", "i32", 8),
            ("bins", "u32", 1),
            ("mag2", "u32", 1),
        ],
        "  cant lib::harmonic_mag2::<8, 1>(&xr, &xi, &bins, &mut mag2)",
    );
    let zero4 = vec![vec![0; 4]; 4];
    let bin8 = vec![vec![0; 8], vec![0; 8], vec![8], vec![0]];
    for (program, start) in [(&length, &zero4), (&bin, &bin8)] {
        for extra in [&[][..], &["--backward"]] {
            program.stops(start, extra, "SAssert");
        }
    }
}

#[test]
fn stdlib_fft_is_canonical_lint_clean_documented_and_erases_nothing() {
    let path = module("fft.rc");
    for args in [
        vec!["doc", &path, "--json"],
        vec!["lint", &path, "--json"],
        vec!["fmt", "--check", &path],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
    }
    let program = program(16, 1);
    let procedures = erased(program.path());
    for name in [
        "fft_q15",
        "fft_bfly_q15",
        "fft_bitrev",
        "harmonic_mag2",
        "fft_twiddles",
    ] {
        assert!(procedures.iter().any(|(p, _)| p.contains(name)), "{name}");
    }
    assert!(
        procedures.iter().all(|(_, bits)| *bits == 0),
        "{procedures:?}"
    );
}
