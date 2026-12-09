use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const KERNEL: &str = r#"edition "2027"

struct Field { offset: u32, width: u32 }

const MAGIC = b"RC27 v8"
const TAG = MAGIC.take::<4>()
const REST = MAGIC.skip::<5>()
const HEADER: [u8; 8] = [0x52, 0x43, 0x32, 0x37, 0x00, 0x10, 0x0A, 0x20]
const FIELDS: [Field; 3] = [Field { offset: 0, width: u8::BITS }, Field { offset: 8, width: u16::BITS }, Field { offset: 24, width: u32::BITS }]
const MASKS: [u64; u8::BITS] = [0xFF; u8::BITS]
const fn magic<const N: u32>(h: [u8; N]) -> bool {
  let (tag, body) = h.split_at::<4>()
  tag.take::<2>().is_ascii_uppercase() && tag.skip::<2>().is_ascii_digit() && !body.is_ascii_alphanumeric()
}
const fn length(h: [u8; 8]) -> u32 {
  let size = h.skip::<4>().take::<2>()
  ((size[0] as u32) << u8::BITS) | (size[1] as u32)
}
const fn class(c: u8) -> u32 {
  if c.is_ascii_digit() {
    1
  } else if c.is_ascii_uppercase() {
    2
  } else if c.is_ascii_lowercase() {
    3
  } else if c.is_ascii_whitespace() {
    4
  } else {
    0
  }
}
const fn version() -> u32 {
  let (name, number) = REST.split_at::<1>()
  if name.is_ascii_alphabetic() && number.is_ascii_hexdigit() {
    (number[0] as u32) - 48
  } else {
    0
  }
}
const fn span(fields: [Field; 3]) -> u32 {
  let (first, rest) = fields.split_at::<1>()
  first[0].width + rest[0].width + rest[1].width + rest.skip::<1>()[0].offset
}
const fn log(bits: u32) -> u32 {
  match bits {
    u8::BITS => 3,
    u16::BITS => 4,
    u32::BITS => 5,
    u64::BITS => 6,
    _ => 0,
  }
}
const KINDS: u32 = class(HEADER[0]) * 1000 + class(HEADER[2]) * 100 + class(HEADER[6]) * 10 + class(HEADER[7])
const assert TAG == b"RC27" && TAG.is_ascii_alphanumeric() && !MAGIC.is_ascii_alphanumeric()
const assert MAGIC.split_at::<4>().0 == TAG && MAGIC.split_at::<5>().1 == REST && REST == b"v8"
const assert magic::<8>(HEADER) && !magic::<8>(HEADER.reverse()) && length(HEADER) == 16
const assert span(FIELDS) == 80 && log(i16::BITS) == 4 && u64::BITS.trailing_zeros() == log(u64::BITS)
const assert MASKS.len() == 8 && version() == 8 && KINDS == 2144
const assert !(0x0B as u8).is_ascii_whitespace() && b" \t\n\r".is_ascii_whitespace() && b"".is_ascii_digit()

out: u32
total: u32
fn main() {
  out += u64::BITS + length(HEADER) + version()
  total += KINDS + span(FIELDS) + log(u32::BITS) + MASKS.len()
}
// run: [0, 0] -> [88, 2237]
"#;

#[test]
fn const_builtins_v8_header_parser_runs_forward_and_backward_on_both_engines() {
    let file = Temp::with("const-builtins-v8.rc", KERNEL);
    let path = file.path().to_str().unwrap();
    for args in [
        vec!["check", path],
        vec!["test", path, "--engine", "both", "--opt"],
        vec!["fmt", "--check", path],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let named = recant(&["run", path, "--named"]);
    assert_eq!(named.code, Exit::Ok, "{named:?}");
    assert_eq!(named.out.trim(), "[88, 2237]\nout = 88\ntotal = 2237");
    let both = recant(&["run", path, "--engine", "both", "--round-trip"]);
    assert_eq!(both.code, Exit::Ok, "{both:?}");
    assert_eq!(
        both.out.trim(),
        "mir: [88, 2237]\nroundtrip: ok\nemu: [88, 2237]\nroundtrip: ok\nengines: match"
    );
}

#[test]
fn const_builtins_v8_reports_invalid_const_diagnostics() {
    for (declaration, message) in [
        ("const K = bool::BITS", "expected MIN, MAX, BITS, or BYTES"),
        ("const K = u8::WIDTH", "expected MIN, MAX, BITS, or BYTES"),
        (
            "const K = [1, 2, 3].skip::<3>()",
            "would produce a zero-length array",
        ),
        (
            "const K = [1, 2, 3].skip::<4>()",
            "`.skip::<4>()` is out of bounds for length 3",
        ),
        (
            "const K = b\"hello\".skip::<6>()",
            "`.skip::<6>()` is out of bounds for length 5",
        ),
        (
            "const K = [1, 2, 3].split_at::<0>()",
            "would produce a zero-length array",
        ),
        (
            "const K = [1, 2, 3].split_at::<3>()",
            "would produce a zero-length array",
        ),
        (
            "const K = b\"hello\".split_at::<6>()",
            "`.split_at::<6>()` is out of bounds for length 5",
        ),
        (
            "const K = [1, 2].skip()",
            "expects 1 const argument(s), found 0",
        ),
        (
            "const K = [1, 2].split_at::<1>(0)",
            "expects 0 argument(s), found 1",
        ),
        (
            "const K = (5 as u32).skip::<1>()",
            "requires a constant array or byte string receiver",
        ),
        (
            "const K = 65.is_ascii_digit()",
            "requires a u8, [u8; N], or byte string receiver",
        ),
        (
            "const K = b\"hi\"[0].is_ascii_alphabetic()",
            "requires a u8, [u8; N], or byte string receiver",
        ),
        (
            "const K = (65 as u16).is_ascii_uppercase()",
            "requires a u8, [u8; N], or byte string receiver",
        ),
        (
            "const K = [65 as u16, 66].is_ascii_hexdigit()",
            "requires a u8, [u8; N], or byte string receiver",
        ),
        (
            "const K = (65 as u8).is_ascii_whitespace(1)",
            "expects 0 argument(s), found 1",
        ),
    ] {
        let source =
            format!("edition \"2027\"\n{declaration}\nout: u32\nfn main() {{\n  out += 1\n}}\n");
        let file = Temp::with("const-builtins-v8-invalid.rc", &source);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_ne!(result.code, Exit::Ok, "{declaration}: {result:?}");
        let text = format!("{}{}", result.out, result.err);
        assert!(text.contains("R-WF-017"), "{declaration}: {text}");
        assert!(text.contains(message), "{declaration}: {text}");
        assert!(!text.contains("panicked"), "{declaration}: {text}");
    }
}
