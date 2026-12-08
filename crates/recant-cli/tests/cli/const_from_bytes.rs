use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SHOWCASE: &str = r#"edition "2027"

const B4: [u8; 4] = [0x78, 0x56, 0x34, 0x12]
const WORD: u32 = u32::from_le_bytes(B4)
const MAGIC: u32 = u32::from_be_bytes(b"\xde\xad\xbe\xef")
const SWAPPED: u32 = u32::from_be_bytes(b"ABCD").swap_bytes()
const ROUNDTRIP: i64 = i64::from_le_bytes((-42 as i64).to_le_bytes())
const LOW: i16 = i16::from_be_bytes([0xFF, 0xFE])
const TINY: i8 = i8::from_le_bytes([0x80])
const SIGMA: [u32; 4] = [u32::from_le_bytes(w) for w in b"expand 32-byte k".chunks::<4>()]
const Z: [u32; u32::from_le_bytes([4, 0, 0, 0])] = [7; 4]
const assert SIGMA == [0x61707865, 0x3320646e, 0x79622d32, 0x6b206574]
const assert WORD == 0x12345678 && MAGIC == 0xDEADBEEF && SWAPPED == 0x44434241
const assert ROUNDTRIP == -42 && LOW == -2 && TINY == i8::MIN && len(Z) == 4
const assert u64::from_be_bytes((u64::MAX).to_be_bytes()) == u64::MAX
const fn load<const N: u32>(b: [u8; N]) -> u32 {
  u32::from_be_bytes(b)
}
const assert load::<4>(B4) == 0x78563412

out: u32
total: u32
fn main() {
  out ^= u32::from_le_bytes(b"expa")
  total += load::<4>(B4) + u32::from_be_bytes(B4).swap_bytes() + Z[0]
}
// run: [0, 0] -> [1634760805, 2324335249]
"#;

const PRELUDE: &str = "edition \"2027\"\nconst B4: [u8; 4] = [0x78, 0x56, 0x34, 0x12]\nconst W4: [u16; 4] = [1, 2, 3, 4]\n";

fn program(declarations: &str, body: &str) -> String {
    format!("{PRELUDE}{declarations}\nout: u32\nx: u32\nfn main() {{\n  {body}\n}}\n")
}

