use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SHOWCASE: &str = r#"edition "2027"

struct Point { x: u32, y: u32 }
const A: [u32; 4] = [1, 2, 3, 4]
const N8: [u8; 4] = [250, 251, 252, 253]
const S: [i16; 3] = [-1, 0, 1]
const G: [[u8; 2]; 2] = [[1, 2], [3, 4]]
const PS: [Point; 2] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]
const E: [(u32, u32); 3] = [10, 20, 30].enumerate()
const Z: [(u32, bool); 2] = [1, 2].zip([true, false])
const C: [[u8; 2]; 2] = N8.chunks::<2>()
const J: [u8; 6] = N8.concat([1, 2])
const B = b"ab".concat(b"cd")
const W = A.windows::<2>()
const M: [u32; 2] = A.slice::<1, 2>()
const assert [1, 2].concat([3, 4]) == A
const assert b"".concat(b"ab") == b"ab"
const assert b"hello".slice::<1, 3>() == b"ell"
const assert b"hello".take::<0>() == b""
const assert A.take::<1>() == [1]
const assert A.chunks::<2>().flatten().reverse() == [4, 3, 2, 1]
const assert A.windows::<3>() == [[1, 2, 3], [2, 3, 4]]
const assert b"abcd".chunks::<2>() == [[97, 98], [99, 100]]
const assert G.flatten().sum() == 10
const assert A.enumerate()[1].0 == 1 && A.enumerate()[1].1 == 2
const assert [x + i for (i, x) in A.enumerate()] == [1, 3, 5, 7]
const assert [a ^ b for (a, b) in A.zip([4, 3, 2, 1])] == [5, 1, 1, 5]
const assert PS.concat(PS).slice::<3, 1>()[0].y == 4
const assert S.concat([-2]).sum() == -2
const assert J.sum() == 241 && B == b"abcd" && C[1][0] == 252 && W[2][1] == 4
const assert E[2].1 == 30 && Z[1].0 == 2 && M == [2, 3]
const fn head<const N: u32, const K: u32>(a: [u32; N]) -> [u32; K] {
  a.take::<K>()
}
const fn dot<const N: u32>(a: [u32; N], b: [u32; N]) -> u32 {
  let mut t = 0
  for (x, y) in a.zip(b) {
    t += x * y
  }
  for (i, x) in a.enumerate() {
    t += i * x
  }
  t
}
const H: [u32; 2] = head::<4, 2>(A)
const assert H == [1, 2] && dot(A, A) == 50

out: u32
total: u32
fn main() {
  out += E[1].1 + H[1] + M[0]
  out += A.zip(A)[2].1 + A.take::<2>().sum() + b"ab".concat(b"c").len()
  total += dot(A, A) + (J[5] as u32) + A.chunks::<2>()[1][0]
}
// run: [0, 0] -> [33, 55]
"#;

const PRELUDE: &str = "edition \"2027\"\nconst A: [u32; 4] = [1, 2, 3, 4]\nconst N8: [u8; 4] = [250, 251, 252, 253]\n";

fn program(declarations: &str, body: &str) -> String {
    format!("{PRELUDE}{declarations}\nout: u32\nfn main() {{\n  {body}\n}}\n")
}

#[test]
fn const_array_combinators_every_tool_accepts_the_showcase() {
    let file = Temp::with("const-array-combinators.rc", SHOWCASE);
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
    assert_eq!(run.out.trim(), "[33, 55]");
    let named = recant(&["run", path, "--named"]);
    assert_eq!(named.code, Exit::Ok, "{named:?}");
    assert_eq!(named.out.trim(), "[33, 55]\nout = 33\ntotal = 55");
    let doc = recant(&["doc", path, "--json"]);
    for value in [
        r#""expr":"[10, 20, 30].enumerate()","value":"[(0, 10), (1, 20), (2, 30)]""#,
        r#""expr":"[1, 2].zip([true, false])","value":"[(1, true), (2, false)]""#,
        r#""expr":"N8.chunks::<2>()","value":"[[250, 251], [252, 253]]""#,
        r#""expr":"N8.concat([1, 2])","value":"[250, 251, 252, 253, 1, 2]""#,
        r#""expr":"A.windows::<2>()","value":"[[1, 2], [2, 3], [3, 4]]""#,
        r#""expr":"A.slice::<1, 2>()","value":"[2, 3]""#,
        r#""expr":"head::<4, 2>(A)","value":"[1, 2]""#,
    ] {
        assert!(doc.out.contains(value), "{value}: {doc:?}");
    }
}

