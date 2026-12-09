//! `std/cipher.rc` (#1504): XTEA, Speck 64/128, Simon 64/128 and LEA-128
//! against independent Rust references and the published test vectors on
//! MIR and PISA-T with `--opt`, round trips, zero-erasure cost, formatting,
//! lint and docs.

use crate::support::{Temp, examples_dir, recant};
use recant_cli::exit::Exit;

const FUEL: [&str; 4] = ["--fuel", "10000000", "--budget", "10000000"];
const NSA_KEY: [u32; 4] = [0x0302_0100, 0x0b0a_0908, 0x1312_1110, 0x1b1a_1918];

fn xtea(mut v0: u32, mut v1: u32, key: [u32; 4], cycles: u32) -> (u32, u32) {
    let f = |v: u32| ((v << 4) ^ (v >> 5)).wrapping_add(v);
    let mut sum = 0u32;
    for _ in 0..cycles {
        v0 = v0.wrapping_add(f(v1) ^ sum.wrapping_add(key[(sum & 3) as usize]));
        sum = sum.wrapping_add(0x9E37_79B9);
        v1 = v1.wrapping_add(f(v0) ^ sum.wrapping_add(key[((sum >> 11) & 3) as usize]));
    }
    (v0, v1)
}

fn speck_schedule(key: [u32; 4]) -> Vec<u32> {
    let (mut k, mut l) = (key[0], vec![key[1], key[2], key[3]]);
    let mut rk = Vec::new();
    for i in 0..27u32 {
        rk.push(k);
        let next = l[i as usize].rotate_right(8).wrapping_add(k) ^ i;
        l.push(next);
        k = k.rotate_left(3) ^ next;
    }
    rk
}

fn speck(mut x: u32, mut y: u32, rk: &[u32]) -> (u32, u32) {
    for &k in rk {
        x = x.rotate_right(8).wrapping_add(y) ^ k;
        y = y.rotate_left(3) ^ x;
    }
    (x, y)
}

fn simon_schedule(key: [u32; 4]) -> Vec<u32> {
    let z3 = b"11011011101011000110010111100000010010001010011100110100001111";
    let mut rk = key.to_vec();
    for i in 4..44 {
        let mut t = rk[i - 1].rotate_right(3) ^ rk[i - 3];
        t ^= t.rotate_right(1);
        rk.push(!rk[i - 4] ^ t ^ u32::from(z3[(i - 4) % 62] - b'0') ^ 3);
    }
    rk
}

fn simon(mut x: u32, mut y: u32, rk: &[u32]) -> (u32, u32) {
    for &k in rk {
        let f = (x.rotate_left(1) & x.rotate_left(8)) ^ x.rotate_left(2);
        (x, y) = (y ^ f ^ k, x);
    }
    (x, y)
}

fn lea_schedule(key: [u32; 4]) -> Vec<u32> {
    const DELTA: [u32; 4] = [0xc3ef_e9db, 0x4462_6b02, 0x79e2_7c8a, 0x78df_30ec];
    let mut t = key;
    let mut rk = Vec::new();
    for i in 0..24u32 {
        let d = DELTA[(i % 4) as usize];
        for (j, r) in [1, 3, 6, 11].into_iter().enumerate() {
            t[j] = t[j]
                .wrapping_add(d.rotate_left(i + j as u32))
                .rotate_left(r);
        }
        rk.extend([t[0], t[1], t[2], t[1], t[3], t[1]]);
    }
    rk
}

fn lea(x: [u32; 4], rk: &[u32]) -> [u32; 4] {
    let mut s = x;
    for r in rk.chunks(6) {
        let n3 = ((s[2] ^ r[4]).wrapping_add(s[3] ^ r[5])).rotate_right(3);
        let n2 = ((s[1] ^ r[2]).wrapping_add(s[2] ^ r[3])).rotate_right(5);
        let n1 = ((s[0] ^ r[0]).wrapping_add(s[1] ^ r[1])).rotate_left(9);
        s = [n1, n2, n3, s[0]];
    }
    s
}

/// Little-endian 32-bit words of 16 hex-encoded bytes.
fn le_words(hex: &str) -> [u32; 4] {
    let b: Vec<u8> = (0..16)
        .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
        .collect();
    std::array::from_fn(|i| {
        u32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]])
    })
}

