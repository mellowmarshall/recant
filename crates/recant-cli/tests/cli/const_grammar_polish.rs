use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SHOWCASE: &str = r#"edition "2027"

struct Point { x: u32, y: u32 }
struct One { x: u32 }
struct Wrapper { ok: bool }
const x: u32 = 4
const EQ: bool = [1, 2] == [1, 2]
const NEQ: bool = (1, 2) != (1, 3)
const SAME: bool = Point { x: 1, y: 2 } == Point { x: 1, y: 2 }
const S: bool = Point { x: 1, y: 2 } == Point { x: 1, y: 2 } && [1] == [1]
const OR: bool = [1, 2] != [1, 2] || (1, 2) == (1, 2)
const A = [[1, 2] == [1, 2], (1, 2) != (1, 3)]
const R = Wrapper { ok: [1, 2] == [1, 2] }
const T = ([1, 2] == [1, 2], (3, 4) == (3, 4))
const P = One { x }
const SH: bool = One { x, } == One { x: 4 }
const PP = Point { x: 1, y: 2 }
const AA: [u32; 3] = [1, 2, 3]
const TT = (1, 2)
const E = Point { x: 1, y: 2 }.x
const F = [1, 2][0]
const H = b"hi"[0]
const B = b"hi"
const fn same(a: u32) -> bool {
  let k = [a, 2] == [1, 2]
  assert Point { x: a, y: 2 } == Point { x: 1, y: 2 }
  [1, 2] == [a, 2] && k
}
const fn pair() -> [u32; 2] {
  let bytes = b"hi"
  [bytes[0], 2]
}
const assert [1, 2] == [1, 2]
const assert (1, 2) != (1, 3), "tuples differ"
const assert Point { x: 1, y: 2 } == Point { x: 1, y: 2 }, "same point"
const assert EQ && NEQ && SAME && S && OR && A[0] && A[1] && R.ok && T.0 && T.1
const assert P.x == 4 && SH && PP.y == 2 && AA[2] == 3 && TT.1 == 2 && E == 1 && F == 1
const assert H == 104 && B[1] == 105 && same(1) && pair() == [104, 2]

out: u32
fn main() {
  out += H
  if EQ {
    out += 1
  }
  out += b"hi"[1]
}
// run: [0] -> [210]
"#;

const PRELUDE: &str =
    "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nstruct One { x: u32 }\nconst x: u32 = 4\n";

fn program(declarations: &str) -> String {
    format!("{PRELUDE}{declarations}\nout: u32\nfn main() {{\n  out += 1\n}}\n")
}

fn check(tag: &str, source: &str) -> crate::support::Ran {
    let file = Temp::with(tag, source);
    recant(&["check", file.path().to_str().unwrap()])
}

#[test]
fn const_grammar_polish_every_tool_accepts_the_showcase() {
    let file = Temp::with("const-grammar-polish.rc", SHOWCASE);
    let path = file.path().to_str().unwrap();
    for args in [
        vec!["check", path],
        vec!["test", path, "--engine", "both", "--opt"],
        vec!["fmt", "--check", path],
        vec!["doc", path, "--json"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let run = recant(&["run", path]);
    assert_eq!(run.code, Exit::Ok, "{run:?}");
    assert_eq!(run.out.trim(), "[210]");
    let doc = recant(&["doc", path, "--json"]);
    for value in [
        r#""expr":"[1, 2] == [1, 2]","value":"true""#,
        r#""expr":"(1, 2) != (1, 3)","value":"true""#,
        r#""expr":"Point { x: 1, y: 2 } == Point { x: 1, y: 2 }","value":"true""#,
        r#""expr":"[[1, 2] == [1, 2], (1, 2) != (1, 3)]","value":"[true, true]""#,
        r#""expr":"([1, 2] == [1, 2], (3, 4) == (3, 4))","value":"(true, true)""#,
        r#""expr":"b\"hi\"[0]","value":"104""#,
    ] {
        assert!(doc.out.contains(value), "{value}: {doc:?}");
    }
}

#[test]
fn const_grammar_polish_evaluates_each_comparison() {
    for (value, expected) in [
        ("[1, 2] == [1, 2]", "[1]"),
        ("[1, 2] != [1, 3]", "[1]"),
        ("[1, 2] == [1, 3]", "[0]"),
        ("(1, 2) == (1, 2)", "[1]"),
        ("(1, 2) != (1, 2)", "[0]"),
        ("Point { x: 1, y: 2 } == Point { x: 1, y: 2 }", "[1]"),
        ("Point { x: 1, y: 2 } == Point { x: 1, y: 3 }", "[0]"),
        ("One { x, } == One { x: 4 }", "[1]"),
        ("[1, 2] == [1, 2] && (1, 2) == (1, 3)", "[0]"),
        ("[1, 2] != [1, 2] || (1, 2) == (1, 2)", "[1]"),
    ] {
        let source = format!(
            "{PRELUDE}const K: bool = {value}\nout: u32\nfn main() {{\n  if K {{\n    out += 1\n  }}\n}}\n"
        );
        let file = Temp::with("const-grammar-polish-value.rc", &source);
        let run = recant(&["run", file.path().to_str().unwrap()]);
        assert_eq!(run.code, Exit::Ok, "{value}: {run:?}");
        assert_eq!(run.out.trim(), expected, "{value}");
    }
}

#[test]
fn const_grammar_polish_keeps_the_byte_string_index_on_one_line() {
    let split = program(
        "const fn one() -> [u32; 1] {\n  let bytes = b\"hi\"\n  [bytes.len()]\n}\nconst assert one() == [2] && b\"hi\" [1] == 105",
    );
    let result = check("const-grammar-polish-split.rc", &split);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    for (declarations, code, message) in [
        ("const B = b\"hi\"\n[0]", "R-SYN-001", "found `[`"),
        (
            "const fn two() -> [u32; 1] {\n  b\"hi\"\n  [0]\n}\nconst K = two()",
            "R-WF-017",
            "only the final expression can be an implicit return",
        ),
        (
            "const B: bool = One { x } == One { x }",
            "R-SYN-001",
            "found `==`",
        ),
    ] {
        let result = check("const-grammar-polish-bad.rc", &program(declarations));
        assert_ne!(result.code, Exit::Ok, "{declarations}: {result:?}");
        assert!(result.err.contains(code), "{declarations}: {result:?}");
        assert!(result.err.contains(message), "{declarations}: {result:?}");
    }
}

#[test]
fn const_grammar_polish_leaves_edition_2026_alone() {
    for (body, expected) in [
        ("x += b\"hi\"[0]", "[104]"),
        ("x += b\"hi\"\n    [1]", "[105]"),
    ] {
        let source = format!("x\nprocedure main\n  {body}\n");
        let file = Temp::with("const-grammar-polish-2026.rc", &source);
        let run = recant(&["run", file.path().to_str().unwrap()]);
        assert_eq!(run.code, Exit::Ok, "{body}: {run:?}");
        assert_eq!(run.out.trim(), expected, "{body}");
    }
    let result = check(
        "const-grammar-polish-2026-bad.rc",
        "const K = [1, 2] == [1, 2]\nx\nprocedure main\n  x += 1\n",
    );
    assert_ne!(result.code, Exit::Ok, "{result:?}");
    assert!(result.err.contains("R-SYN-001"), "{result:?}");
}
