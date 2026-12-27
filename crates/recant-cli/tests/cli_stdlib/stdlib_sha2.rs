//! `std/sha2.rc` (#2000): the FIPS 180-4 run lines of the module and
//! generated compressions against `recant_workloads::sha256` on R-MIR and
//! PISA-T, without and with `--opt`, with round trips; the same for
//! `sha256_compress_ct` on `secret` words (#2183); the zero `next` guard;
//! the in-place update, its 256-bit burn and its SHorizon.

use crate::stdlib_fips::{LIMITS, Program, erased, module, named};
use crate::support::{csv, recant};
use recant_ast::runs::{Outcome, runs};
use recant_cli::exit::Exit;
use recant_workloads::sha256;

/// The FIPS 180-4 one-block example message.
const ABC: &[u8] = b"abc";
/// The FIPS 180-4 two-block example message of 448 bits.
const ABCDBCDE: &[u8] = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
/// A two-block message of 896 bits.
const ABCDEFGH: &[u8] = b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu";
/// The SHA-256 initial hash value `H(0)` (FIPS 180-4 section 5.3.3).
const IV: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

/// The big-endian words of `bytes`.
fn words(bytes: &[u8]) -> Vec<u32> {
    bytes
        .chunks(4)
        .map(|c| u32::from_be_bytes(c.try_into().unwrap()))
        .collect()
}

/// Each padded block of `msg` as `(prev, block, next)` words: the chaining
/// value before the block, the block and the chaining value after it.
fn chain(msg: &[u8]) -> Vec<(Vec<u32>, Vec<u32>, Vec<u32>)> {
    let mut h = IV;
    sha256::pad(msg)
        .iter()
        .map(|block| {
            let prev = h.to_vec();
            sha256::compress(&mut h, block);
            (prev, words(block), h.to_vec())
        })
        .collect()
}

fn holds(store: &[u32], part: &[u32]) -> bool {
    store.windows(part.len()).any(|w| w == part)
}

#[test]
fn stdlib_sha2_fips_180_4_run_lines_on_both_engines_with_and_without_opt() {
    assert_eq!(words(&sha256::digest(ABC))[0], 0xba7816bf);
    assert_eq!(words(&sha256::digest(ABCDBCDE))[0], 0x248d6a61);
    let path = module("sha2.rc");
    let result = recant(&["check", &path]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    for opt in [None, Some("--opt")] {
        let mut args = vec!["test", &path, "--engine", "both"];
        args.extend(opt);
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        assert!(
            result.out.contains("2/2 vectors passed (0 failed)"),
            "{result:?}"
        );
    }
    let source = std::fs::read_to_string(&path).unwrap();
    let lines = runs(&source).unwrap();
    let messages: [[&[u8]; 2]; 2] = [[ABC, ABCDBCDE], [b"", ABCDEFGH]];
    assert_eq!(lines.len(), messages.len());
    for (run, pair) in lines.iter().zip(messages) {
        let Outcome::Ok(end) = &run.want else {
            panic!("{run:?}")
        };
        for msg in pair {
            let blocks = chain(msg);
            assert_eq!(blocks.last().unwrap().2, words(&sha256::digest(msg)));
            for (_, block, next) in blocks {
                assert!(holds(&run.start, &block), "{msg:?}: block in the start");
                assert!(holds(end, &next), "{msg:?}: chaining value in the end");
            }
        }
        let store = csv(&run.start);
        let mut args = vec!["run", &path, "--store", &store, "--engine", "both"];
        args.push("--round-trip");
        args.extend(LIMITS);
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        assert_eq!(result.out.matches("roundtrip: ok").count(), 2, "{result:?}");
        assert!(result.out.contains("engines: match"), "{result:?}");
    }
}

#[test]
fn stdlib_sha2_compress_matches_recant_workloads_on_both_engines() {
    let mut program = Program::new(
        "sha2.rc",
        &[("prev", "u32", 8), ("block", "u32", 16), ("next", "u32", 8)],
        "  cant lib::sha256_compress(&mut next, &prev, &block)",
    );
    let mut cases = Vec::new();
    for len in [0usize, 1, 55, 56, 63, 64, 119] {
        let msg: Vec<u8> = (0..len).map(|i| (i * 37 + 11) as u8).collect();
        for (prev, block, next) in chain(&msg) {
            let before = vec![prev.clone(), block.clone(), vec![0; 8]];
            cases.push((before, vec![prev, block, next]));
        }
    }
    assert_eq!(cases.len(), 11);
    program.expect(&cases);
    program.verify();
}

/// `sha256_compress_ct` on `secret` arrays gives the same chaining values,
/// one compression for each run line, with and without `--opt`, and a
/// nonzero `next` stops it in both directions.
#[test]
fn stdlib_sha2_compress_ct_matches_recant_workloads_on_both_engines() {
    let arrays = [
        ("secret prev", "u32", 8),
        ("secret block", "u32", 16),
        ("secret next", "u32", 8),
    ];
    let body = "  cant lib::sha256_compress_ct(&mut next, &prev, &block)";
    let mut program = Program::new("sha2.rc", &arrays, body);
    let mut cases = Vec::new();
    for len in [0usize, 55, 56, 119] {
        let msg: Vec<u8> = (0..len).map(|i| (i * 53 + 5) as u8).collect();
        for (prev, block, next) in chain(&msg) {
            let before = vec![prev.clone(), block.clone(), vec![0; 8]];
            cases.push((before, vec![prev, block, next]));
        }
    }
    assert_eq!(cases.len(), 6);
    program.expect(&cases);
    program.verify();
    let stops = Program::new("sha2.rc", &arrays, body);
    let (prev, block, _) = chain(ABC).remove(0);
    let mut next = vec![0; 8];
    next[0] = 1;
    for extra in [&[][..], &["--backward"]] {
        stops.stops(
            &[prev.clone(), block.clone(), next.clone()],
            extra,
            "SAssert",
        );
    }
}

#[test]
fn stdlib_sha2_compress_stops_on_a_nonzero_next_in_both_directions() {
    let program = Program::new(
        "sha2.rc",
        &[("prev", "u32", 8), ("block", "u32", 16), ("next", "u32", 8)],
        "  cant lib::sha256_compress(&mut next, &prev, &block)",
    );
    let (prev, block, _) = chain(ABC).remove(0);
    let mut next = vec![0; 8];
    next[7] = 1;
    for extra in [&[][..], &["--backward"]] {
        program.stops(
            &[prev.clone(), block.clone(), next.clone()],
            extra,
            "SAssert",
        );
    }
}

#[test]
fn stdlib_sha2_block_burns_only_the_previous_chaining_value() {
    let program = Program::new(
        "sha2.rc",
        &[("state", "u32", 8), ("block", "u32", 16)],
        "  cant lib::sha256_block(&mut state, &block)",
    );
    for extra in [&[][..], &["--opt"]] {
        for (prev, block, next) in chain(ABCDBCDE) {
            let out = program.named_run(&[prev, block.clone()], extra);
            assert_eq!(named(&out, "state"), next, "{out}");
            program.stops(&[next, block], &["--backward"], "SHorizon");
        }
    }
    let costs = erased(program.path());
    assert!(costs.len() >= 4, "{costs:?}");
    for (name, bits) in costs {
        let burns = name == "main" || name.starts_with("lib::sha256_block");
        assert_eq!(bits, if burns { 256 } else { 0 }, "{name}");
    }
    for (name, bits) in erased(&module("sha2.rc")) {
        assert_eq!(bits, 0, "{name}");
    }
}