#[test]
fn const_from_bytes_every_tool_accepts_the_showcase() {
    let file = Temp::with("const-from-bytes.rc", SHOWCASE);
    let path = file.path().to_str().unwrap();
    for args in [
        vec!["check", path],
        vec!["test", path, "--engine", "both", "--opt"],
        vec!["fmt", "--check", path],
        vec!["lint", path, "--json"],
        vec!["doc", path, "--json"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let run = recant(&["run", path]);
    assert_eq!(run.code, Exit::Ok, "{run:?}");
    assert_eq!(run.out.trim(), "[1634760805, 2324335249]");
    let named = recant(&["run", path, "--named"]);
    assert_eq!(named.code, Exit::Ok, "{named:?}");
    assert_eq!(
        named.out.trim(),
        "[1634760805, 2324335249]\nout = 1634760805\ntotal = 2324335249"
    );
    let lint = recant(&["lint", path, "--json"]);
    assert!(lint.out.contains(r#""lints":[]"#), "{lint:?}");
    let doc = recant(&["doc", path, "--json"]);
    for value in [
        r#""expr":"u32::from_le_bytes(B4)","value":"305419896""#,
        r#""expr":"u32::from_be_bytes(b\"ABCD\").swap_bytes()","value":"1145258561""#,
        r#""expr":"i64::from_le_bytes((-42 as i64).to_le_bytes())","value":"-42""#,
        r#""expr":"i16::from_be_bytes([0xFF, 0xFE])","value":"-2""#,
        r#""expr":"i8::from_le_bytes([0x80])","value":"-128""#,
        r#""value":"[1634760805, 857760878, 2036477234, 1797285236]""#,
    ] {
        assert!(doc.out.contains(value), "{value}: {doc:?}");
    }
}

#[test]
fn const_from_bytes_bindgen_exports_the_folded_constants() {
    let file = Temp::with("const-from-bytes-bindgen.rc", SHOWCASE);
    let path = file.path().to_str().unwrap();
    let c = recant(&[
        "bindgen", path, "--lang", "c", "--name", "kernel", "--consts",
    ]);
    assert_eq!(c.code, Exit::Ok, "{c:?}");
    for line in [
        "static const uint32_t kernel_WORD = 305419896u;",
        "static const uint32_t kernel_MAGIC = 3735928559u;",
        "static const uint32_t kernel_SWAPPED = 1145258561u;",
        "static const int64_t kernel_ROUNDTRIP = -42LL;",
        "static const int16_t kernel_LOW = -2;",
        "static const int8_t kernel_TINY = -128;",
        "static const uint32_t kernel_SIGMA[4] = { 1634760805u, 857760878u, 2036477234u, 1797285236u };",
    ] {
        assert!(c.out.contains(line), "{line}: {c:?}");
    }
    let rust = recant(&[
        "bindgen", path, "--lang", "rust", "--name", "kernel", "--consts",
    ]);
    assert_eq!(rust.code, Exit::Ok, "{rust:?}");
    for line in [
        "pub const WORD: u32 = 305419896;",
        "pub const ROUNDTRIP: i64 = -42;",
        "pub const LOW: i16 = -2;",
        "pub const TINY: i8 = -128;",
        "pub const SIGMA: [u32; 4] = [1634760805, 857760878, 2036477234, 1797285236];",
    ] {
        assert!(rust.out.contains(line), "{line}: {rust:?}");
    }
}

#[test]
fn const_from_bytes_fold_in_runtime_positions() {
    for (body, expected) in [
        ("out ^= u32::from_le_bytes(b\"expa\")", "[1634760805, 0]"),
        ("out += u32::from_be_bytes(B4)", "[2018915346, 0]"),
        (
            "out += u32::from_be_bytes(B4).swap_bytes()",
            "[305419896, 0]",
        ),
        ("out += u16::from_le_bytes([1, 2]) as u32", "[513, 0]"),
        ("out += u8::from_be_bytes(b\"A\") as u32", "[65, 0]"),
        ("out += i8::from_le_bytes([0xFF]) as u32", "[4294967295, 0]"),
        (
            "out += i16::from_be_bytes([0xFF, 0xFE]) as u32",
            "[4294967294, 0]",
        ),
        (
            "out += i32::from_le_bytes([254, 255, 255, 255]) as u32",
            "[4294967294, 0]",
        ),
        (
            "out += u32::from_le_bytes(b\"expa\").to_be_bytes()[0] as u32",
            "[97, 0]",
        ),
        (
            "match x { u32::from_le_bytes([0, 0, 0, 0]) => { out += 5 }, _ => { out += 9 } }",
            "[5, 0]",
        ),
    ] {
        let file = Temp::with("const-from-bytes-runtime.rc", &program("", body));
        let path = file.path().to_str().unwrap();
        let run = recant(&["run", path]);
        assert_eq!(run.code, Exit::Ok, "{body}: {run:?}");
        assert_eq!(run.out.trim(), expected, "{body}");
    }
}

#[test]
fn const_from_bytes_report_invalid_const_diagnostics() {
    for (declaration, body, message) in [
        (
            "const K = bool::from_le_bytes([1])",
            "out += 1",
            "`bool::from_le_bytes` requires an integer scalar type, not bool",
        ),
        (
            "const K = u32::unknown(B4)",
            "out += 1",
            "unknown scalar associated function `u32::unknown`",
        ),
        (
            "const K = u32::from_le_bytes()",
            "out += 1",
            "`u32::from_le_bytes` expects 1 argument, found 0",
        ),
        (
            "const K = u32::from_le_bytes(B4, B4)",
            "out += 1",
            "`u32::from_le_bytes` expects 1 argument, found 2",
        ),
        (
            "const K = u32::from_le_bytes::<4>(b\"expa\")",
            "out += 1",
            "`u32::from_le_bytes` takes no const arguments",
        ),
        (
            "const K = u32::from_le_bytes([1, 2, 3])",
            "out += 1",
            "`u32::from_le_bytes` expects 4 byte(s), found 3",
        ),
        (
            "const K = u32::from_le_bytes(b\"ab\")",
            "out += 1",
            "`u32::from_le_bytes` expects 4 byte(s), found 2",
        ),
        (
            "const K = u8::from_be_bytes(b\"\")",
            "out += 1",
            "`u8::from_be_bytes` expects 1 byte(s), found 0",
        ),
        (
            "const K = u32::from_le_bytes([256, 0, 0, 0])",
            "out += 1",
            "byte 256 is outside the u8 range 0..=255",
        ),
        (
            "const K = u32::from_le_bytes([-1, 0, 0, 0])",
            "out += 1",
            "byte -1 is outside the u8 range 0..=255",
        ),
        (
            "const K = u32::from_le_bytes([1 as u16, 2, 3, 4])",
            "out += 1",
            "requires a [u8; 4] array or a 4-byte byte string",
        ),
        (
            "const K = u16::from_le_bytes([-1 as i8, 0])",
            "out += 1",
            "requires a [u8; 2] array or a 2-byte byte string",
        ),
        (
            "const K = u8::from_le_bytes([true])",
            "out += 1",
            "requires a [u8; 1] array or a 1-byte byte string",
        ),
        (
            "const K = u32::from_le_bytes(W4)",
            "out += 1",
            "requires a [u8; 4] array or a 4-byte byte string",
        ),
        (
            "const K = u32::from_le_bytes(7)",
            "out += 1",
            "requires a [u8; 4] array or a 4-byte byte string",
        ),
        (
            "",
            "out += u32::from_le_bytes(x)",
            "argument or value is not constant",
        ),
        (
            "",
            "out += u32::from_le_bytes([1, 2, 3])",
            "`u32::from_le_bytes` expects 4 byte(s), found 3",
        ),
    ] {
        let file = Temp::with("const-from-bytes-invalid.rc", &program(declaration, body));
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_ne!(result.code, Exit::Ok, "{declaration} {body}: {result:?}");
        let text = format!("{}{}", result.out, result.err);
        assert!(text.contains("R-WF-017"), "{declaration} {body}: {text}");
        assert!(text.contains(message), "{declaration} {body}: {text}");
        assert!(!text.contains("panicked"), "{declaration} {body}: {text}");
    }
}
