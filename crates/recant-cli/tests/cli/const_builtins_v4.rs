use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SHOWCASE: &str = r#"edition "2027"

const A: [i8; 3] = [-5, 3, -10]
const U: u32 = 0x01020304
const LE: [u8; 4] = U.to_le_bytes()
const BE: [u8; 4] = U.to_be_bytes()
const W8: [u8; 8] = (0x0102030405060708 as u64).to_be_bytes()
const SORTED: [i8; 3] = A.sort()
const TURNED: [u32; 4] = [1, 2, 3, 4].rotate_left(1)
const BACK = b"cab".rotate_right(1)
const LOW: i8 = A.min()
const HIGH: u8 = b"cab".max()
const PROD: u32 = [2, 3, 4].product()
const assert (0x01020304 as u32).to_be_bytes().reverse() == LE
const assert A.sort().rotate_left(1) == [-5, 3, -10]
const assert SORTED.is_sorted() && !A.is_sorted() && b"".is_sorted()
const assert BACK == b"bca" && LOW == -10 && HIGH == 99
const assert (-1 as i16).to_le_bytes() == [255, 255] && W8[7] == 8
const assert U.min(7) == 7 && U.rotate_left(8) == 0x02030401
const fn top<const N: u32>(a: [u32; N]) -> u32 {
  a.sort().rotate_right(1)[0] + a.min()
}
const assert top::<4>([4, 1, 3, 2]) == 5

out: u32
total: u32
fn main() {
  out += (LE[0] as u32) + (BE[0] as u32) + TURNED[0]
  total += PROD + top::<4>([4, 1, 3, 2]) + (HIGH as u32)
}
// run: [0, 0] -> [7, 128]
"#;

const PRELUDE: &str =
    "edition \"2027\"\nconst A: [u32; 4] = [4, 1, 3, 2]\nconst F: [bool; 2] = [true, false]\n";

fn program(declarations: &str, body: &str) -> String {
    format!("{PRELUDE}{declarations}\nout: u32\nfn main() {{\n  {body}\n}}\n")
}

#[test]
fn const_builtins_v4_every_tool_accepts_the_showcase() {
    let file = Temp::with("const-builtins-v4.rc", SHOWCASE);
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
    assert_eq!(run.out.trim(), "[7, 128]");
    let named = recant(&["run", path, "--named"]);
    assert_eq!(named.code, Exit::Ok, "{named:?}");
    assert_eq!(named.out.trim(), "[7, 128]\nout = 7\ntotal = 128");
    let doc = recant(&["doc", path, "--json"]);
    for value in [
        r#""expr":"U.to_le_bytes()","value":"[4, 3, 2, 1]""#,
        r#""expr":"U.to_be_bytes()","value":"[1, 2, 3, 4]""#,
        r#""expr":"A.sort()","value":"[-10, -5, 3]""#,
        r#""expr":"[1, 2, 3, 4].rotate_left(1)","value":"[2, 3, 4, 1]""#,
        r#""expr":"A.min()","value":"-10""#,
        r#""expr":"[2, 3, 4].product()","value":"24""#,
    ] {
        assert!(doc.out.contains(value), "{value}: {doc:?}");
    }
}

#[test]
fn const_builtins_v4_fold_in_runtime_positions() {
    for (body, expected) in [
        ("out += A.min() + A.max()", "[5]"),
        ("out += A.sort()[0] + A.sort()[3]", "[5]"),
        ("out += A.rotate_left(1)[0] + A.rotate_right(1)[0]", "[3]"),
        ("out += A.product()", "[24]"),
        ("out += (0x01020304 as u32).to_be_bytes()[3] as u32", "[4]"),
        ("out += b\"cab\".sort()[0] as u32", "[97]"),
        ("out += b\"cab\".min() as u32", "[97]"),
        ("out += A.sort().is_sorted() as u32", "[1]"),
    ] {
        let file = Temp::with("const-builtins-v4-runtime.rc", &program("", body));
        let path = file.path().to_str().unwrap();
        let run = recant(&["run", path]);
        assert_eq!(run.code, Exit::Ok, "{body}: {run:?}");
        assert_eq!(run.out.trim(), expected, "{body}");
    }
}

#[test]
fn const_builtins_v4_report_invalid_const_diagnostics() {
    for (declaration, message) in [
        (
            "const K = A.to_le_bytes()",
            "`.to_le_bytes()` requires an integer scalar receiver",
        ),
        (
            "const K = 0x0102030405060708.to_be_bytes()",
            "needs a cast such as `as u64`",
        ),
        (
            "const K = b\"\".min()",
            "cannot take .min() of an empty byte string",
        ),
        (
            "const K = F.max()",
            "`.max()` requires an integer array or byte string receiver",
        ),
        (
            "const K = A.min(3)",
            "built-in method `.min` expects 0 argument(s), found 1",
        ),
        (
            "const K = 5.max()",
            "built-in method `.max` expects 1 argument(s), found 0",
        ),
        (
            "const K = F.sort()",
            "`.sort()` requires an integer array or byte string receiver",
        ),
        (
            "const K = F.is_sorted()",
            "`.is_sorted()` requires an integer array or byte string receiver",
        ),
        (
            "const K = b\"ab\".product()",
            "`.product()` requires an integer array receiver",
        ),
        ("const K = A.rotate_left(-1)", "outside u32 range"),
    ] {
        let file = Temp::with(
            "const-builtins-v4-invalid.rc",
            &program(declaration, "out += 1"),
        );
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_ne!(result.code, Exit::Ok, "{declaration}: {result:?}");
        let text = format!("{}{}", result.out, result.err);
        assert!(text.contains("R-WF-017"), "{declaration}: {text}");
        assert!(text.contains(message), "{declaration}: {text}");
        assert!(!text.contains("panicked"), "{declaration}: {text}");
    }
}
