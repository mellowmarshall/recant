//! `std/huffman.rc` (#2163): `limited_lengths`, `limited_lengths_keep`,
//! `canonical_codes` and `count_lengths` against `recant_workloads::huffman`
//! bit for bit on R-MIR and PISA-T, forward and backward, for the DEFLATE
//! alphabets: 19 code-length symbols with limit 7, 30 distance symbols with
//! limit 15 and 286 literal/length symbols with limit 15. The inputs are 0,
//! 1 and 2 used symbols, equal frequencies, frequencies that the limit cuts,
//! random frequencies and frequencies at the 32-bit bound; alphabets of
//! `2^LIMIT` symbols take every symbol. Each program finds the code lengths,
//! in the plain or the kept form, then the canonical codes. The 19-symbol
//! alphabet runs as `// run:` lines and the 30-symbol alphabet through
//! `recant run`; Tier 2 runs both with more random inputs, in both forms,
//! without and with `--opt`, and the 286-symbol alphabet in the plain form
//! without `--opt`. The RFC 1951
//! examples of `canonical_codes`, `count_lengths`, the preconditions, docs,
//! lint, format and zero erasure are checked too.

use crate::stdlib_fips::{Case, Program, erased, module};
use crate::support::{csv, recant};
use recant_cli::exit::Exit;
use recant_workloads::huffman;
use recant_workloads::qgemm::Lcg;

/// The code-length alphabet of DEFLATE: `(N, LIMIT)`.
const CODE_LENGTHS: (usize, u8) = (19, 7);
/// The distance alphabet of DEFLATE.
const DISTANCES: (usize, u8) = (30, 15);
/// The literal/length alphabet of DEFLATE.
#[cfg(feature = "opt-in")]
const LITERALS: (usize, u8) = (286, 15);
/// Alphabets of `2^LIMIT` symbols, where every symbol can be used.
const FULL: [(usize, u8); 2] = [(8, 3), (16, 4)];

/// The limits of a `recant run`: R-MIR fuel and budget, PISA-T steps. One
/// 286-symbol input with every symbol used takes about 42 million PISA-T
/// steps in the plain form.
const LIMITS: [&str; 6] = [
    "--fuel",
    "100000000",
    "--budget",
    "100000000",
    "--steps",
    "2000000000",
];

/// The two forms of a program's code lengths.
#[derive(Clone, Copy, Debug)]
enum Form {
    /// `limited_lengths`.
    Plain,
    /// `limited_lengths_keep` in a `with` setup whose body adds the lengths.
    Keep,
}

const FORMS: [Form; 2] = [Form::Plain, Form::Keep];

/// The largest sum of the frequencies that `limited_lengths` takes with
/// `limit`: the weights of its lists fit 32 bits.
fn max_sum(limit: u8) -> u64 {
    u64::from(u32::MAX) / u64::from(limit.max(2) - 1)
}

/// The edge inputs of `n` symbols, then random ones from `seed`: no used
/// symbol, one (at 0, and in the middle at the largest sum), two, equal
/// frequencies, frequencies `2^(s mod 17)` that the limit cuts, random
/// frequencies with unused symbols, and random frequencies of every symbol
/// near the largest sum.
fn inputs(n: usize, limit: u8, seed: u32) -> Vec<Vec<u32>> {
    let mut g = Lcg(seed);
    let one = |at: usize, f: u32| (0..n).map(|s| if s == at { f } else { 0 }).collect();
    let mut two = vec![0; n];
    two[3] = 5;
    two[n - 1] = 1;
    let cap = max_sum(limit) / n as u64;
    let random = (0..n)
        .map(|_| match g.next_u32() {
            r if r % 4 == 0 => 0,
            r => r % 1000 + 1,
        })
        .collect();
    let bound = (0..n)
        .map(|_| (u64::from(g.next_u32()) % cap + 1) as u32)
        .collect();
    vec![
        vec![0; n],
        one(0, 7),
        one(n / 2, max_sum(limit) as u32),
        two,
        vec![1; n],
        (0..n).map(|s| 1 << (s % 17)).collect(),
        random,
        bound,
    ]
}

