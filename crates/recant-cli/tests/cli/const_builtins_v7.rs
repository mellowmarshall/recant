use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const KERNEL: &str = r#"edition "2027"

struct Point { x: u32, y: u32 }

const A: [u32; 3] = [1, 2, 3]
const PUT: [u32; 3] = A.set(1, 9)
const TURN: [u32; 3] = A.swap(0, 2)
const FLAT: [u32; 3] = A.fill(7)
const PS: [Point; 2] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]
const MOVED: [Point; 2] = PS.swap(0, 1).set(1, Point { x: 5, y: 6 })
const MSG = b"ab".set(0, 'Z').swap(0, 1).to_ascii_lowercase()
const LOUD: [u8; 4] = [0x61 as u8, 0x42, 0x80, 0xFF].to_ascii_uppercase()
const UP: u8 = ('q' as u8).to_ascii_uppercase()
const fn put<const N: u32>(a: [u32; N], i: u32, v: u32) -> [u32; N] {
  a.set(i, v)
}
const fn shout<const N: u32>(a: [u8; N]) -> [u8; N] {
  a.swap(0, N - 1).to_ascii_uppercase()
}
const fn ascii(c: u8) -> bool {
  c.is_ascii() && c.eq_ignore_ascii_case(c.to_ascii_lowercase())
}
const SUM: u32 = PUT[1] + TURN[0] + FLAT[2] + MOVED[0].x + MOVED[1].y + (LOUD[0] as u32) + (UP as u32) + MSG.len()
const assert MSG == b"bz" && b"".fill(0) == b"" && b"".is_ascii()
const assert LOUD == [0x41, 0x42, 0x80, 0xFF] && !LOUD.is_ascii()
const assert b"Hello".eq_ignore_ascii_case(b"hELLO") && !b"Hello".eq_ignore_ascii_case(b"Hell")
const assert put::<3>(A, 2, 8) == [1, 2, 8] && shout::<2>([0x61, 0x62]) == [0x42, 0x41]
const assert ascii('A') && !ascii(0x80)

out: u32
total: u32
fn main() {
  out += SUM
  total += put::<3>(A, 0, 40)[0] + (shout::<2>([0x61, 0x62])[1] as u32)
}
// run: [0, 0] -> [176, 105]
"#;

#[test]
fn const_builtins_v7_kernel_runs_forward_and_backward_on_both_engines() {
    let file = Temp::with("const-builtins-v7.rc", KERNEL);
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
    assert_eq!(named.out.trim(), "[176, 105]\nout = 176\ntotal = 105");
}

#[test]
fn const_builtins_v7_reports_invalid_const_diagnostics() {
    for (declaration, message) in [
        (
            "const K = [1, 2].set(2, 1)",
            "index 2 is out of bounds for length 2",
        ),
        ("const K = [1, 2].swap(-1, 0)", "index -1 is out of bounds"),
        (
            "const K = b\"\".set(0, 1)",
            "index 0 is out of bounds for length 0",
        ),
        (
            "const K = b\"ab\".set(0, 256)",
            "requires a u8 value in 0..=255",
        ),
        (
            "const K = b\"ab\".fill(-1)",
            "requires a u8 value in 0..=255",
        ),
        (
            "const K = (5 as u32).fill(1)",
            "requires a constant array or byte string receiver",
        ),
        (
            "const K = (65 as u16).is_ascii()",
            "requires a u8, [u8; N], or byte string receiver",
        ),
        (
            "const K = 65.to_ascii_uppercase()",
            "requires a u8, [u8; N], or byte string receiver",
        ),
        (
            "const K = [65 as u16, 66].to_ascii_lowercase()",
            "requires a u8, [u8; N], or byte string receiver",
        ),
        (
            "const K = b\"ab\".eq_ignore_ascii_case(65 as u8)",
            "requires a [u8; N] or byte string argument",
        ),
        (
            "const K = [1, 2].set::<1>(0, 1)",
            "takes no const arguments",
        ),
        ("const K = [1, 2].swap(0)", "expects 2 argument(s), found 1"),
    ] {
        let source =
            format!("edition \"2027\"\n{declaration}\nout: u32\nfn main() {{\n  out += 1\n}}\n");
        let file = Temp::with("const-builtins-v7-invalid.rc", &source);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_ne!(result.code, Exit::Ok, "{declaration}: {result:?}");
        let text = format!("{}{}", result.out, result.err);
        assert!(text.contains("R-WF-017"), "{declaration}: {text}");
        assert!(text.contains(message), "{declaration}: {text}");
        assert!(!text.contains("panicked"), "{declaration}: {text}");
    }
}
