//! `std/lz77.rc` (#2168): `lz77_parse` and `lz77_parse_keep` against
//! `recant_workloads::lz77::parse(&mut Matcher::new(d), 0, n, params)` bit
//! for bit on R-MIR and PISA-T, forward and backward, with
//! `Params::FAST`, `Params::DEFAULT` and a chain limit of 1. The inputs are
//! blocks of fewer than 3 bytes, all bytes equal, a match that reaches the
//! block end, two matches of equal length (the nearest wins), the lazy rule
//! taken and not taken, a hash collision nearer than the real match, random
//! bytes from a small alphabet and from all 256 values, and text-like
//! bytes. Blocks of 1, 2, 3 and 16 bytes run as `// run:` lines, in both
//! forms, and two blocks of 64 bytes through `recant run`. Tier 2 runs the
//! 64-byte inputs in both forms without and with `--opt`; and, in the plain
//! form without `--opt`, 300 equal bytes (a match of 258, which the lazy
//! rule keeps) with `Params::DEFAULT`, 1024 random bytes with each
//! parameter set and 1024 text-like bytes with `Params::DEFAULT`. Chain
//! limits of 2 and 3 run on a block whose third candidate is the longest,
//! so the limit cuts the walk. The preconditions, docs, lint, format and
//! zero erasure are checked too.

use crate::stdlib_fips::{Case, Program, erased, module};
use crate::support::{csv, recant};
use recant_cli::exit::Exit;
use recant_workloads::lz77::{Matcher, Params, Token, parse};
use recant_workloads::qgemm::Lcg;

/// A chain limit of 1 with the lazy rule.
const ONE: Params = Params {
    max_chain: 1,
    lazy: true,
};

/// The parameter sets of the tests.
const PARAMS: [Params; 3] = [Params::FAST, Params::DEFAULT, ONE];

/// A block whose third chain candidate is the longest: `abcd` at 12 has the
/// candidates at 8 and 4 (3 equal bytes each) and then at 0 (4 equal bytes).
const CUT: &[u8; 16] = b"abcdabcXabcYabcd";

/// The limits of a `recant run`: R-MIR fuel and budget, PISA-T steps.
const LIMITS: [&str; 6] = [
    "--fuel",
    "100000000",
    "--budget",
    "100000000",
    "--steps",
    "2000000000",
];

/// The two forms of a program's parse.
#[derive(Clone, Copy, Debug)]
enum Form {
    /// `lz77_parse`.
    Plain,
    /// `lz77_parse_keep` in a `with` setup whose body adds the tokens.
    Keep,
}

const FORMS: [Form; 2] = [Form::Plain, Form::Keep];

/// The word of a token in `std/lz77.rc`: the byte, or `(len << 16) | dist`.
fn word(item: Token) -> u32 {
    match item {
        Token::Literal(b) => u32::from(b),
        Token::Match { len, dist } => (u32::from(len) << 16) | u32::from(dist),
    }
}

/// The tokens of the block `d`, from `recant_workloads::lz77`.
fn reference(d: &[u8], params: Params) -> Vec<u32> {
    parse(&mut Matcher::new(d), 0, d.len(), params)
        .into_iter()
        .map(word)
        .collect()
}

/// `seed` made `n` bytes long: cut, or filled with bytes from `fill`.
fn fit(seed: &[u8], n: usize, fill: &mut Lcg) -> Vec<u8> {
    let mut d: Vec<u8> = seed.iter().copied().take(n).collect();
    while d.len() < n {
        d.push(b'a' + (fill.next_u32() >> 30) as u8);
    }
    d
}

/// Text-like bytes: words of a small vocabulary with spaces, from `seed`.
fn text(n: usize, seed: u32) -> Vec<u8> {
    const WORDS: [&str; 12] = [
        "the", "lazy", "dog", "jumps", "over", "a", "quick", "brown", "fox", "The", "zip", "zap",
    ];
    let mut g = Lcg(seed);
    let mut d = Vec::new();
    while d.len() < n {
        d.extend(WORDS[(g.next_u32() >> 16) as usize % WORDS.len()].bytes());
        d.push(b' ');
    }
    d.truncate(n);
    d
}

