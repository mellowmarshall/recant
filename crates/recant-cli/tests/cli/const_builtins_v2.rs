use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SHOWCASE: &str = r#"edition "2027"

struct P { x: u32, y: u32 }
enum Color { Red, Green, Blue }
const ARR: [u32; 3] = [1, 2, 3]
const U8S: [u8; 2] = [200, 100]
const I8S: [i8; 2] = [-100, -100]
const U64S: [u64; 2] = [0xffffffffffffffff, 2]
const I64S: [i64; 2] = [9223372036854775807, 1]
const GRID: [[u32; 2]; 3] = [[1, 2], [3, 4], [5, 6]]
const PTS: [P; 2] = [P { x: 1, y: 2 }, P { x: 3, y: 4 }]
const TUPS: [(u32, bool); 2] = [(1, true), (2, false)]
const COLS: [Color; 3] = [Color::Red, Color::Green, Color::Red]
const BYTES = b"hello"
const EMPTY = b""
const BYTES_ARR: [u8; 3] = [1, 255, 3]
const N3: i8 = -3
const B2: u8 = 2
const B128: u8 = 128
const B255: u8 = 255
const BIG: u64 = 0x8000000000000000
const MIN8: i8 = -128
const MIN64: i64 = -9223372036854775808
const MAX64: i64 = 9223372036854775807
const TWO64: u64 = 2
const Z32: u32 = 0
const NEG: i32 = -42
const POS16: i16 = 7
const W = 16
const fn flip<const N: u32>(a: [u32; N]) -> [u32; N] {
  a.reverse()
}
const fn head<const N: u32>(a: [u32; N]) -> u32 {
  a.reverse().first()
}
const fn wrap_pow() -> u8 {
  let mut y: u8 = 255
  y += 3
  y.pow(3)
}
const fn bsum(xs: [u8; 3]) -> u8 {
  xs.sum()
}
const assert ARR.first() == 1
const assert ARR.last() == 3
const assert ARR.reverse() == [3, 2, 1]
const assert ARR.reverse().first() == 3
const assert ARR.reverse().starts_with([3, 2])
const assert ARR.contains(2)
const assert !ARR.contains(9)
const assert ARR.count(2) == 1
const assert ARR.sum() == 6
const assert ARR.starts_with([1, 2])
const assert !ARR.starts_with([1, 2, 3, 4])
const assert ARR.ends_with([2, 3])
const assert U8S.sum() == 44
const assert I8S.sum() == 56
const assert U64S.sum() == 1
const assert I64S.sum() == -9223372036854775808
const assert GRID.reverse() == [[5, 6], [3, 4], [1, 2]]
const assert GRID.first() == [1, 2]
const assert GRID.contains([3, 4])
const assert GRID.count([1, 2]) == 1
const assert GRID.starts_with([[1, 2]])
const assert PTS.contains(P { x: 1, y: 2 })
const assert PTS.last().x == 3
const assert PTS.reverse().first().y == 4
const assert TUPS.contains((2, false))
const assert TUPS.reverse().first() == (2, false)
const assert COLS.count(Color::Red) == 2
const assert COLS.reverse().first() == Color::Red
const assert BYTES.first() == 104
const assert BYTES.last() == 111
const assert BYTES.reverse() == b"olleh"
const assert EMPTY.reverse() == b""
const assert BYTES.contains(108)
const assert BYTES.count(108) == 2
const assert BYTES.starts_with(b"he")
const assert BYTES.ends_with(b"lo")
const assert BYTES.starts_with(b"")
const assert EMPTY.starts_with(b"")
const assert !BYTES.starts_with(b"helloo")
const assert BYTES_ARR.contains(255)
const assert flip([1, 2, 3]) == [3, 2, 1]
const assert head([4, 5, 6]) == 6
const assert N3.pow(3) == -27
const assert B2.pow(8) == 0
const assert TWO64.pow(32) == 0x100000000
const assert Z32.pow(0) == 1
const assert W.pow(2) == 256
const assert wrap_pow() == 8
const assert !Z32.is_power_of_two()
const assert B2.is_power_of_two()
const assert BIG.is_power_of_two()
const assert Z32.next_power_of_two() == 1
const assert B128.next_power_of_two() == 128
const assert B255.ilog2() == 7
const assert BIG.ilog2() == 63
const assert W.ilog2() == 4
const assert MIN8.abs_diff(127) == 255
const assert MIN64.abs_diff(MAX64) == 0xffffffffffffffff
const assert ARR.first().abs_diff(10) == 9
const assert NEG.signum() == -1
const assert POS16.signum() == 1
const assert MIN8.signum() == -1
const assert bsum([200, 100, 1]) == 45
const fn total<const N: u32>(a: [u32; N]) -> u32 {
  a.sum() + a.first() + a.last() + a.count(1)
}
const fn has<const N: u32>(a: [u8; N], x: u8) -> bool {
  a.contains(x) && a.reverse().ends_with([a.first()])
}
const fn dead() -> u8 {
  let e = b""
  if e.len() == 0 {
    0
  } else {
    e.first()
  }
}
const assert total([1, 2, 3]) == 11
const assert has([1, 2, 3], 2)
const assert dead() == 0
const assert MIN64.abs_diff(0) == 0x8000000000000000
const assert MAX64.signum() == 1
const assert MIN64.signum() == -1
const assert U64S.first().abs_diff(0) == 0xffffffffffffffff
const assert I64S.reverse().last() == MAX64
const K: u32 = ARR.reverse().first() + ARR.sum()
out: u32
fn main() {
  out += K + total([1, 1])
}
// run: [0] -> [15]
"#;