#[test]
fn stdlib_cipher_references_match_the_published_vectors() {
    let zero_key = [0; 4];
    assert_eq!(xtea(0, 0, zero_key, 32), (0xdee9_d4d8, 0xf713_1ed9));
    let key = [0x0001_0203, 0x0405_0607, 0x0809_0a0b, 0x0c0d_0e0f];
    assert_eq!(
        xtea(0x4142_4344, 0x4546_4748, key, 32),
        (0x497d_f3d0, 0x7261_2cb5)
    );
    let (rk, pt) = (speck_schedule(NSA_KEY), (0x3b72_6574, 0x7475_432d));
    assert_eq!(speck(pt.0, pt.1, &rk), (0x8c6f_a548, 0x454e_028b));
    let (rk, pt) = (simon_schedule(NSA_KEY), (0x656b_696c, 0x2064_6e75));
    assert_eq!(simon(pt.0, pt.1, &rk), (0x44c8_fc20, 0xb9df_a07a));
    let key = le_words("0f1e2d3c4b5a69788796a5b4c3d2e1f0");
    let pt = le_words("101112131415161718191a1b1c1d1e1f");
    let ct = le_words("9fc84e3528c6c6185532c7a704648bfd");
    assert_eq!(lea(pt, &lea_schedule(key)), ct);
}

/// A generated program over flat words: scalars (length 0), compiler slots,
/// then arrays.
struct Harness {
    file: Temp,
    scalars: usize,
    vars: usize,
}

