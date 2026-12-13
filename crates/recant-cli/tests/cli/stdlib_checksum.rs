//! `std/checksum.rc` (#1471): catalogue vectors and modular wrap boundaries
//! on MIR and PISA-T with `--opt`, round trips, SAssert preconditions in both
//! directions, zero-erasure cost, formatting, lint, docs and fuzzing.

use crate::support::{Temp, examples_dir, recant};
use recant_cli::exit::Exit;

const FUEL: [&str; 4] = ["--fuel", "1000000", "--budget", "1000000"];

fn crc8(mut crc: u32, data: &[u8]) -> u32 {
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = ((crc << 1) & 0xFF) ^ if crc & 0x80 != 0 { 0x07 } else { 0 };
        }
    }
    crc
}

fn crc16(mut crc: u32, data: &[u8]) -> u32 {
    for &byte in data {
        crc ^= u32::from(byte) << 8;
        for _ in 0..8 {
            crc = ((crc << 1) & 0xFFFF) ^ if crc & 0x8000 != 0 { 0x1021 } else { 0 };
        }
    }
    crc
}

/// Two running residues modulo `m`, as in Fletcher-16 (255) and Adler-32 (65521).
fn sums(m: u32, mut lo: u32, mut hi: u32, data: &[u8]) -> (u32, u32) {
    for &byte in data {
        lo = (lo + u32::from(byte)) % m;
        hi = (hi + lo) % m;
    }
    (lo, hi)
}

fn xor8(acc: u32, data: &[u8]) -> u32 {
    data.iter().fold(acc, |a, &b| a ^ u32::from(b))
}

fn lrc8(acc: u32, data: &[u8]) -> u32 {
    data.iter()
        .fold(acc, |a, &b| a.wrapping_sub(u32::from(b)) & 0xFF)
}

/// A generated program over flat words: scalars, compiler slots, then arrays.
struct Harness {
    file: Temp,
    scalars: usize,
    vars: usize,
    vectors: usize,
}

