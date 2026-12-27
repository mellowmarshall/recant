//! `std/permute.rc` (#1514): the 8x8 and 32x32 bit-matrix transposes, the
//! 4x4 byte shuffle, bit reversal, Move-to-Front coding and swap schedules
//! against independent Rust references on MIR and PISA-T with `--opt`,
//! involutions, round trips, SAssert stops, zero-erasure cost, formatting,
//! lint and docs.

use crate::support::{Temp, csv, examples_dir, recant};
use recant_cli::exit::Exit;

const FUEL: [&str; 4] = ["--fuel", "10000000", "--budget", "10000000"];

fn transpose(rows: &[u32]) -> Vec<u32> {
    let n = rows.len();
    let mut out = vec![0; n];
    for (i, row) in rows.iter().enumerate() {
        for (j, o) in out.iter_mut().enumerate() {
            *o |= ((row >> j) & 1) << i;
        }
    }
    out
}

fn byte_shuffle(w: &[u32]) -> Vec<u32> {
    let bytes: Vec<[u8; 4]> = w.iter().map(|x| x.to_le_bytes()).collect();
    (0..4)
        .map(|k| u32::from_le_bytes(std::array::from_fn(|j| bytes[j][k])))
        .collect()
}

fn bitrev(a: &[u32]) -> Vec<u32> {
    let bits = a.len().trailing_zeros();
    let mut out = vec![0; a.len()];
    for (i, &x) in a.iter().enumerate() {
        out[i.reverse_bits() >> (usize::BITS - bits)] = x;
    }
    out
}

fn mtf(data: &[u32], alpha: &[u32]) -> (Vec<u32>, Vec<u32>) {
    let mut table = alpha.to_vec();
    let mut out = Vec::new();
    for &x in data {
        let pos = table.iter().position(|&a| a == x).unwrap();
        out.push(pos as u32);
        let sym = table.remove(pos);
        table.insert(0, sym);
    }
    (out, table)
}

fn fisher_yates(a: &[u32], swaps: &[u32]) -> Vec<u32> {
    let mut out = a.to_vec();
    for (i, &j) in swaps.iter().enumerate() {
        out.swap(i, j as usize);
    }
    out
}

fn xorshift(seed: &mut u32) -> u32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    *seed
}

#[test]
fn stdlib_permute_references_match_hand_vectors() {
    let diag: Vec<u32> = (0..8).map(|i| 1 << i).collect();
    assert_eq!(transpose(&diag), diag);
    assert_eq!(transpose(&[0xFF, 0, 0, 0, 0, 0, 0, 0]), vec![1; 8]);
    assert_eq!(
        transpose(&[0x80, 0x41, 3, 0, 0, 0, 0, 0]),
        [6, 4, 0, 0, 0, 0, 2, 1]
    );
    let w = [0x0302_0100, 0x0706_0504, 0x0b0a_0908, 0x0f0e_0d0c];
    assert_eq!(
        byte_shuffle(&w),
        [0x0c08_0400, 0x0d09_0501, 0x0e0a_0602, 0x0f0b_0703]
    );
    assert_eq!(bitrev(&[0, 1, 2, 3, 4, 5, 6, 7]), [0, 4, 2, 6, 1, 5, 3, 7]);
    let banana: Vec<u32> = b"banana".iter().map(|&b| u32::from(b)).collect();
    let (code, table) = mtf(&banana, &[97, 98, 110]);
    assert_eq!((code, table), (vec![1, 1, 2, 1, 1, 1], vec![97, 110, 98]));
    let swapped = fisher_yates(&[10, 20, 30, 40], &[3, 1, 3, 3]);
    assert_eq!(swapped, [40, 20, 10, 30]);
}

/// A generated program over arrays only: compiler slots, then the arrays.
struct Harness {
    file: Temp,
    vars: usize,
}

impl Harness {
    fn new(arrays: &[(&str, &str, usize)], body: &str) -> Self {
        let mut source = "edition \"2027\"\nimport \"std/permute.rc\" as lib\n".to_owned();
        for (name, ty, len) in arrays {
            source += &format!("{name}: [{ty}; {len}]\n");
        }
        source += &format!("fn main() {{\n{body}\n}}\n");
        let file = Temp::with("std-permute.rc", &source);
        let parsed = recant_syntax::contracts::parse_file(file.path(), &source)
            .unwrap_or_else(|d| panic!("{source}\n{d:?}"));
        Harness {
            file,
            vars: parsed.program.vars.len(),
        }
    }

