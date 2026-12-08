use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SHOWCASE: &str = r#"edition "2027"

enum Option { None, Some(u32) }
struct Point { x: u32, y: i32 }
struct Big { a: u64, b: i64, c: bool, d: i8, arr: [u8; 2], o: Option, p: Point }
struct Wrap { opt: Option }
const A: [u32; 3] = [1, 2, 3]
const B: [u32; 3] = [1, 2, 3]
const T: (u32, bool) = (1, true)
const G: [[u8; 2]; 2] = [[1, 2], [3, 4]]
const P: Point = Point { x: 1, y: -2 }
const Q: Point = Point { x: 1, y: 2 }
const BIG: Big = Big { a: 0xFFFFFFFFFFFF, b: -5, c: true, d: -1, arr: [7, 8], o: Option::Some(3), p: P }
const PS: [Point; 2] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]
const TS: [(u32, u32); 2] = [(1, 2), (3, 4)]
const OS: [Option; 2] = [Option::None, Option::Some(5)]
const U8S: [u8; 2] = [255, 0]
const I8S: [i8; 2] = [-1, 2]
const I32S: [i32; 2] = [-7, 7]
const U64S: [u64; 2] = [0xFFFFFFFFFFFFFFFF, 1]
const I64S: [i64; 2] = [-1, 2]
const BS: [bool; 2] = [true, false]
const M = b"hi"
const N = b"hi"
const NEST: ((u32, bool), u32) = ((1, true), 2)
const fn reverse(a: [u32; 3]) -> [u32; 3] {
  [a[2], a[1], a[0]]
}
const fn same<const K: u32>(a: [u32; K], b: [u32; K]) -> bool {
  a == b
}
const fn pick(p: Point, q: Point) -> u32 {
  if p != q {
    1
  } else {
    0
  }
}
const fn hit(a: [u32; 3], t: (u32, bool)) -> u32 {
  if a == [1, 2, 3] && (1, true) == t {
    10
  } else {
    0
  }
}
const assert A == B
const assert A == [1, 2, 3] && [1, 2, 3] == A && A != [1, 2, 4]
const assert G == [[1, 2], [3, 4]] && [[1, 2], [3, 4]] == G && G != [[1, 2], [3, 5]]
const assert P == Point { x: 1, y: -2 } && Point { x: 1, y: -2 } == P && P != Q
const assert T == (1, true) && (1, true) == T && T != (1, false)
const assert NEST == ((1, true), 2) && NEST != ((1, false), 2)
const assert BIG == Big { a: 0xFFFFFFFFFFFF, b: -5, c: true, d: -1, arr: [7, 8], o: Option::Some(3), p: Point { x: 1, y: -2 } }
const assert BIG != Big { a: 0xFFFFFFFFFFFF, b: -5, c: true, d: -1, arr: [7, 8], o: Option::None, p: P }
const assert Wrap { opt: Option::None } == Wrap { opt: Option::None }
const assert PS == [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }] && TS == [(1, 2), (3, 4)]
const assert OS == [Option::None, Option::Some(5)] && OS != [Option::None, Option::Some(6)]
const assert U8S == [255, 0] && I8S == [-1, 2] && I32S == [-7, 7] && U64S == [0xFFFFFFFFFFFFFFFF, 1]
const assert I64S == [-1, 2] && BS == [true, false] && BS != [true, true]
const assert reverse([1, 2, 3]) == [3, 2, 1]
const assert same(A, B) && !same(A, [3, 2, 1])
const assert b"RC01" == b"RC01" && b"RC01" != b"RC02" && b"a" != b"ab" && b"" == b"" && M == N
const assert [1, 2, 3, 4] == [1, 2, 3, 4]
const EQ: bool = A == B
const NE: bool = P == Q
const Z: u32 = pick(P, Q) + hit(A, T)
const assert EQ && !NE
x: u32
fn main() {
  x += Z
}
// run: [0] -> [11]
"#;