/// The edge inputs of `n` bytes, then random and text-like ones from
/// `seed`: all bytes equal; a 7-byte period, whose last match reaches the
/// block end; two earlier matches of equal length; the lazy rule taken
/// (`abc` at `p`, `bcde` at `p + 1`) and not taken (`abcd` at `p`, `bcd` at
/// `p + 1`); a hash collision (`Abcde`) between `p` and the real match;
/// random bytes over 4 letters and over all 256 values; and text.
fn inputs(n: usize, seed: u32) -> Vec<Vec<u8>> {
    let mut g = Lcg(seed);
    let period: Vec<u8> = g.bytes(7);
    let mut seeds: Vec<Vec<u8>> = vec![
        vec![b'z'; n],
        period.iter().cycle().take(n).copied().collect(),
        b"abcXabcYabcZabc".to_vec(),
        b"abcXbcdeYabcdeZ".to_vec(),
        b"abcdXbcdYabcde".to_vec(),
        b"abcdeAbcdeabcde".to_vec(),
    ];
    seeds.push((0..n).map(|_| b'a' + (g.next_u32() >> 30) as u8).collect());
    seeds.push(g.bytes(n));
    seeds.push(text(n, seed));
    seeds.iter().map(|s| fit(s, n, &mut g)).collect()
}

/// `main` on the blocks `t` in `0..count`, one after another: each block is
/// swapped from `ds` into `d` with its zero results from `ts` and `cs`, its
/// tokens are added to `tk` and their number to `c[0]` in the form `form`,
/// and the arrays are swapped back.
fn program(n: usize, params: Params, count: usize, form: Form) -> Program {
    let (chain, lazy) = (params.max_chain, u32::from(params.lazy));
    let swap = format!(
        "      for i in 0..{n} {{\n        d[i] <=> ds[u * {n} + (i as u32)]\n        tk[i] <=> ts[u * {n} + (i as u32)]\n      }}\n      c[0] <=> cs[u]\n"
    );
    let parse = match form {
        Form::Plain => format!(
            "      local k: u32 = 0 {{\n        k <=> c[0]\n        cant lib::lz77_parse::<{n}, {chain}, {lazy}>(&d, &mut tk, &mut k)\n        k <=> c[0]\n      }} delocal k = 0\n"
        ),
        Form::Keep => format!(
            "      with {{\n        let w: lib::Lz77Work<{n}, {chain}>\n        let v: [u32; {n}]\n        let k: u32 = 0\n        cant lib::lz77_parse_keep::<{n}, {chain}, {lazy}>(&d, &mut w, &mut v, &mut k)\n      }} do {{\n        tk += v\n        c[0] += k\n      }}\n"
        ),
    };
    let body = format!(
        "  for t in 0..{count} {{\n    with {{\n      let u: u32 = t as u32\n    }} do {{\n{swap}{parse}{swap}    }}\n  }}"
    );
    Program::new(
        "lz77.rc",
        &[
            ("ds", "u8", count * n),
            ("ts", "u32", count * n),
            ("cs", "u32", count),
            ("d", "u8", n),
            ("tk", "u32", n),
            ("c", "u32", 1),
        ],
        &body,
    )
}

