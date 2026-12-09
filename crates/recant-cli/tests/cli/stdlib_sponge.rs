//! `std/sponge.rc` (#1535): NIST SP 800-232 Ascon-p, Gimli and the Sparkle
//! Alzette ARX-box against independent Rust references and published
//! vectors on MIR and PISA-T, round trips, domain rejection, zero-erasure
//! cost, formatting, lint and docs.

use crate::support::{Temp, examples_dir, recant};
use recant_cli::exit::Exit;

const FUEL: [&str; 4] = ["--fuel", "10000000", "--budget", "10000000"];
const RC: [u64; 12] = [
    0xf0, 0xe1, 0xd2, 0xc3, 0xb4, 0xa5, 0x96, 0x87, 0x78, 0x69, 0x5a, 0x4b,
];
const ROT: [(u32, u32); 5] = [(19, 28), (61, 39), (1, 6), (10, 17), (7, 41)];
const SPARKLE: [u32; 8] = [
    0xb7e1_5162,
    0xbf71_5880,
    0x38b4_da56,
    0x324e_7738,
    0xbb11_85eb,
    0x4f7c_7b57,
    0xcfbf_a1c8,
    0xc2b3_293d,
];
const HASH256_IV: [u64; 5] = [0x0000_0801_00cc_0002, 0, 0, 0, 0];

fn ascon_round(s: [u64; 5], c: u64) -> [u64; 5] {
    let mut x = s;
    x[2] ^= c;
    x[0] ^= x[4];
    x[4] ^= x[3];
    x[2] ^= x[1];
    let t = x;
    for i in 0..5 {
        x[i] = t[i] ^ (!t[(i + 1) % 5] & t[(i + 2) % 5]);
    }
    x[1] ^= x[0];
    x[0] ^= x[4];
    x[3] ^= x[2];
    x[2] = !x[2];
    std::array::from_fn(|i| x[i] ^ x[i].rotate_right(ROT[i].0) ^ x[i].rotate_right(ROT[i].1))
}

fn ascon_p(s: [u64; 5], rounds: usize) -> [u64; 5] {
    RC[12 - rounds..].iter().fold(s, |s, &c| ascon_round(s, c))
}

fn gimli(mut s: [u32; 12]) -> [u32; 12] {
    for r in (1..=24u32).rev() {
        for c in 0..4 {
            let x = s[c].rotate_left(24);
            let y = s[4 + c].rotate_left(9);
            let z = s[8 + c];
            s[8 + c] = x ^ (z << 1) ^ ((y & z) << 2);
            s[4 + c] = y ^ x ^ ((x | z) << 1);
            s[c] = z ^ y ^ ((x & y) << 3);
        }
        if r % 4 == 0 {
            s.swap(0, 1);
            s.swap(2, 3);
            s[0] ^= 0x9e37_7900 ^ r;
        } else if r % 4 == 2 {
            s.swap(0, 2);
            s.swap(1, 3);
        }
    }
    s
}

fn alzette(mut x: u32, mut y: u32, c: u32) -> (u32, u32) {
    for (a, b) in [(31, 24), (17, 17), (0, 31), (24, 16)] {
        x = x.wrapping_add(y.rotate_right(a));
        y ^= x.rotate_right(b);
        x ^= c;
    }
    (x, y)
}