#[test]
fn structural_equality_runs_through_every_tool() {
    let file = Temp::with("const-eq.rc", SHOWCASE);
    let path = file.path().to_str().unwrap();
    for args in [
        vec!["check", path],
        vec!["test", path, "--opt"],
        vec!["fmt", "--check", path],
        vec!["lint", path, "--json"],
        vec!["doc", path],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let run = recant(&["run", path]);
    assert_eq!(run.code, Exit::Ok, "{run:?}");
    assert!(run.out.contains("[11]"), "{run:?}");
}

#[test]
fn structural_equality_rejects_invalid_comparisons() {
    for (declaration, message) in [
        ("const X: bool = P < Q", "aggregate values support only"),
        ("const X: bool = T > T", "aggregate values support only"),
        ("const X: bool = A <= A", "aggregate values support only"),
        ("const X: bool = M >= N", "byte strings support only"),
        (
            "const fn f(p: Point) -> bool { p >= p }",
            "aggregate values support only",
        ),
        (
            "const fn f(a: [u32; 2]) -> bool { a + a == a }",
            "aggregate values support only",
        ),
        ("const X: bool = P == O", "structural type mismatch"),
        ("const X: bool = P == T", "structural type mismatch"),
        (
            "const fn f(p: Point, t: (u32, i32)) -> bool { p == t }",
            "structural type mismatch",
        ),
        (
            "const X: bool = T == (1, true, 3)",
            "structural type mismatch",
        ),
        (
            "const fn f(a: (u32, u32), t: (u32, u32, u32)) -> bool { a == t }",
            "structural type mismatch",
        ),
        (
            "const fn f(a: (u32, u32), t: (u32, bool)) -> bool { a == t }",
            "scalar type mismatch",
        ),
        ("const X: bool = A2 == A3", "array length mismatch"),
        (
            "const fn f(a: [u32; 2], b: [u32; 3]) -> bool { a == b }",
            "array length mismatch",
        ),
        ("const X: bool = A2 == W2", "scalar type mismatch"),
        (
            "const fn f(a: [u32; 2], b: [u64; 2]) -> bool { a == b }",
            "scalar type mismatch",
        ),
        (
            "const fn f<const K: u32, const L: u32>(a: [u32; K], b: [u32; L]) -> bool { a == b }",
            "structural type mismatch",
        ),
        ("const X: bool = A == 1", "structural type mismatch"),
        (
            "const fn f(a: [u32; 2]) -> bool { a == 1 }",
            "aggregate value with a scalar",
        ),
        (
            "const assert [1, 2] == b\"ab\"",
            "byte string compares only with a byte string",
        ),
        (
            "const fn f(p: Point, o: Option) -> bool { p == o }",
            "non-enum value",
        ),
        (
            "const X: bool = U8A == [256, 1]",
            "outside the scalar type range",
        ),
        ("const assert [1, 2] == [1, 3]", "const assert failed"),
    ] {
        let source = format!(
            "edition \"2027\"\nenum Option {{ None, Some(u32) }}\nstruct Point {{ x: u32, y: i32 }}\nstruct Other {{ x: u32, y: i32 }}\nconst A: [u32; 3] = [1, 2, 3]\nconst A2: [u32; 2] = [1, 2]\nconst A3: [u32; 3] = [1, 2, 3]\nconst W2: [u64; 2] = [1, 2]\nconst U8A: [u8; 2] = [1, 1]\nconst T: (u32, bool) = (1, true)\nconst P: Point = Point {{ x: 1, y: -2 }}\nconst Q: Point = Point {{ x: 1, y: 2 }}\nconst O: Other = Other {{ x: 1, y: -2 }}\nconst M = b\"hi\"\nconst N = b\"hi\"\n{declaration}\nx: u32\nfn main() {{ x += 1 }}\n"
        );
        let file = Temp::with("const-eq-bad.rc", &source);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_eq!(result.code, Exit::Diagnostics, "{declaration}: {result:?}");
        let text = format!("{}{}", result.out, result.err);
        assert!(text.contains("R-WF-017"), "{declaration}: {text}");
        assert!(text.contains(message), "{declaration}: {text}");
    }
}