/// The arrays of `program(n, params, blocks.len(), _)` before and after
/// `main`, from `recant_workloads::lz77`.
fn case(n: usize, params: Params, blocks: &[Vec<u8>]) -> Case {
    let (mut before, mut after) = (vec![Vec::new(); 6], vec![Vec::new(); 6]);
    for d in blocks {
        assert_eq!(d.len(), n);
        let mut tokens = reference(d, params);
        let bytes: Vec<u32> = d.iter().map(|&b| u32::from(b)).collect();
        before[0].extend(&bytes);
        after[0].extend(&bytes);
        before[1].extend(vec![0; n]);
        before[2].push(0);
        after[2].push(tokens.len() as u32);
        tokens.resize(n, 0);
        after[1].extend(tokens);
    }
    for (k, len) in [(3, n), (4, n), (5, 1)] {
        before[k] = vec![0; len];
        after[k] = vec![0; len];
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

/// `program(n, params, blocks.len(), form)` for each parameter set of
/// `sets` and each form of `forms` on `blocks` with `extra` flags, through
/// `check_run`.
fn check_blocks(n: usize, blocks: &[Vec<u8>], sets: &[Params], forms: &[Form], extra: &[&str]) {
    for &params in sets {
        let (before, after) = case(n, params, blocks);
        for &form in forms {
            let program = program(n, params, blocks.len(), form);
            let at = format!("{n} bytes, {params:?}, {form:?}, {extra:?}");
            check_run(&program, &before, &after, extra, &at);
        }
    }
}

#[test]
fn stdlib_lz77_run_lines_match_recant_workloads_on_both_engines() {
    let mut sets = vec![(16, inputs(16, 2168))];
    sets.push((1, vec![vec![7], vec![0]]));
    sets.push((2, vec![vec![5, 5], vec![1, 2]]));
    sets.push((3, vec![vec![9, 9, 9], vec![1, 2, 3]]));
    for (n, blocks) in sets {
        for params in PARAMS {
            let cases: Vec<Case> = blocks
                .iter()
                .map(|d| case(n, params, std::slice::from_ref(d)))
                .collect();
            for form in FORMS {
                let at = format!("{n} bytes, {params:?}, {form:?}");
                test_run_lines(program(n, params, 1, form), &cases, &at);
            }
        }
    }
}

#[test]
fn stdlib_lz77_chain_limits_above_one_cut_the_walk_as_recant_workloads() {
    let block = [CUT.to_vec()];
    let limits = [2, 3].map(|max_chain| Params {
        max_chain,
        lazy: false,
    });
    assert_ne!(
        reference(&block[0], limits[0]),
        reference(&block[0], limits[1])
    );
    for params in limits {
        let cases = [case(16, params, &block)];
        for form in FORMS {
            let at = format!("chain limit {}, {form:?}", params.max_chain);
            test_run_lines(program(16, params, 1, form), &cases, &at);
        }
    }
}

#[test]
fn stdlib_lz77_64_byte_blocks_match_recant_workloads_on_both_engines() {
    let blocks = inputs(64, 2168);
    let blocks = [blocks[3].clone(), blocks[8].clone()];
    check_blocks(64, &blocks, &PARAMS, &[Form::Plain], &[]);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Tier 2 workload sweep"]
fn stdlib_lz77_64_byte_blocks_match_recant_workloads_with_and_without_opt() {
    let blocks = inputs(64, 2169);
    for opt in [&[][..], &["--opt"]] {
        check_blocks(64, &blocks, &PARAMS, &FORMS, opt);
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Tier 2 workload sweep"]
fn stdlib_lz77_large_blocks_match_recant_workloads() {
    let equal = [vec![b'z'; 300]];
    check_blocks(300, &equal, &[Params::DEFAULT], &[Form::Plain], &[]);
    let random = [Lcg(2168).bytes(1024)];
    check_blocks(1024, &random, &PARAMS, &[Form::Plain], &[]);
    let text = [text(1024, 2168)];
    check_blocks(1024, &text, &[Params::DEFAULT], &[Form::Plain], &[]);
}

#[test]
fn stdlib_lz77_precondition_stops_with_sassert_in_both_directions() {
    let blocks = inputs(32, 2168);
    let program = program(32, Params::FAST, 1, Form::Plain);
    let (mut start, _) = case(32, Params::FAST, &blocks[..1]);
    start[2] = vec![1];
    for extra in [&[][..], &["--backward"]] {
        program.stops(&start, extra, "SAssert");
    }
    let (mut start, _) = case(32, Params::FAST, &blocks[..1]);
    start[1][0] = 1;
    for extra in [&[][..], &["--backward"]] {
        program.stops(&start, extra, "SAssert");
    }
}

#[test]
fn stdlib_lz77_is_canonical_lint_clean_documented_and_erases_nothing() {
    let path = module("lz77.rc");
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
        procedures.extend(erased(program(16, Params::DEFAULT, 1, form).path()));
    }
    for name in [
        "lz77_hashes",
        "lz77_buckets",
        "lz77_chains",
        "lz77_matches",
        "lz77_fill",
        "lz77_tokens",
        "lz77_parse_keep",
        "lz77_parse",
    ] {
        assert!(procedures.iter().any(|(p, _)| p.contains(name)), "{name}");
    }
    assert!(
        procedures.iter().all(|(_, bits)| *bits == 0),
        "{procedures:?}"
    );
}