/// Deterministic SplitMix64 words for non-trivial inputs.
fn mix(seed: u64, n: usize) -> Vec<u64> {
    let mut z = seed;
    (0..n)
        .map(|_| {
            z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut v = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            v = (v ^ (v >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            v ^ (v >> 31)
        })
        .collect()
}

fn gimli_test_state() -> [u32; 12] {
    std::array::from_fn(|i| {
        let i = i as u32;
        i.wrapping_mul(i)
            .wrapping_mul(i)
            .wrapping_add(i.wrapping_mul(0x9e37_79b9))
    })
}

fn words64(s: &[u64]) -> Vec<u32> {
    s.iter()
        .flat_map(|&w| [w as u32, (w >> 32) as u32])
        .collect()
}

#[test]
fn stdlib_sponge_references_match_the_published_vectors() {
    assert_eq!(
        ascon_p(HASH256_IV, 12),
        [
            0x9b1e_5494_e934_d681,
            0x4bc3_a01e_3337_51d2,
            0xae65_396c_6b34_b81a,
            0x3c7f_d4a4_d56a_4db3,
            0x1a5c_4649_06c5_976d,
        ]
    );
    assert_eq!(
        ascon_p([0x0040_0c00_0000_0100, 0, 0, 0, 0], 12),
        [
            0xee93_98aa_db67_f03d,
            0x8bb2_1831_c60f_1002,
            0xb48a_92db_98d5_da62,
            0x4318_9921_b8f8_e3e8,
            0x348f_a5c9_d525_e140,
        ]
    );
    assert_eq!(
        gimli(gimli_test_state()),
        [
            0xba11_c85a,
            0x91ba_d119,
            0x380c_e880,
            0xd24c_2c68,
            0x3ece_ffea,
            0x277a_921c,
            0x4f73_a0bd,
            0xda5a_9cd8,
            0x84b6_73f0,
            0x34e5_2ff7,
            0x9e2b_ef49,
            0xf41b_b8d6,
        ]
    );
    assert_eq!(alzette(0, 0, SPARKLE[0]), (0x44dd_4de9, 0xe558_1f2d));
}

fn program(decls: &[(&str, &str)], body: &str) -> Temp {
    let mut source = "edition \"2027\"\nimport \"std/sponge.rc\" as lib\n".to_owned();
    for (name, ty) in decls {
        source += &format!("{name}: {ty}\n");
    }
    source += &format!("fn main() {{\n{body}\n}}\n");
    Temp::with("std-sponge.rc", &source)
}

/// A generated program over flat words: scalars (`u64` as two words, low
/// first), compiler slots, then arrays; the zero run measures the slots.
struct Harness {
    file: Temp,
    scalars: usize,
    vars: usize,
}

impl Harness {
    fn new(scalars: &[(&str, &str)], arrays: &[(&str, &str)], body: &str) -> Self {
        let words = |d: &[(&str, &str)]| -> usize {
            d.iter()
                .map(|(_, ty)| {
                    let n = ty.rsplit("; ").next().unwrap().trim_end_matches(']');
                    let n: usize = n.parse().unwrap_or(1);
                    n * if ty.contains("u64") { 2 } else { 1 }
                })
                .sum()
        };
        let file = program(&[scalars, arrays].concat(), body);
        let mut args = vec!["run", file.path().to_str().unwrap()];
        args.extend(FUEL);
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        let total = result.out.lines().next().unwrap().matches(',').count() + 1;
        Harness {
            file,
            scalars: words(scalars),
            vars: total - words(arrays),
        }
    }

    fn path(&self) -> &str {
        self.file.path().to_str().unwrap()
    }

    fn store(&self, words: &[u32]) -> Vec<u32> {
        let mut all = words[..self.scalars].to_vec();
        all.resize(self.vars, 0);
        all.extend_from_slice(&words[self.scalars..]);
        all
    }

    /// Append run lines, check them on both engines, and round-trip the
    /// first start store.
    fn verify(self, cases: &[(Vec<u32>, Vec<u32>)], opt: bool) {
        let mut source = std::fs::read_to_string(self.file.path()).unwrap();
        for (before, after) in cases {
            source += &format!(
                "// run: {:?} -> {:?} with fuel 10000000 with budget 10000000\n",
                self.store(before),
                self.store(after)
            );
        }
        std::fs::write(self.file.path(), source).unwrap();
        let mut args = vec!["test", self.path(), "--engine", "both"];
        if opt {
            args.push("--opt");
        }
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        let n = cases.len();
        let passed = format!("{n}/{n} vectors passed (0 failed)");
        assert!(result.out.contains(&passed), "{result:?}");
        let store: Vec<String> = self.store(&cases[0].0).iter().map(u32::to_string).collect();
        let store = store.join(",");
        let mut args = vec!["run", self.path(), "--store", &store];
        args.extend(["--round-trip", "--engine", "both"]);
        args.extend(FUEL);
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        assert_eq!(result.out.matches("roundtrip: ok").count(), 2, "{result:?}");
        assert!(result.out.contains("engines: match"), "{result:?}");
    }
}

#[test]
fn stdlib_sponge_ascon_matches_the_reference_on_both_engines() {
    let random = mix(1535, 5);
    let inputs: [[u64; 5]; 3] = [HASH256_IV, [0; 5], std::array::from_fn(|i| random[i])];
    let flipped = ascon_p([HASH256_IV[0] ^ 1, 0, 0, 0, 0], 12);
    let diff: u32 = (0..5)
        .map(|i| (flipped[i] ^ ascon_p(HASH256_IV, 12)[i]).count_ones())
        .sum();
    assert!(diff >= 120, "one input bit flips only {diff} state bits");
    let (mut long, mut short) = (Vec::new(), Vec::new());
    for (k, s) in inputs.into_iter().enumerate() {
        let rc = RC[k * 5];
        let before = [vec![rc], [s; 2].concat()].concat();
        let after = [
            vec![rc],
            ascon_p(s, 12).to_vec(),
            ascon_round(s, rc).to_vec(),
        ]
        .concat();
        long.push((words64(&before), words64(&after)));
        let before = [s; 2].concat();
        let after = [ascon_p(s, 8), ascon_p(s, 6)].concat();
        short.push((words64(&before), words64(&after)));
    }
    let arrays = |a: &'static str, b: &'static str| [(a, "[u64; 5]"), (b, "[u64; 5]")];
    let body = "  cant lib::ascon_p12(&mut a)\n  cant lib::ascon_round(&mut b, &rc)";
    Harness::new(&[("rc", "u64")], &arrays("a", "b"), body).verify(&long, false);
    let body = "  cant lib::ascon_p8(&mut a)\n  cant lib::ascon_p6(&mut b)";
    Harness::new(&[], &arrays("a", "b"), body).verify(&short, false);
}

#[test]
fn stdlib_sponge_gimli_matches_the_reference_on_both_engines() {
    let random: Vec<u32> = mix(384, 12).iter().map(|&w| w as u32).collect();
    let inputs = [
        gimli_test_state(),
        [0; 12],
        std::array::from_fn(|i| random[i]),
    ];
    let rows: Vec<_> = inputs
        .into_iter()
        .map(|s| (s.to_vec(), gimli(s).to_vec()))
        .collect();
    let h = Harness::new(
        &[],
        &[("g", "[u32; 12]")],
        "  cant lib::gimli_permute(&mut g)",
    );
    h.verify(&rows, false);
}

#[test]
fn stdlib_sponge_alzette_matches_the_reference_for_every_sparkle_constant() {
    let random = mix(64, 8);
    let rows: Vec<_> = SPARKLE
        .iter()
        .zip(random)
        .map(|(&c, w)| {
            let (x, y) = (w as u32, (w >> 32) as u32);
            let (nx, ny) = alzette(x, y, c);
            (vec![x, y, c], vec![nx, ny, c])
        })
        .collect();
    let h = Harness::new(
        &[("x", "u32"), ("y", "u32"), ("c", "u32")],
        &[],
        "  cant lib::alzette(&mut x, &mut y, &c)",
    );
    h.verify(&rows, true);
}

#[test]
fn stdlib_sponge_ascon_round_counts_outside_one_to_twelve_are_rejected() {
    for (rounds, code) in [("0", "R-WF-010"), ("13", "R-WF-014")] {
        let file = program(
            &[("s", "[u64; 5]")],
            &format!("  cant lib::ascon_p::<{rounds}>(&mut s)"),
        );
        for extra in [None, Some("--backward")] {
            let mut args = vec!["run", file.path().to_str().unwrap()];
            args.extend(extra);
            let result = recant(&args);
            assert_ne!(result.code, Exit::Ok, "{result:?}");
            assert!(result.err.contains(code), "{rounds}: {result:?}");
        }
    }
}

fn showcase() -> String {
    let path = examples_dir().join("../ed2027/sponge_showcase.rc");
    path.to_str().unwrap().to_owned()
}

fn module() -> String {
    let path = examples_dir().join("scoped/sponge.rc");
    path.to_str().unwrap().to_owned()
}

#[test]
fn stdlib_sponge_showcase_checks_runs_and_erases_nothing() {
    let path = showcase();
    for args in [
        vec!["check", &path],
        vec!["test", &path, "--engine", "both"],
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
    let alz = format!("[{}, {}, {},", 0x44dd_4de9u32, 0xe558_1f2du32, SPARKLE[0]);
    assert!(result.out.contains(&alz), "{result:?}");
    let tail = [
        words64(&ascon_p(HASH256_IV, 12)),
        gimli(gimli_test_state()).to_vec(),
    ]
    .concat();
    let tail: Vec<String> = tail.iter().map(u32::to_string).collect();
    assert!(
        result.out.contains(&format!("{}]", tail.join(", "))),
        "{result:?}"
    );
    let cost = recant(&["cost", &path, "--zero-burn", "--json"]);
    assert_eq!(cost.code, Exit::Ok, "{cost:?}");
    let erased: Vec<&str> = cost.out.split("\"erased_bits\":").skip(1).collect();
    assert!(erased.len() >= 7, "{cost:?}");
    for tail in erased {
        let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
        assert_eq!(digits, "0", "{cost:?}");
    }
}

#[test]
fn stdlib_sponge_sources_are_canonical_lint_clean_and_documented() {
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
        "ascon_lin",
        "ascon_round",
        "ascon_p",
        "ascon_p12",
        "ascon_p8",
        "ascon_p6",
        "gimli_spbox",
        "gimli_permute",
        "alzette_round",
        "alzette",
        "circulant_inv",
        "ascon_p_ref",
        "gimli_ref",
        "alzette_ref",
    ] {
        assert!(docs.out.contains(&format!("\"{name}\"")), "{name} missing");
    }
    assert!(docs.out.matches("erased_bits").count() >= 10, "{docs:?}");
}