#[test]
fn const_array_combinators_fold_in_runtime_positions() {
    for (body, expected) in [
        ("out += [1, 2].concat([3, 4]).sum()", "[10]"),
        ("out += b\"ab\".concat(b\"cd\").len()", "[4]"),
        ("out += A.slice::<1, 2>()[1] + A.take::<3>().last()", "[6]"),
        ("out += b\"hello\".slice::<1, 3>()[0]", "[101]"),
        (
            "out += A.chunks::<2>()[1][0] + A.windows::<3>().len()",
            "[5]",
        ),
        ("out += A.chunks::<2>().flatten().reverse()[0]", "[4]"),
        ("out += A.enumerate()[2].0 + A.zip(N8)[1].0", "[4]"),
        ("out += N8.concat([1, 2]).sum() as u32", "[241]"),
        ("out += [x + i for (i, x) in A.enumerate()].sum()", "[16]"),
        (
            "out += [a ^ b for (a, b) in A.zip([4, 3, 2, 1])].sum()",
            "[12]",
        ),
    ] {
        let file = Temp::with("const-array-combinators-runtime.rc", &program("", body));
        let path = file.path().to_str().unwrap();
        let run = recant(&["run", path]);
        assert_eq!(run.code, Exit::Ok, "{body}: {run:?}");
        assert_eq!(run.out.trim(), expected, "{body}");
    }
}

#[test]
fn const_array_combinators_report_invalid_const_diagnostics() {
    for (declaration, body, message) in [
        (
            "",
            "out += A.take::<9>()[0]",
            "`.take::<9>()` is out of bounds for length 4",
        ),
        (
            "",
            "out += A.chunks::<3>()[0][0]",
            "`.chunks::<3>()` requires a length divisible by 3, found 4",
        ),
        ("", "out += [out, 1].concat([2]).len()", "is not constant"),
        ("", "out += A.slice::<out, 1>()[0]", "is not constant"),
        (
            "const K = A.slice::<4294967295, 1>()",
            "out += 1",
            "`.slice::<4294967295, 1>()` is out of bounds for length 4",
        ),
        (
            "const K = A.slice::<1>()",
            "out += 1",
            "built-in method `.slice` expects 2 const argument(s), found 1",
        ),
        (
            "const K = A.flatten::<1>()",
            "out += 1",
            "built-in method `.flatten` takes no const arguments",
        ),
        (
            "const K = A.take::<0>()",
            "out += 1",
            "`.take()` would produce a zero-length array",
        ),
        (
            "const K = A.windows::<5>()",
            "out += 1",
            "`.windows::<5>()` is longer than the array length 4",
        ),
        (
            "const K = A.flatten()",
            "out += 1",
            "`.flatten()` requires a two-dimensional array receiver",
        ),
        (
            "const K = A.concat(b\"ab\")",
            "out += 1",
            "`.concat()` cannot mix an array with a byte string",
        ),
        (
            "const K = A.concat([true])",
            "out += 1",
            "`.concat()` requires arrays of the same element type",
        ),
        (
            "const K = A.zip([1, 2])",
            "out += 1",
            "cannot zip arrays of different lengths (4 vs 2)",
        ),
        (
            "const K = b\"\".enumerate()",
            "out += 1",
            "`.enumerate()` cannot take an empty byte string",
        ),
    ] {
        let file = Temp::with(
            "const-array-combinators-invalid.rc",
            &program(declaration, body),
        );
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_ne!(result.code, Exit::Ok, "{declaration}\n{body}: {result:?}");
        let text = format!("{}{}", result.out, result.err);
        assert!(text.contains("R-WF-017"), "{declaration}\n{body}: {text}");
        assert!(text.contains(message), "{declaration}\n{body}: {text}");
        assert!(!text.contains("panicked"), "{declaration}\n{body}: {text}");
    }
}
