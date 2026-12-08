use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SHOWCASE: &str = r#"edition "2027"

struct P { x: u32, y: u32 }
const A8: u8 = 0x81
const S8: i8 = -1
const N8: i8 = -5
const T8: i8 = 1
const M8: i8 = -2
const A16: u16 = 0x1234
const S16: i16 = -300
const A32: u32 = 0x80000001
const S32: i32 = -7
const A64: u64 = 0x0102030405060708
const S64: i64 = -9
const Z8: u8 = 0
const Z16: u16 = 0
const Z32: u32 = 0
const Z64: u64 = 0
const W = 0xff
const Q: P = P { x: 3, y: 4 }
const GRID: [[u32; 3]; 2] = [[1, 2, 3], [4, 5, 6]]
const BYTES = b"hello"
const PTS: [P; 2] = [P { x: 1, y: 2 }, P { x: 3, y: 4 }]
const fn sum_len<const N: u32>(a: [u32; N]) -> u32 {
  a.len()
}
const fn bitrev(i: u32) -> u32 {
  i.reverse_bits().rotate_right(29)
}
const fn total(xs: [u32; 4]) -> u32 {
  let mut s: u32 = 0
  for i in 0..xs.len() {
    s += xs[i].count_ones()
  }
  s
}
const fn make() -> [u32; 5] {
  [0; 5]
}
const BITREV: [u32; 8] = [bitrev(i) for i in 0..8]
const POP: [u32; 16] = [i.count_ones() for i in 0..16]
const assert A8.count_ones() == 2
const assert S8.count_ones() == 8
const assert S8.leading_zeros() == 0
const assert T8.leading_zeros() == 7
const assert N8.abs() == 5
const assert M8.rotate_left(1) == -3
const assert S8.reverse_bits() == -1
const assert A8.reverse_bits() == 0x81
const assert A8.swap_bytes() == 0x81
const assert A8.rotate_left(9) == 0x03
const assert A8.rotate_right(1) == 0xc0
const assert A8.count_zeros() == 6
const assert Z8.trailing_zeros() == 8
const assert Z16.trailing_zeros() == 16
const assert Z32.trailing_zeros() == 32
const assert Z64.trailing_zeros() == 64
const assert Z8.leading_zeros() == 8
const assert Z64.leading_zeros() == 64
const assert A16.swap_bytes() == 0x3412
const assert A16.leading_zeros() == 3
const assert S16.abs() == 300
const assert S16.count_ones() == 11
const assert A32.rotate_left(1) == 3
const assert A32.rotate_right(33) == 0xc0000000
const assert A32.trailing_zeros() == 0
const assert S32.abs() == 7
const assert S32.min(3) == -7
const assert S32.max(3) == 3
const assert A64.swap_bytes() == 0x0807060504030201
const assert A64.rotate_left(64) == A64
const assert A64.leading_zeros() == 7
const assert S64.abs() == 9
const assert S64.clamp(-3, 3) == -3
const assert A32.clamp(1, 5) == 5
const assert A32.min(9) == 9
const assert W.count_ones() == 8
const assert W.rotate_left(28) == 0xf000000f
const assert Q.x.rotate_left(3) == 24
const assert PTS[1].x.count_ones() == 2
const assert GRID.len() == 2
const assert GRID[0].len() == 3
const assert BYTES.len() == 5
const assert PTS.len() == 2
const assert make().len() == 5
const assert sum_len([1, 2, 3]) == 3
const assert total([1, 3, 7, 15]) == 10
const assert BITREV[1] == 4
const assert BITREV[3] == 6
const assert POP[15] == 4
const assert A32.rotate_left(7).reverse_bits().swap_bytes().count_ones() == 2
const assert A8.min(3) == 3
const assert N8.max(-9) == -5
const assert N8.clamp(-3, 3) == -3
const assert A16.clamp(0x2000, 0x3000) == 0x2000
const assert S16.min(0) == -300
const assert S16.rotate_right(4) == 20461
const assert S32.swap_bytes() == -100663297
const assert S32.leading_zeros() == 0
const assert S64.reverse_bits() == -1152921504606846977
const assert S64.count_zeros() == 1
const assert A64.max(1) == A64
const assert W.min(3) == 3
const K: u32 = A32.rotate_left(5)
out: u32
fn main() {
  out += K + BITREV[1] + POP[7]
}
// run: [0] -> [55]
"#;