/// Random inputs of `2^limit` symbols, every symbol used, from `seed`, and
/// equal frequencies: each code length is `limit`.
fn full_inputs(n: usize, seed: u32) -> Vec<Vec<u32>> {
    let mut g = Lcg(seed);
    let random = (0..n).map(|_| g.next_u32() % 1000 + 1).collect();
    vec![vec![3; n], random, (0..n).map(|s| 1 << (s % 17)).collect()]
}

/// `main` on the inputs `t` in `0..count`, one after another: each input is
/// swapped from `fs` into `f` with its zero results from `ls` and `cs`, its
/// code lengths with limit `limit` are added to `len` in the form `form`,
/// its canonical codes to `code`, and the arrays are swapped back.
fn program(n: usize, limit: u8, count: usize, form: Form) -> Program {
    let swap = format!(
        "      for i in 0..{n} {{\n        f[i] <=> fs[u * {n} + (i as u32)]\n        len[i] <=> ls[u * {n} + (i as u32)]\n        code[i] <=> cs[u * {n} + (i as u32)]\n      }}\n"
    );
    let lengths = match form {
        Form::Plain => format!("      cant lib::limited_lengths::<{n}, {limit}>(&f, &mut len)\n"),
        Form::Keep => format!(
            "      with {{\n        let h: lib::HuffmanWork<{n}, {limit}>\n        let v: [u8; {n}]\n        cant lib::limited_lengths_keep::<{n}, {limit}>(&f, &mut h, &mut v)\n      }} do {{\n        len += v\n      }}\n"
        ),
    };
    let body = format!(
        "  for t in 0..{count} {{\n    with {{\n      let u: u32 = t as u32\n    }} do {{\n{swap}{lengths}      cant lib::canonical_codes::<{n}>(&len, &mut code)\n{swap}    }}\n  }}"
    );
    Program::new(
        "huffman.rc",
        &[
            ("fs", "u32", count * n),
            ("ls", "u8", count * n),
            ("cs", "u16", count * n),
            ("f", "u32", n),
            ("len", "u8", n),
            ("code", "u16", n),
        ],
        &body,
    )
}