impl Harness {
    fn new(scalars: &[(&str, &str)], array: Option<(&str, usize)>, body: &str) -> Self {
        let mut source = "edition \"2027\"\nimport \"std/checksum.rc\" as lib\n".to_owned();
        for (name, ty) in scalars {
            source += &format!("{name}: {ty}\n");
        }
        if let Some((name, len)) = array {
            source += &format!("{name}: [u8; {len}]\n");
        }
        source += &format!("fn main() {{\n{body}\n}}\n");
        let file = Temp::with("std-checksum.rc", &source);
        let parsed = recant_syntax::contracts::parse_file(file.path(), &source)
            .unwrap_or_else(|d| panic!("{source}\n{d:?}"));
        Harness {
            file,
            scalars: scalars.len(),
            vars: parsed.program.vars.len(),
            vectors: 0,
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

    fn csv(&self, words: &[u32]) -> String {
        let all: Vec<String> = self.store(words).iter().map(u32::to_string).collect();
        all.join(",")
    }

    /// Append run lines whose expected stores come from the Rust references.
    fn expect(&mut self, cases: &[(Vec<u32>, Vec<u32>)]) {
        let mut source = std::fs::read_to_string(self.file.path()).unwrap();
        for (before, after) in cases {
            source += &format!(
                "// run: {:?} -> {:?} with fuel 1000000 with budget 1000000\n",
                self.store(before),
                self.store(after)
            );
        }
        std::fs::write(self.file.path(), source).unwrap();
        self.vectors += cases.len();
    }

    /// Run lines on both engines with `--opt`, then a round trip per start store.
    fn verify(&self, starts: &[Vec<u32>]) {
        let result = recant(&["check", self.path()]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        let result = recant(&["test", self.path(), "--engine", "both", "--opt"]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        let n = self.vectors;
        assert!(
            result
                .out
                .contains(&format!("{n}/{n} vectors passed (0 failed)")),
            "{result:?}"
        );
        for start in starts {
            let store = self.csv(start);
            let mut args = vec!["run", self.path(), "--store", &store];
            args.extend(["--round-trip", "--engine", "both"]);
            args.extend(FUEL);
            let result = recant(&args);
            assert_eq!(result.code, Exit::Ok, "{result:?}");
            assert_eq!(result.out.matches("roundtrip: ok").count(), 2, "{result:?}");
            assert!(result.out.contains("engines: match"), "{result:?}");
        }
    }

    /// Both engines stop with SAssert from `words`, forward or backward.
    fn stops(&self, words: &[u32], backward: bool) {
        let store = self.csv(words);
        let mut args = vec!["run", self.path(), "--store", &store, "--engine", "both"];
        if backward {
            args.push("--backward");
        }
        args.extend(FUEL);
        let result = recant(&args);
        assert_ne!(result.code, Exit::Ok, "{words:?}: {result:?}");
        assert!(result.out.contains("mir: stop SAssert"), "{result:?}");
        assert!(result.out.contains("emu: stop SAssert"), "{result:?}");
    }
}

fn padded(data: &[u8], len: usize) -> Vec<u32> {
    let mut words: Vec<u32> = data.iter().map(|&b| u32::from(b)).collect();
    words.resize(len, 0);
    words
}

fn run_cases(
    mut h: Harness,
    len: usize,
    cases: &[(Vec<u32>, &[u8])],
    step: impl Fn(&[u32], &[u8]) -> Vec<u32>,
) {
    let mut expected = Vec::new();
    let mut starts = Vec::new();
    for (init, data) in cases {
        let n = data.len() as u32;
        let before = [init.clone(), vec![n], padded(data, len)].concat();
        let after = [step(init, data), vec![n], padded(data, len)].concat();
        starts.push(before.clone());
        expected.push((before, after));
    }
    h.expect(&expected);
    h.verify(&starts);
}

const DIGITS: &[u8] = b"123456789";

#[test]
fn stdlib_checksum_crc8_and_crc16_catalogue_vectors_both_engines() {
    assert_eq!(crc8(0, DIGITS), 0xF4);
    assert_eq!(crc16(0xFFFF, DIGITS), 0x29B1);
    let h = Harness::new(
        &[("c8", "u8"), ("c16", "u16"), ("n", "u32")],
        Some(("msg", 9)),
        "  cant lib::crc8_smbus_block::<9>(&mut c8, &msg, &n)\n  cant lib::crc16_ccitt_block::<9>(&mut c16, &msg, &n)",
    );
    let cases: [(Vec<u32>, &[u8]); 7] = [
        (vec![0, 0xFFFF], DIGITS),
        (vec![0, 0xFFFF], &[0x00]),
        (vec![0, 0xFFFF], &[0xFF]),
        (vec![0, 0xFFFF], &[]),
        (vec![0xA5, 0x1D0F], b"Wikipedia"),
        (vec![0xFF, 0], &[0x80, 0x00, 0xFF]),
        (vec![0x07, 0x8000], b"abcdefgh"),
    ];
    run_cases(h, 9, &cases, |init, data| {
        vec![crc8(init[0], data), crc16(init[1], data)]
    });
}

#[test]
fn stdlib_checksum_fletcher16_vectors_and_wrap_boundaries() {
    let pack = |(s1, s2): (u32, u32)| (s2 << 8) | s1;
    assert_eq!(pack(sums(255, 0, 0, b"abcde")), 0xC8F0);
    assert_eq!(pack(sums(255, 0, 0, b"abcdef")), 0x2057);
    assert_eq!(pack(sums(255, 0, 0, b"abcdefgh")), 0x0627);
    let h = Harness::new(
        &[("s1", "u32"), ("s2", "u32"), ("n", "u32")],
        Some(("msg", 8)),
        "  cant lib::fletcher16_block::<8>(&mut s1, &mut s2, &msg, &n)",
    );
    let cases: [(Vec<u32>, &[u8]); 9] = [
        (vec![0, 0], b"abcde"),
        (vec![0, 0], b"abcdef"),
        (vec![0, 0], b"abcdefgh"),
        (vec![254, 0], &[255]),
        (vec![0, 0], &[255]),
        (vec![254, 0], &[0]),
        (vec![254, 254], &[255, 255, 255, 255, 255, 255, 255, 255]),
        (vec![0, 254], &[1]),
        (vec![17, 99], &[]),
    ];
    run_cases(h, 8, &cases, |init, data| {
        let (s1, s2) = sums(255, init[0], init[1], data);
        vec![s1, s2]
    });
}

#[test]
fn stdlib_checksum_adler32_vector_and_wrap_boundaries() {
    let (a, b) = sums(65521, 1, 0, b"Wikipedia");
    assert_eq!((b << 16) | a, 0x11E6_0398);
    let h = Harness::new(
        &[("a", "u32"), ("b", "u32"), ("n", "u32")],
        Some(("msg", 9)),
        "  cant lib::adler32_block::<9>(&mut a, &mut b, &msg, &n)",
    );
    let cases: [(Vec<u32>, &[u8]); 7] = [
        (vec![1, 0], b"Wikipedia"),
        (vec![65520, 0], &[255]),
        (vec![0, 0], &[255]),
        (vec![65520, 0], &[0]),
        (vec![65520, 65520], &[255; 9]),
        (vec![1, 65520], &[0, 1]),
        (vec![1, 0], &[]),
    ];
    run_cases(h, 9, &cases, |init, data| {
        let (a, b) = sums(65521, init[0], init[1], data);
        vec![a, b]
    });
}

#[test]
fn stdlib_checksum_xor8_and_lrc8_frames_both_engines() {
    let modbus: &[u8] = &[0x11, 0x03, 0x00, 0x6B, 0x00, 0x03];
    assert_eq!(lrc8(0, modbus), 0x7E);
    assert_eq!(xor8(0, modbus), 0x7A);
    let h = Harness::new(
        &[("x", "u8"), ("l", "u8"), ("n", "u32")],
        Some(("frame", 6)),
        "  cant lib::xor8_block::<6>(&mut x, &frame, &n)\n  cant lib::lrc8_block::<6>(&mut l, &frame, &n)",
    );
    let cases: [(Vec<u32>, &[u8]); 6] = [
        (vec![0, 0], modbus),
        (vec![0, 0], b"GPGLL"),
        (vec![0x5A, 0x01], &[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]),
        (vec![0xFF, 0xFF], &[0x01, 0x80]),
        (vec![0x33, 0x44], &[]),
        (vec![0, 0x80], &[0x80]),
    ];
    run_cases(h, 6, &cases, |init, data| {
        vec![xor8(init[0], data), lrc8(init[1], data)]
    });
}

#[test]
fn stdlib_checksum_preconditions_stop_with_sassert_in_both_directions() {
    let fletcher = Harness::new(
        &[("s1", "u32"), ("s2", "u32"), ("byte", "u8")],
        None,
        "  cant lib::fletcher16_byte(&mut s1, &mut s2, &byte)",
    );
    let adler = Harness::new(
        &[("a", "u32"), ("b", "u32"), ("byte", "u8")],
        None,
        "  cant lib::adler32_byte(&mut a, &mut b, &byte)",
    );
    for backward in [false, true] {
        for bad in [[255, 0, 1], [0, 255, 1], [255, 255, 0]] {
            fletcher.stops(&bad, backward);
        }
        for bad in [[65521, 0, 1], [0, 65521, 1], [u32::MAX, 0, 0]] {
            adler.stops(&bad, backward);
        }
    }
    for (proc, ty, args) in [
        ("crc8_smbus_block", "u8", "&mut x, &data, &n"),
        ("crc16_ccitt_block", "u16", "&mut x, &data, &n"),
        ("fletcher16_block", "u32", "&mut x, &mut y, &data, &n"),
        ("adler32_block", "u32", "&mut x, &mut y, &data, &n"),
        ("xor8_block", "u8", "&mut x, &data, &n"),
        ("lrc8_block", "u8", "&mut x, &data, &n"),
    ] {
        let h = Harness::new(
            &[("x", ty), ("y", "u32"), ("n", "u32")],
            Some(("data", 4)),
            &format!("  cant lib::{proc}::<4>({args})"),
        );
        for backward in [false, true] {
            h.stops(&[0, 0, 5, 1, 2, 3, 4], backward);
        }
    }
}

fn showcase() -> String {
    examples_dir()
        .join("../ed2027/checksum_showcase.rc")
        .to_str()
        .unwrap()
        .to_owned()
}

fn module() -> String {
    examples_dir()
        .join("scoped/checksum.rc")
        .to_str()
        .unwrap()
        .to_owned()
}

#[test]
fn stdlib_checksum_showcase_checks_runs_and_erases_nothing() {
    let path = showcase();
    for args in [
        vec!["check", &path],
        vec!["test", &path, "--engine", "both", "--opt"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
    }
    let mut args = vec!["run", &path, "--set", "crc8=0", "--round-trip"];
    args.extend(["--engine", "both"]);
    args.extend(FUEL);
    let result = recant(&args);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert_eq!(result.out.matches("roundtrip: ok").count(), 2, "{result:?}");
    assert!(
        result
            .out
            .contains("mir: [244, 10673, 240, 200, 920, 4582, 122, 126,"),
        "{result:?}"
    );
    let cost = recant(&["cost", &path, "--json"]);
    assert_eq!(cost.code, Exit::Ok, "{cost:?}");
    let erased: Vec<&str> = cost.out.split("\"erased_bits\":").skip(1).collect();
    assert!(erased.len() >= 13, "{cost:?}");
    for tail in erased {
        let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
        assert_eq!(digits, "0", "{cost:?}");
    }
}

#[test]
fn stdlib_checksum_sources_are_canonical_lint_clean_and_documented() {
    let (lib, show) = (module(), showcase());
    let result = recant(&["fmt", "--check", &lib, &show]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let result = recant(&["lint", &lib, &show]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert!(
        result.out.contains("2 files, 0 unfixed lints"),
        "{result:?}"
    );
    let docs = recant(&["doc", &lib, "--json"]);
    assert_eq!(docs.code, Exit::Ok, "{docs:?}");
    assert!(docs.out.contains("zero erasure"), "{docs:?}");
    assert!(!docs.out.contains("\"doc\":\"\""), "{docs:?}");
    assert!(
        docs.out.matches("\"doc\":\"").count() >= 1 + 6 + 10 + 10,
        "{docs:?}"
    );
    for name in [
        "crc8_smbus_byte",
        "crc8_smbus_block",
        "crc16_ccitt_byte",
        "crc16_ccitt_block",
        "fletcher16_byte",
        "fletcher16_block",
        "adler32_byte",
        "adler32_block",
        "xor8_block",
        "lrc8_block",
        "crc8_smbus_step",
        "adler32_pack",
    ] {
        assert!(docs.out.contains(&format!("\"{name}\"")), "{name} missing");
    }
    assert!(docs.out.matches("erased_bits").count() >= 10, "{docs:?}");
}

const FUZZ: &str = "edition \"2027\"
import \"std/checksum.rc\" as lib
crc8: u8
crc16: u16
f1: u8
f2: u8
a1: u16
b1: u16
byte: u8
fn main()
  requires f1 < 255
  requires f2 < 255
  requires a1 < 65521
  requires b1 < 65521
{
  cant lib::crc8_smbus_byte(&mut crc8, &byte)
  cant lib::crc16_ccitt_byte(&mut crc16, &byte)
  local s1: u32 = 0 {
    local s2: u32 = 0 {
      s1 ^= f1 as u32
      s2 ^= f2 as u32
      f1 ^= s1 as u8
      f2 ^= s2 as u8
      cant lib::fletcher16_byte(&mut s1, &mut s2, &byte)
      f1 ^= s1 as u8
      f2 ^= s2 as u8
      s1 ^= f1 as u32
      s2 ^= f2 as u32
    } delocal s2 = 0
  } delocal s1 = 0
  local a: u32 = 0 {
    local b: u32 = 0 {
      a ^= a1 as u32
      b ^= b1 as u32
      a1 ^= a as u16
      b1 ^= b as u16
      cant lib::adler32_byte(&mut a, &mut b, &byte)
      a1 ^= a as u16
      b1 ^= b as u16
      a ^= a1 as u32
      b ^= b1 as u32
    } delocal b = 0
  } delocal a = 0
}
";

#[test]
fn stdlib_checksum_byte_steps_fuzz_as_bijections_on_both_engines() {
    let file = Temp::with("std-checksum-fuzz.rc", FUZZ);
    let path = file.path().to_str().unwrap();
    for opt in [&[][..], &["--opt"][..]] {
        let mut args = vec!["fuzz", path, "--seed", "1471", "--iterations", "256"];
        args.extend(["--engine", "both", "--json"]);
        args.extend(opt);
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        assert!(result.out.contains("\"passed\":true"), "{result:?}");
        assert!(result.out.contains("\"checked\":256,"), "{result:?}");
    }
}

#[test]
fn stdlib_checksum_inferred_dims_and_indexed_byte_borrows() {
    let h = Harness::new(
        &[
            ("c8", "u8"),
            ("c16", "u16"),
            ("s1", "u32"),
            ("s2", "u32"),
            ("a", "u32"),
            ("b", "u32"),
            ("x8", "u8"),
            ("l8", "u8"),
            ("ib", "u8"),
            ("n", "u32"),
        ],
        Some(("msg", 9)),
        concat!(
            "  cant lib::crc8_smbus_block::<_>(&mut c8, &msg, &n)\n",
            "  cant lib::crc16_ccitt_block::<_>(&mut c16, &msg, &n)\n",
            "  cant lib::fletcher16_block::<_>(&mut s1, &mut s2, &msg, &n)\n",
            "  cant lib::adler32_block::<_>(&mut a, &mut b, &msg, &n)\n",
            "  cant lib::xor8_block::<_>(&mut x8, &msg, &n)\n",
            "  cant lib::lrc8_block::<_>(&mut l8, &msg, &n)\n",
            "  for i in 0..n { cant lib::crc8_smbus_byte(&mut ib, &msg[i]) }",
        ),
    );
    let cases: [(Vec<u32>, &[u8]); 3] = [
        (vec![0, 0xFFFF, 0, 0, 1, 0, 0, 0, 0], DIGITS),
        (vec![0x5A, 0x1D0F, 12, 34, 1, 0, 0xFF, 0x01, 0x5A], b"abcde"),
        (vec![0, 0xFFFF, 0, 0, 1, 0, 0, 0, 0], &[]),
    ];
    run_cases(h, 9, &cases, |init, data| {
        let (fs1, fs2) = sums(255, init[2], init[3], data);
        let (aa, ab) = sums(65521, init[4], init[5], data);
        vec![
            crc8(init[0], data),
            crc16(init[1], data),
            fs1,
            fs2,
            aa,
            ab,
            xor8(init[6], data),
            lrc8(init[7], data),
            crc8(init[8], data),
        ]
    });
}