#[test]
fn const_builtins_every_tool_accepts_the_showcase() {
    let file = Temp::with("const-builtins.rc", SHOWCASE);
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
    assert_eq!(run.out.trim(), "[55]");
    let doc = recant(&["doc", path, "--json"]);
    assert!(
        doc.out.contains("const fn bitrev(i: u32) -> u32"),
        "{doc:?}"
    );
    let wrapped = concat!(
        "edition \"2027\"\n",
        "const fn wrap_check() -> u32 {\n",
        "  let mut y: u8 = 255\n",
        "  y += 1\n",
        "  if y.count_ones() == 0 && y.min(5) == 0 && y.max(5) == 5 && y.clamp(2, 5) == 2 { 1 } else { 0 }\n",
        "}\n",
        "const assert wrap_check() == 1\n",
        "out: u32\n",
        "fn main() { out += wrap_check() }\n",
    );
    let file = Temp::with("const-builtins-wrap.rc", wrapped);
    let checked = recant(&["check", file.path().to_str().unwrap()]);
    assert_eq!(checked.code, Exit::Ok, "{checked:?}");
}

#[test]
fn const_builtins_reject_invalid_calls() {
    for (expr, message) in [
        ("A32.count_ones::<1>()", "takes no const arguments"),
        ("A32.count_ones(1)", "expects 0 argument(s), found 1"),
        ("A32.clamp(1)", "expects 2 argument(s), found 1"),
        ("B.count_ones()", "requires an integer receiver, not bool"),
        (
            "A32.abs()",
            "requires a signed i8, i16, i32, or i64 receiver",
        ),
        ("W.abs()", "requires a signed i8, i16, i32, or i64 receiver"),
        ("MIN8.abs()", "signed minimum overflows"),
        ("MIN32.abs()", "signed minimum overflows"),
        ("MIN64.abs()", "signed minimum overflows"),
        ("A32.clamp(10, 5)", "requires lo <= hi"),
        ("A32.min(A64)", "scalar type mismatch"),
        ("A32.rotate_left(-1)", "outside u32 range"),
        (
            "A32.len()",
            "requires a constant array or byte string receiver",
        ),
        (
            "A32.frobnicate()",
            "unknown built-in const method `.frobnicate`",
        ),
        ("Q.len()", "unknown const receiver method `P::len`"),
    ] {
        let source = format!(
            "edition \"2027\"\nstruct P {{ x: u32 }}\nconst Q: P = P {{ x: 1 }}\nconst A32: u32 = 5\nconst A64: u64 = 5\nconst W = 3\nconst B: bool = true\nconst MIN8: i8 = -128\nconst MIN32: i32 = -2147483648\nconst MIN64: i64 = -9223372036854775808\nconst K: u32 = {expr}\nout: u32\nfn main() {{ out += 1 }}\n"
        );
        let file = Temp::with("const-builtins-bad.rc", &source);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_ne!(result.code, Exit::Ok, "{expr}: {result:?}");
        assert!(result.err.contains("R-WF-017"), "{expr}: {result:?}");
        assert!(result.err.contains(message), "{expr}: {result:?}");
    }
}

#[test]
fn const_builtins_reject_invalid_calls_in_const_fn_bodies() {
    for (body, message) in [
        ("x.count_ones()", "requires an integer receiver, not bool"),
        ("y.abs()", "requires a signed i8, i16, i32, or i64 receiver"),
        ("y.min(z)", "scalar type mismatch"),
    ] {
        let source = format!(
            "edition \"2027\"\nconst fn bad(x: bool, y: u32, z: u64) -> u32 {{ {body} }}\nout: u32\nfn main() {{ out += 1 }}\n"
        );
        let file = Temp::with("const-builtins-body.rc", &source);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_ne!(result.code, Exit::Ok, "{body}: {result:?}");
        assert!(result.err.contains("R-WF-017"), "{body}: {result:?}");
        assert!(result.err.contains(message), "{body}: {result:?}");
    }
}