#[test]
fn const_builtins_v2_every_tool_accepts_the_showcase() {
    let file = Temp::with("const-builtins-v2.rc", SHOWCASE);
    let path = file.path().to_str().unwrap();
    for args in [
        vec!["check", path],
        vec!["test", path, "--opt"],
        vec!["fmt", "--check", path],
        vec!["lint", path, "--json"],
        vec!["doc", path, "--json"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let run = recant(&["run", path]);
    assert_eq!(run.code, Exit::Ok, "{run:?}");
    assert_eq!(run.out.trim(), "[15]");
    let doc = recant(&["doc", path, "--json"]);
    assert!(doc.out.contains("const fn wrap_pow() -> u8"), "{doc:?}");
}

const PRELUDE: &str = "edition \"2027\"\nstruct P { x: u32 }\nconst Q: P = P { x: 1 }\nconst U8A: [u8; 2] = [1, 2]\nconst U32A: [u32; 3] = [1, 2, 3]\nconst BA: [bool; 2] = [true, false]\nconst PA: [P; 1] = [P { x: 1 }]\nconst GRID: [[u32; 2]; 1] = [[1, 2]]\nconst E = b\"\"\nconst S = b\"abc\"\nconst I32: i32 = -1\nconst U32: u32 = 5\nconst B: bool = true\nconst U8: u8 = 129\nconst U32B: u32 = 0x80000001\nconst U64B: u64 = 0x8000000000000001\nconst Z: u32 = 0\n";

#[test]
fn const_builtins_v2_reject_invalid_calls() {
    for (expr, message) in [
        ("E.first()", "cannot take .first() of an empty byte string"),
        ("E.last()", "cannot take .last() of an empty byte string"),
        ("U8A.contains(256)", "outside the scalar type range"),
        ("U8A.count(256)", "outside the scalar type range"),
        ("U32A.contains(I32)", "scalar type mismatch"),
        ("U32A.contains([1])", "structural type mismatch"),
        ("S.contains(256)", "requires a u8 argument"),
        ("S.contains(-1)", "requires a u8 argument"),
        ("S.contains(I32)", "requires a u8 argument"),
        ("S.contains(B)", "requires a u8 argument"),
        ("S.count(256)", "requires a u8 argument"),
        ("BA.sum()", "requires an integer array receiver"),
        ("PA.sum()", "requires an integer array receiver"),
        ("GRID.sum()", "requires an integer array receiver"),
        ("S.sum()", "requires an integer array receiver"),
        (
            "U32.sum()",
            "requires a constant array or byte string receiver",
        ),
        ("U32A.starts_with([I32])", "scalar type mismatch"),
        ("U8A.starts_with([256])", "outside the scalar type range"),
        (
            "U8A.ends_with([1, 2, 300])",
            "outside the scalar type range",
        ),
        ("U32A.starts_with(1)", "requires an array argument"),
        ("S.starts_with(U8A)", "requires a byte string argument"),
        ("S.ends_with(1)", "requires a byte string argument"),
        (
            "U32.first()",
            "requires a constant array or byte string receiver",
        ),
        ("Q.first()", "unknown const receiver method `P::first`"),
        ("U32.pow(I32)", "requires a u32 exponent"),
        ("U32.pow(-1)", "requires a u32 exponent"),
        ("U32.pow(B)", "requires a u32 exponent"),
        ("U32.pow(4294967296)", "requires a u32 exponent"),
        ("B.pow(2)", "requires an integer receiver, not bool"),
        ("U32A.pow(2)", "requires an integer scalar receiver"),
        (
            "I32.is_power_of_two()",
            "requires an unsigned u8, u16, u32, or u64",
        ),
        (
            "B.is_power_of_two()",
            "requires an integer receiver, not bool",
        ),
        (
            "I32.next_power_of_two()",
            "requires an unsigned u8, u16, u32, or u64",
        ),
        ("U8.next_power_of_two()", "overflows the receiver type"),
        ("U32B.next_power_of_two()", "overflows the receiver type"),
        ("U64B.next_power_of_two()", "overflows the receiver type"),
        ("I32.ilog2()", "requires an unsigned u8, u16, u32, or u64"),
        ("Z.ilog2()", "`.ilog2()` of zero is undefined"),
        ("B.abs_diff(1)", "requires an integer receiver, not bool"),
        ("U32A.abs_diff(1)", "expected a constant scalar"),
        ("U32.abs_diff(I32)", "scalar type mismatch"),
        ("U32.signum()", "requires a signed i8, i16, i32, or i64"),
        ("B.signum()", "requires an integer receiver, not bool"),
        ("U8A.contains(1, 2)", "expects 1 argument(s), found 2"),
        ("U32A.reverse(1)", "expects 0 argument(s), found 1"),
        ("U32A.first::<1>()", "takes no const arguments"),
    ] {
        let source = format!("{PRELUDE}const K = {expr}\nout: u32\nfn main() {{ out += 1 }}\n");
        let file = Temp::with("const-builtins-v2-bad.rc", &source);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_ne!(result.code, Exit::Ok, "{expr}: {result:?}");
        assert!(result.err.contains("R-WF-017"), "{expr}: {result:?}");
        assert!(result.err.contains(message), "{expr}: {result:?}");
    }
}

#[test]
fn const_builtins_v2_reject_invalid_calls_in_const_fn_bodies() {
    for (body, message) in [
        ("if xs.contains(y) { 1 } else { 0 }", "scalar type mismatch"),
        ("xs.count(b)", "scalar type mismatch"),
        ("bs.sum()", "requires an integer array receiver"),
        ("ps.sum()", "requires an integer array receiver"),
        (
            "u.first()",
            "requires a constant array or byte string receiver",
        ),
        (
            "if xs.starts_with([y]) { 1 } else { 0 }",
            "scalar type mismatch",
        ),
        (
            "if xs.starts_with(u) { 1 } else { 0 }",
            "requires an array argument",
        ),
        ("y.ilog2()", "requires an unsigned u8, u16, u32, or u64"),
        (
            "if y.is_power_of_two() { 1 } else { 0 }",
            "requires an unsigned u8, u16, u32, or u64",
        ),
        ("u.signum()", "requires a signed i8, i16, i32, or i64"),
        ("u.pow(y)", "scalar type mismatch"),
        ("u.abs_diff(y)", "scalar type mismatch"),
        ("s.first()", "scalar type mismatch"),
    ] {
        let source = format!(
            "edition \"2027\"\nstruct P {{ x: u32 }}\nconst fn bad(xs: [u32; 3], bs: [bool; 2], ps: [P; 1], s: [u8; 2], y: i32, u: u32, b: bool) -> u32 {{ {body} }}\nout: u32\nfn main() {{ out += 1 }}\n"
        );
        let file = Temp::with("const-builtins-v2-body.rc", &source);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_ne!(result.code, Exit::Ok, "{body}: {result:?}");
        assert!(result.err.contains("R-WF-017"), "{body}: {result:?}");
        assert!(result.err.contains(message), "{body}: {result:?}");
    }
}

#[test]
fn const_builtins_v2_live_branch_on_empty_bytes_rejects() {
    let source = concat!(
        "edition \"2027\"\n",
        "const fn live() -> u8 {\n",
        "  let e = b\"\"\n",
        "  if e.len() == 1 { 0 } else { e.last() }\n",
        "}\n",
        "const assert live() == 0\n",
        "out: u32\n",
        "fn main() { out += 1 }\n",
    );
    let file = Temp::with("const-builtins-v2-live.rc", source);
    let result = recant(&["check", file.path().to_str().unwrap()]);
    assert_ne!(result.code, Exit::Ok, "{result:?}");
    assert!(result.err.contains("R-WF-017"), "{result:?}");
    assert!(
        result
            .err
            .contains("cannot take .last() of an empty byte string"),
        "{result:?}"
    );
}