impl Harness {
    fn new(arrays: &[(&str, usize)], body: &str) -> Self {
        let mut source = "edition \"2027\"\nimport \"std/cipher.rc\" as lib\n".to_owned();
        for (name, len) in arrays {
            source += &match len {
                0 => format!("{name}: u32\n"),
                _ => format!("{name}: [u32; {len}]\n"),
            };
        }
        source += &format!("fn main() {{\n{body}\n}}\n");
        let file = Temp::with("std-cipher.rc", &source);
        let parsed = recant_syntax::contracts::parse_file(file.path(), &source)
            .unwrap_or_else(|d| panic!("{source}\n{d:?}"));
        Harness {
            file,
            scalars: arrays.iter().filter(|a| a.1 == 0).count(),
            vars: parsed.program.vars.len(),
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

/// Published, all-zero, all-one, one-bit-flipped and mixed keys and blocks.
fn cases() -> Vec<([u32; 4], [u32; 4])> {
    let mut flipped = le_words("101112131415161718191a1b1c1d1e1f");
    flipped[0] ^= 1;
    vec![
        (NSA_KEY, le_words("101112131415161718191a1b1c1d1e1f")),
        ([0; 4], [0; 4]),
        ([u32::MAX; 4], [u32::MAX; 4]),
        (NSA_KEY, flipped),
        (
            [0x8000_0000, 0, 0, 1],
            [0xDEAD_BEEF, 0x0123_4567, 0x89AB_CDEF, 0xFFFF_0000],
        ),
        (le_words("0f1e2d3c4b5a69788796a5b4c3d2e1f0"), [1, 2, 3, 4]),
    ]
}

#[test]
fn stdlib_cipher_all_four_ciphers_match_references_on_both_engines() {
    let mut rows = Vec::new();
    for (key, pt) in cases() {
        let (xk, sk, mk, lk) = (
            key,
            speck_schedule(key),
            simon_schedule(key),
            lea_schedule(key),
        );
        let x = xtea(pt[0], pt[1], xk, 32);
        let s = speck(pt[0], pt[1], &sk);
        let m = simon(pt[0], pt[1], &mk);
        let l = lea(pt, &lk);
        let head = |a: (u32, u32), b: (u32, u32), c: (u32, u32)| vec![a.0, a.1, b.0, b.1, c.0, c.1];
        let before = [
            head((pt[0], pt[1]), (pt[0], pt[1]), (pt[0], pt[1])),
            xk.to_vec(),
            sk.clone(),
            mk.clone(),
            lk.clone(),
            pt.to_vec(),
        ]
        .concat();
        let after = [head(x, s, m), xk.to_vec(), sk, mk, lk, l.to_vec()].concat();
        rows.push((before, after));
    }
    let diff = |a: &[u32], b: &[u32]| -> Vec<u32> {
        let mut bits = vec![(a[0] ^ b[0]).count_ones() + (a[1] ^ b[1]).count_ones()];
        bits.push((a[2] ^ b[2]).count_ones() + (a[3] ^ b[3]).count_ones());
        bits.push((a[4] ^ b[4]).count_ones() + (a[5] ^ b[5]).count_ones());
        let n = a.len();
        bits.push((n - 4..n).map(|k| (a[k] ^ b[k]).count_ones()).sum());
        bits
    };
    for bits in diff(&rows[0].1, &rows[3].1) {
        assert!(
            bits >= 16,
            "one plaintext bit flips only {bits} ciphertext bits"
        );
    }
    let h = Harness::new(
        &[
            ("xv0", 0),
            ("xv1", 0),
            ("sx", 0),
            ("sy", 0),
            ("mx", 0),
            ("my", 0),
            ("xkey", 4),
            ("srk", 27),
            ("mrk", 44),
            ("lrk", 144),
            ("state", 4),
        ],
        "  cant lib::xtea_encrypt(&mut xv0, &mut xv1, &xkey)\n  cant lib::speck64_128_encrypt_rk(&mut sx, &mut sy, &srk)\n  cant lib::simon64_128_encrypt_rk(&mut mx, &mut my, &mrk)\n  cant lib::lea128_encrypt_rk(&mut state, &lrk)",
    );
    h.verify(&rows);
}

#[test]
fn stdlib_cipher_single_rounds_and_reduced_xtea_match_references() {
    let words = [
        (0, 0, 0),
        (u32::MAX, u32::MAX, u32::MAX),
        (0x3b72_6574, 0x7475_432d, 0x0302_0100),
    ];
    let mut rows = Vec::new();
    for (a, b, k) in words {
        let key = [k, b, a, k ^ b];
        let x = xtea(a, b, key, 8);
        let s = speck(a, b, &[k]);
        let m = simon(a, b, &[k]);
        let before = vec![a, b, a, b, a, b, k, key[0], key[1], key[2], key[3]];
        let after = vec![
            x.0, x.1, s.0, s.1, m.0, m.1, k, key[0], key[1], key[2], key[3],
        ];
        rows.push((before, after));
    }
    let h = Harness::new(
        &[
            ("xv0", 0),
            ("xv1", 0),
            ("sx", 0),
            ("sy", 0),
            ("mx", 0),
            ("my", 0),
            ("rk", 0),
            ("key", 4),
        ],
        "  cant lib::xtea_encrypt_rounds::<8>(&mut xv0, &mut xv1, &key)\n  cant lib::speck64_round(&mut sx, &mut sy, &rk)\n  cant lib::simon64_round(&mut mx, &mut my, &rk)",
    );
    h.verify(&rows);
}

fn showcase() -> String {
    let path = examples_dir().join("../ed2027/cipher_showcase.rc");
    path.to_str().unwrap().to_owned()
}

fn module() -> String {
    let path = examples_dir().join("scoped/cipher.rc");
    path.to_str().unwrap().to_owned()
}

#[test]
fn stdlib_cipher_showcase_checks_runs_and_erases_nothing() {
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
    let ct = "[1232991184, 1918971061, 2356127048, 1162740363, 1154022432, 3118440570,";
    assert!(result.out.contains(ct), "{result:?}");
    assert!(
        result
            .out
            .contains("894355615, 415680040, 2814849621, 4253770756]"),
        "{result:?}"
    );
    let cost = recant(&["cost", &path, "--zero-burn", "--json"]);
    assert_eq!(cost.code, Exit::Ok, "{cost:?}");
    let erased: Vec<&str> = cost.out.split("\"erased_bits\":").skip(1).collect();
    assert!(erased.len() >= 5, "{cost:?}");
    for tail in erased {
        let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
        assert_eq!(digits, "0", "{cost:?}");
    }
}

#[test]
fn stdlib_cipher_sources_are_canonical_lint_clean_and_documented() {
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
        "xtea_encrypt_rounds",
        "xtea_encrypt",
        "speck64_round",
        "speck64_128_encrypt_rk",
        "simon64_round",
        "simon64_128_encrypt_rk",
        "lea128_encrypt_rk",
        "xtea_block",
        "speck64_128_schedule",
        "simon64_128_schedule",
        "lea128_schedule",
    ] {
        assert!(docs.out.contains(&format!("\"{name}\"")), "{name} missing");
    }
    assert!(docs.out.matches("erased_bits").count() >= 7, "{docs:?}");
}