/// The arrays of `program(n, limit, freqs.len(), _)` before and after
/// `main`, from `recant_workloads::huffman`.
fn case(n: usize, limit: u8, freqs: &[Vec<u32>]) -> Case {
    let (mut before, mut after) = (vec![Vec::new(); 6], vec![Vec::new(); 6]);
    for f in freqs {
        assert_eq!(f.len(), n);
        let sum: u64 = f.iter().map(|&w| u64::from(w)).sum();
        assert!(sum <= max_sum(limit), "an input past the 32-bit bound");
        let lengths = huffman::limited_lengths(f, limit);
        let codes = huffman::canonical_codes(&lengths);
        before[0].extend(f);
        after[0].extend(f);
        before[1].extend(vec![0; n]);
        after[1].extend(lengths.iter().map(|&l| u32::from(l)));
        before[2].extend(vec![0; n]);
        after[2].extend(codes.iter().map(|&c| u32::from(c)));
    }
    for k in 3..6 {
        before[k] = vec![0; n];
        after[k] = vec![0; n];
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
fn check_run(program: &Program, before: &[Vec<u32>], after: &[Vec<u32>], extra: &[&str], at: &str) {
    let store = csv(&program.store(before));
    let mut args = vec!["run", program.path(), "--store", &store, "--engine", "both"];
    args.extend(LIMITS);
    args.push("--round-trip");
    args.extend(extra);
    let result = recant(&args);
    assert_eq!(result.code, Exit::Ok, "{at}: {}", result.err);
    let after = format!("{:?}", program.store(after));
    for engine in ["mir", "emu"] {
        let line = format!("{engine}: {after}");
        assert!(result.out.lines().any(|l| l == line), "{at}, {engine}");
    }
    assert_eq!(result.out.matches("roundtrip: ok").count(), 2, "{at}");
    assert!(result.out.contains("engines: match"), "{at}");
}

/// Each form of `program(n, limit, freqs.len(), _)` on `freqs` with `extra`
/// flags, through `check_run`.
#[cfg(feature = "opt-in")]
fn check_forms(n: usize, limit: u8, freqs: &[Vec<u32>], extra: &[&str]) {
    let (before, after) = case(n, limit, freqs);
    for form in FORMS {
        let program = program(n, limit, freqs.len(), form);
        let at = format!("({n}, {limit}), {form:?}, {extra:?}");
        check_run(&program, &before, &after, extra, &at);
    }
}

#[test]
fn stdlib_huffman_run_lines_match_recant_workloads_on_both_engines() {
    let (n, limit) = CODE_LENGTHS;
    let mut sets = vec![(n, limit, inputs(n, limit, 2163))];
    sets.extend(FULL.map(|(n, limit)| (n, limit, full_inputs(n, 2163))));
    for (n, limit, freqs) in sets {
        let cases: Vec<Case> = freqs
            .iter()
            .map(|f| case(n, limit, std::slice::from_ref(f)))
            .collect();
        for form in FORMS {
            let at = format!("({n}, {limit}), {form:?}");
            test_run_lines(program(n, limit, 1, form), &cases, &at);
        }
    }
}

#[test]
fn stdlib_huffman_distance_alphabet_matches_recant_workloads_on_both_engines() {
    let (n, limit) = DISTANCES;
    let freqs = inputs(n, limit, 2163);
    let (before, after) = case(n, limit, &[freqs[3].clone(), freqs[6].clone()]);
    let program = program(n, limit, 2, Form::Plain);
    check_run(&program, &before, &after, &[], "(30, 15), Plain");
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Tier 2 workload sweep"]
fn stdlib_huffman_19_and_30_symbols_match_recant_workloads_with_and_without_opt() {
    for (n, limit) in [CODE_LENGTHS, DISTANCES] {
        let mut freqs = inputs(n, limit, 2163);
        freqs.extend(inputs(n, limit, 2164).split_off(6));
        for opt in [&[][..], &["--opt"]] {
            check_forms(n, limit, &freqs, opt);
        }
    }
    for (n, limit) in FULL {
        let freqs = full_inputs(n, 2164);
        for opt in [&[][..], &["--opt"]] {
            check_forms(n, limit, &freqs, opt);
        }
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Tier 2 workload sweep"]
fn stdlib_huffman_literal_alphabet_matches_recant_workloads() {
    let (n, limit) = LITERALS;
    let freqs = inputs(n, limit, 2163);
    let (before, after) = case(n, limit, &freqs);
    let program = program(n, limit, freqs.len(), Form::Plain);
    check_run(&program, &before, &after, &[], "(286, 15), Plain");
}

/// `main` that adds the canonical codes of `lengths` (`N` entries) to
/// `codes`.
fn codes_program(n: usize) -> Program {
    Program::new(
        "huffman.rc",
        &[("lengths", "u8", n), ("codes", "u16", n)],
        &format!("  cant lib::canonical_codes::<{n}>(&lengths, &mut codes)"),
    )
}

#[test]
fn stdlib_huffman_canonical_codes_match_rfc_1951_and_recant_workloads() {
    let rfc = vec![3, 3, 3, 3, 3, 2, 4, 4];
    assert_eq!(
        huffman::canonical_codes(&rfc),
        [0b010, 0b011, 0b100, 0b101, 0b110, 0b00, 0b1110, 0b1111]
    );
    let fixed: Vec<u8> = (0..288)
        .map(|s| match s {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        })
        .collect();
    let gaps = vec![0, 4, 0, 1, 4, 0, 3, 4, 0, 4, 0, 0, 3, 0, 4, 0, 0, 0, 4];
    for lengths in [rfc, fixed, gaps, vec![0; 19]] {
        let n = lengths.len();
        let codes = huffman::canonical_codes(&lengths);
        let words = lengths.iter().map(|&l| u32::from(l)).collect::<Vec<_>>();
        let case = (
            vec![words.clone(), vec![0; n]],
            vec![words, codes.iter().map(|&c| u32::from(c)).collect()],
        );
        test_run_lines(codes_program(n), &[case], &format!("{n} lengths"));
    }
}

#[test]
fn stdlib_huffman_count_lengths_matches_recant_workloads() {
    let mut g = Lcg(2163);
    let mut cases = Vec::new();
    for t in 0..6 {
        let lengths: Vec<u8> = g.bytes(16);
        let counts: Vec<u16> = (0..16)
            .map(|i| match (t, i % 3) {
                (0, _) => 0,
                (1, _) | (_, 0) => u16::MAX,
                _ => (g.next_u32() >> 16) as u16,
            })
            .collect();
        let mut expected: [u16; 16] = counts.clone().try_into().unwrap();
        huffman::count_lengths(&lengths.clone().try_into().unwrap(), &mut expected);
        let words = lengths.iter().map(|&l| u32::from(l)).collect::<Vec<_>>();
        cases.push((
            vec![
                words.clone(),
                counts.iter().map(|&c| u32::from(c)).collect(),
            ],
            vec![words, expected.iter().map(|&c| u32::from(c)).collect()],
        ));
    }
    let program = Program::new(
        "huffman.rc",
        &[("lengths", "u8", 16), ("counts", "u16", 16)],
        "  cant lib::count_lengths(&lengths, &mut counts)",
    );
    test_run_lines(program, &cases, "count_lengths");
}

#[test]
fn stdlib_huffman_preconditions_stop_with_sassert_in_both_directions() {
    let lengths = |n: usize, limit: u8, form: Form| {
        let call = match form {
            Form::Plain => format!("  cant lib::limited_lengths::<{n}, {limit}>(&f, &mut len)"),
            Form::Keep => format!(
                "  with {{\n    let h: lib::HuffmanWork<{n}, {limit}>\n    cant lib::limited_lengths_keep::<{n}, {limit}>(&f, &mut h, &mut len)\n  }} do {{}}"
            ),
        };
        Program::new("huffman.rc", &[("f", "u32", n), ("len", "u8", n)], &call)
    };
    let mut too_many = vec![1; 19];
    too_many[0] = 0;
    too_many[1] = 0;
    let mut too_heavy = vec![0; 30];
    too_heavy[4] = (max_sum(15) + 1) as u32;
    let mut stops = Vec::new();
    for form in FORMS {
        stops.push((lengths(1, 7, form), vec![vec![5], vec![0]]));
        stops.push((lengths(19, 16, form), vec![vec![1; 19], vec![0; 19]]));
        stops.push((lengths(19, 4, form), vec![too_many.clone(), vec![0; 19]]));
        stops.push((lengths(30, 15, form), vec![too_heavy.clone(), vec![0; 30]]));
    }
    let mut long = vec![0; 19];
    long[2] = 16;
    stops.push((codes_program(19), vec![long, vec![0; 19]]));
    for (program, start) in &stops {
        for extra in [&[][..], &["--backward"]] {
            program.stops(start, extra, "SAssert");
        }
    }
}

#[test]
fn stdlib_huffman_is_canonical_lint_clean_documented_and_erases_nothing() {
    let path = module("huffman.rc");
    for args in [
        vec!["doc", &path, "--check", "--deny-missing-docs"],
        vec!["lint", &path, "--json"],
        vec!["fmt", "--check", &path],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let count = Program::new(
        "huffman.rc",
        &[("lengths", "u8", 16), ("counts", "u16", 16)],
        "  cant lib::count_lengths(&lengths, &mut counts)",
    );
    let mut procedures = erased(count.path());
    for form in FORMS {
        procedures.extend(erased(program(19, 7, 1, form).path()));
    }
    for name in [
        "count_lengths",
        "canonical_codes",
        "huffman_check",
        "huffman_leaves",
        "huffman_lists",
        "huffman_select",
        "huffman_fill",
        "huffman_lengths_acc",
        "limited_lengths_keep",
        "limited_lengths",
    ] {
        assert!(procedures.iter().any(|(p, _)| p.contains(name)), "{name}");
    }
    assert!(
        procedures.iter().all(|(_, bits)| *bits == 0),
        "{procedures:?}"
    );
}