    fn path(&self) -> &str {
        self.file.path().to_str().unwrap()
    }

    fn store(&self, words: &[u32]) -> Vec<u32> {
        let mut all = vec![0; self.vars];
        all.extend_from_slice(words);
        all
    }

    /// Append run lines, check them on both engines with `--opt`, and
    /// round-trip the first start store.
    fn verify(self, cases: &[(Vec<u32>, Vec<u32>)]) {
        let mut source = std::fs::read_to_string(self.file.path()).unwrap();
        for (before, after) in cases {
            source += &format!(
                "// run: {:?} -> {:?} with fuel 10000000 with budget 10000000\n",
                self.store(before),
                self.store(after)
            );
        }
        std::fs::write(self.file.path(), source).unwrap();
        let result = recant(&["test", self.path(), "--engine", "both", "--opt"]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        let n = cases.len();
        let passed = format!("{n}/{n} vectors passed (0 failed)");
        assert!(result.out.contains(&passed), "{result:?}");
        let store = csv(&self.store(&cases[0].0));
        let mut args = vec!["run", self.path(), "--store", &store];
        args.extend(["--round-trip", "--engine", "both"]);
        args.extend(FUEL);
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        assert_eq!(result.out.matches("roundtrip: ok").count(), 2, "{result:?}");
        assert!(result.out.contains("engines: match"), "{result:?}");
    }

    /// Run `words` forward or backward on both engines and expect SAssert.
    fn stops(&self, words: &[u32], backward: bool) {
        let store = csv(&self.store(words));
        let mut args = vec!["run", self.path(), "--store", &store, "--engine", "both"];
        args.extend(FUEL);
        if backward {
            args.push("--backward");
        }
        let result = recant(&args);
        assert_ne!(result.code, Exit::Ok, "{result:?}");
        assert!(result.out.contains("mir: stop SAssert"), "{result:?}");
        assert!(result.out.contains("emu: stop SAssert"), "{result:?}");
    }
}

const ALL: [(&str, &str, usize); 9] = [
    ("r8", "u8", 8),
    ("r32", "u32", 32),
    ("w", "u32", 4),
    ("b2", "u32", 2),
    ("b16", "u32", 16),
    ("d", "u8", 8),
    ("al", "u8", 4),
    ("fa", "u32", 8),
    ("fs", "u32", 8),
];

/// One input per transform: `(r8, r32, w, b2, b16, d, al, fa, fs)`.
type Case = [Vec<u32>; 9];

/// Zero, diagonal, all-one, anti-diagonal, corner-bit and pseudo-random
/// matrices; repeated, sorted, reverse, front-only and random MTF streams;
/// identity, reversing and random swap schedules.
fn cases() -> Vec<Case> {
    let mut seed = 0x1514_2027;
    let mut rand =
        |n: usize, m: u32| -> Vec<u32> { (0..n).map(|_| xorshift(&mut seed) & m).collect() };
    let iota = |n: u32| -> Vec<u32> { (0..n).collect() };
    let words = vec![0x0302_0100, 0x0706_0504, 0x0b0a_0908, 0x0f0e_0d0c];
    let corner = |n: usize, top: u32| -> Vec<u32> {
        let mut v = vec![0; n];
        v[0] = top;
        v
    };
    let mut rows = vec![
        [vec![0; 8], vec![0; 32], vec![0; 4]],
        [
            (0..8).map(|i| 1 << i).collect(),
            (0..32).map(|i| 1 << i).collect(),
            words.clone(),
        ],
        [vec![0xFF; 8], vec![u32::MAX; 32], vec![u32::MAX; 4]],
        [
            (0..8).map(|i| 0x80 >> i).collect(),
            (0..32).map(|i| 0x8000_0000 >> i).collect(),
            vec![0xFF00_0000, 0x00FF_0000, 0x0000_FF00, 0x0000_00FF],
        ],
        [
            corner(8, 0x80),
            corner(32, 0x8000_0000),
            corner(4, 0xFF00_0000),
        ],
    ];
    rows.push([rand(8, 0xFF), rand(32, u32::MAX), rand(4, u32::MAX)]);
    rows.push([rand(8, 0xFF), rand(32, u32::MAX), rand(4, u32::MAX)]);
    let mtf_cases: Vec<(Vec<u32>, Vec<u32>)> = vec![
        (vec![2; 8], iota(4)),
        (vec![0, 0, 1, 1, 2, 2, 3, 3], iota(4)),
        (vec![3, 3, 2, 2, 1, 1, 0, 0], iota(4)),
        (vec![255; 8], vec![255, 0, 128, 7]),
        (vec![7, 128, 0, 255, 255, 0, 128, 7], vec![255, 0, 128, 7]),
        (
            rand(8, 3)
                .iter()
                .map(|&i| [9, 200, 1, 77][i as usize])
                .collect(),
            vec![200, 77, 9, 1],
        ),
        (vec![1, 0, 1, 0, 1, 0, 1, 0], vec![1, 0, 2, 3]),
    ];
    let mut swaps = vec![iota(8), vec![7, 6, 5, 4, 4, 5, 6, 7], vec![7; 8]];
    swaps.push((0..8).map(|i| i + rand(1, u32::MAX)[0] % (8 - i)).collect());
    let mut out = Vec::new();
    for (k, [r8, r32, w]) in rows.into_iter().enumerate() {
        let (d, al) = mtf_cases[k].clone();
        let fs = swaps[k % swaps.len()].clone();
        let b2 = rand(2, u32::MAX);
        let b16 = if k == 0 { iota(16) } else { rand(16, u32::MAX) };
        let fa = rand(8, u32::MAX);
        out.push([r8, r32, w, b2, b16, d, al, fa, fs]);
    }
    out
}

fn forward(c: &Case) -> Vec<u32> {
    let (d, al) = mtf(&c[5], &c[6]);
    [
        transpose(&c[0]),
        transpose(&c[1]),
        byte_shuffle(&c[2]),
        bitrev(&c[3]),
        bitrev(&c[4]),
        d,
        al,
        fisher_yates(&c[7], &c[8]),
        c[8].clone(),
    ]
    .concat()
}

#[test]
fn stdlib_permute_all_six_transforms_match_references_on_both_engines() {
    let rows: Vec<_> = cases().iter().map(|c| (c.concat(), forward(c))).collect();
    let h = Harness::new(
        &ALL,
        "  cant lib::bit_transpose_8x8(&mut r8)\n  cant lib::bit_transpose_32x32(&mut r32)\n  cant lib::byte_shuffle_u32_4(&mut w)\n  cant lib::bitrev_permute(&mut b2)\n  cant lib::bitrev_permute(&mut b16)\n  cant lib::mtf_encode(&mut d, &mut al)\n  cant lib::fisher_yates_permute(&mut fa, &fs)",
    );
    h.verify(&rows);
}

#[test]
fn stdlib_permute_involutions_and_recant_restore_every_input() {
    let rows: Vec<_> = cases()
        .iter()
        .take(4)
        .map(|c| (c.concat(), c.concat()))
        .collect();
    let h = Harness::new(
        &ALL,
        "  cant lib::bit_transpose_8x8(&mut r8)\n  cant lib::bit_transpose_8x8(&mut r8)\n  cant lib::bit_transpose_32x32(&mut r32)\n  cant lib::bit_transpose_32x32(&mut r32)\n  cant lib::byte_shuffle_u32_4(&mut w)\n  cant lib::byte_shuffle_u32_4(&mut w)\n  cant lib::bitrev_permute(&mut b16)\n  cant lib::bitrev_permute(&mut b16)\n  cant lib::mtf_encode(&mut d, &mut al)\n  recant lib::mtf_encode(&mut d, &mut al)\n  cant lib::fisher_yates_permute(&mut fa, &fs)\n  recant lib::fisher_yates_permute(&mut fa, &fs)",
    );
    h.verify(&rows);
}

#[test]
fn stdlib_permute_bad_lengths_and_swap_schedules_stop_with_sassert() {
    for n in [1, 3, 6, 12] {
        let h = Harness::new(&[("a", "u32", n)], "  cant lib::bitrev_permute(&mut a)");
        let words: Vec<u32> = (0..n as u32).collect();
        h.stops(&words, false);
        h.stops(&words, true);
    }
    let h = Harness::new(
        &[("a", "u32", 8)],
        "  cant lib::bitrev_shifted::<8, 28>(&mut a)",
    );
    let words: Vec<u32> = (0..8).collect();
    h.stops(&words, false);
    h.stops(&words, true);
    let h = Harness::new(
        &[("fa", "u32", 4), ("fs", "u32", 4)],
        "  cant lib::fisher_yates_permute(&mut fa, &fs)",
    );
    for swaps in [[0, 1, 2, 4], [0, 0, 2, 3], [u32::MAX, 1, 2, 3]] {
        let words = [vec![10, 20, 30, 40], swaps.to_vec()].concat();
        h.stops(&words, false);
        h.stops(&words, true);
    }
}

fn showcase() -> String {
    let path = examples_dir().join("../ed2027/permute_showcase.rc");
    path.to_str().unwrap().to_owned()
}

fn module() -> String {
    let path = examples_dir().join("scoped/permute.rc");
    path.to_str().unwrap().to_owned()
}

#[test]
fn stdlib_permute_showcase_checks_runs_and_erases_nothing() {
    let path = showcase();
    for args in [
        vec!["check", &path],
        vec!["test", &path, "--engine", "both", "--opt"],
        vec!["cost", &path, "--zero-burn"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
    }
    let mut args = vec!["run", &path, "--round-trip", "--engine", "both"];
    args.extend(FUEL);
    let result = recant(&args);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert_eq!(result.out.matches("roundtrip: ok").count(), 2, "{result:?}");
    assert!(result.out.contains("engines: match"), "{result:?}");
    let banana: Vec<u32> = b"banana".iter().map(|&b| u32::from(b)).collect();
    let (code, table) = mtf(&banana, &[97, 98, 110]);
    let tail = [code, table, vec![0; 9]].concat();
    let tail = format!("{tail:?}");
    assert!(result.out.contains(&tail[1..tail.len() - 1]), "{result:?}");
    let cost = recant(&["cost", &path, "--zero-burn", "--json"]);
    assert_eq!(cost.code, Exit::Ok, "{cost:?}");
    let erased: Vec<&str> = cost.out.split("\"erased_bits\":").skip(1).collect();
    assert!(erased.len() >= 6, "{cost:?}");
    for tail in erased {
        let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
        assert_eq!(digits, "0", "{cost:?}");
    }
}

#[test]
fn stdlib_permute_sources_are_canonical_lint_clean_and_documented() {
    let (lib, show) = (module(), showcase());
    let result = recant(&["fmt", "--check", &lib, &show]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let result = recant(&["lint", &lib, &show]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert!(
        result.out.contains("2 files, 0 unfixed lints"),
        "{result:?}"
    );
    let result = recant(&["doc", "--check", "--deny-missing-docs", &lib, &show]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let docs = recant(&["doc", &lib, "--json"]);
    assert_eq!(docs.code, Exit::Ok, "{docs:?}");
    assert!(docs.out.contains("zero erasure"), "{docs:?}");
    assert!(!docs.out.contains("\"doc\":\"\""), "{docs:?}");
    for name in [
        "bit_transpose_8x8",
        "bit_transpose_32x32",
        "byte_shuffle_u32_4",
        "bitrev_shifted",
        "bitrev_permute",
        "mtf_encode",
        "fisher_yates_permute",
        "transpose_ref",
        "mtf_ref",
    ] {
        assert!(docs.out.contains(&format!("\"{name}\"")), "{name} missing");
    }
    assert!(docs.out.matches("erased_bits").count() >= 8, "{docs:?}");
    let source = std::fs::read_to_string(&lib).unwrap();
    assert!(source.lines().count() <= 300 && source.len() < 8704);
    let probe = Temp::with(
        "std-permute-bitrev8.rc",
        "edition \"2027\"\nimport \"std/permute.rc\" as lib\na: [u32; 8]\nfn main() { cant lib::bitrev_permute(&mut a) }\n",
    );
    let asm = recant(&["build", "--zero-burn", probe.path().to_str().unwrap()]);
    assert_eq!(asm.code, Exit::Ok, "{asm:?}");
    assert!(
        !asm.out.contains("CSWAP"),
        "unexpected barrel shifter in bitrev_permute"
    );
}
