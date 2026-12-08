use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SHOWCASE: &str = r#"edition "2027"

struct Point { x: u32, y: u32 }
const A: u32 = 5
const B: u32 = 3
const FLAG: bool = true
const X: u32 = [1, 2, 3].sum()
const R: [u32; 3] = [1, 2, 3].reverse()
const T: u32 = (1, 2).0
const N: u32 = Point { x: 3, y: 4 }.norm()
const ARR: [u32; 3] = [1, 2, 3]
const P: Point = Point { x: 1, y: 2 }
const Q: Point = Point { x: 1, y: 2 }.bump()
const U = 16.ilog2()
const LEN: [u32; 2.pow(3)] = [7; 8]
const HALF: [u32; (1 + 3).ilog2()] = [1, 2]
const assert (A + B).count_ones() == 1
const assert (A - B).abs_diff(7) == 5
const assert (-3 as i8).pow(3) == -27
const assert (-5 as i32).abs() == 5
const assert (-5 as i32).signum() == -1
const assert (1 as u64 << 63).ilog2() == 63
const assert 0x100000000.ilog2() == 32
const assert (if FLAG {
  [1, 2]
} else {
  [3, 4]
}).reverse() == [2, 1]
const assert (match A {
  5 => (1, 2),
  _ => (3, 4)
}).1 == 2
const assert ((1, 2)).0 == 1
const assert [1, 2, 3].reverse() == [3, 2, 1]
const assert [1, 2, 3].sum() == 6
const assert [1, 2, 3].first() == 1
const assert [1, 2, 3][1] == 2
const assert [i * 2 for i in 0..4].sum() == 12
const assert [[1, 2], [3, 4]][1].sum() == 7
const assert [[1, 2], [3, 4]].reverse()[0] == [3, 4]
const assert [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }][1].bump().x == 4
const assert b"hello".starts_with(b"he")
const assert b"abc".reverse() == b"cba"
const assert b"abc".len() == 3
const assert b"abc".first() == 97
const assert b"abc".reverse()[0] == 99
const assert b"abc"[0] == 97
const assert b"abc"[0].count_ones() == 3
const assert 16.ilog2() == 4
const assert 255.count_ones() == 8
const assert 10.min(4) == 4
const assert 2.pow(10) == 1024
const assert 255.count_ones() as u8 == 8
const assert -(16.ilog2() as i32) == -4
const assert -10.min(4) == -4
const assert ~0.max(1) == 0xfffffffe
const assert Point { x: 3, y: 4 }.norm() == 25
const assert (Point { x: 3, y: 4 }).norm() == 25
const assert Point { x: 3, y: 4 }.x == 3
const assert Point { x: 1, y: 2 }.bump().x == 2
const assert (1, true).0 == 1
const assert (10, 20).1 == 20
const assert [1, 2, 3].reverse().first().ilog2() == 1
const assert (A + B).abs_diff(B).count_ones() == 2
const assert Point { x: 1, y: 2 }.translate(3, 4).x == 4
const assert X == 6 && R == [3, 2, 1] && T == 1 && N == 25 && U == 4
const assert P.x == 1 && Q.x == 2 && len(LEN) == 8 && HALF[1] == 2
const fn f(a: u32, flag: bool) -> u32 {
  let s = [a, 2, 3].sum()
  let mut t = (a + 1).count_ones()
  if (a, flag).1 {
    t += 16.ilog2()
  }
  for v in [1, 2].reverse() {
    t += v
  }
  for v in [1, 2].rev() {
    t += v
  }
  for i in 0..2 {
    t += i
  }
  while t < [4, 4, 4].sum() {
    t += 1
  }
  assert b"abc".len() == 3
  match (a, 1).0 {
    0 => 0,
    _ => s + t + [i for i in 0..=3].sum()
  }
}
const fn tail(a: u32) -> [u32; 1] {
  let pair = [a, 6]
  [pair[1]]
}
const assert f(1, true) == 6 + 12 + 6
const assert tail(5) == [6]

out: u32
impl Point {
  const fn norm(self) -> u32 {
    self.x * self.x + self.y * self.y
  }
  const fn translate(self, dx: u32, dy: u32) -> Point {
    Point { x: self.x + dx, y: self.y + dy }
  }
  const fn bump(mut self) -> Point {
    self.x += 1
    self
  }
}

fn main() {
  out += [1, 2, 3].sum()
  out += 16.ilog2()
  out += (10 + 6).ilog2()
  out += b"abc".len()
  out += Point { x: 3, y: 4 }.norm()
  out += (1, 2).1
  out += [1, 2, 3][2]
  out += b"abc".reverse()[0]
  out += LEN[2.pow(2)] + f(1, true)
}
// run: [0] -> [177]
"#;

const PRELUDE: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nconst A: u32 = 5\n";
const TAIL: &str =
    "impl Point {\n  const fn norm(self) -> u32 { self.x * self.x + self.y * self.y }\n}\n";

fn program(declarations: &str, body: &str) -> String {
    format!("{PRELUDE}{declarations}\nout: u32\n{TAIL}fn main() {{\n  {body}\n}}\n")
}

fn check(tag: &str, source: &str) -> crate::support::Ran {
    let file = Temp::with(tag, source);
    recant(&["check", file.path().to_str().unwrap()])
}

#[test]
fn const_postfix_receivers_every_tool_accepts_the_showcase() {
    let file = Temp::with("const-postfix-receivers.rc", SHOWCASE);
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
    assert_eq!(run.out.trim(), "[177]");
    let doc = recant(&["doc", path, "--json"]);
    for value in [
        r#""expr":"[1, 2, 3].sum()","value":"6""#,
        r#""expr":"[1, 2, 3].reverse()","value":"[3, 2, 1]""#,
        r#""expr":"(1, 2).0","value":"1""#,
        r#""expr":"Point { x: 3, y: 4 }.norm()","value":"25""#,
        r#""expr":"16.ilog2()","value":"4""#,
    ] {
        assert!(doc.out.contains(value), "{value}: {doc:?}");
    }
}

#[test]
fn const_postfix_receivers_fold_in_runtime_positions() {
    for (body, expected) in [
        ("out += [1, 2, 3].sum()", "[6]"),
        ("out += 16.ilog2()", "[4]"),
        ("out += (10 + 6).ilog2()", "[4]"),
        ("out += b\"abc\".len()", "[3]"),
        ("out += b\"abc\".reverse()[0]", "[99]"),
        ("out += [1, 2, 3][1]", "[2]"),
        ("out += (1, 2).1", "[2]"),
        ("out += Point { x: 3, y: 4 }.norm()", "[25]"),
        ("out += (Point { x: 3, y: 4 }).x", "[3]"),
        ("out += (A + 3).count_ones() + [A, 1].first()", "[6]"),
        ("out += -2.pow(2) + 8", "[4]"),
        ("out += 255.count_ones() as u8 as u32", "[8]"),
    ] {
        let file = Temp::with("const-postfix-runtime.rc", &program("", body));
        let path = file.path().to_str().unwrap();
        let run = recant(&["run", path]);
        assert_eq!(run.code, Exit::Ok, "{body}: {run:?}");
        assert_eq!(run.out.trim(), expected, "{body}");
    }
    let scoped = program(
        "",
        "local t: u32 = [1, 2, 3].sum() {\n    out += t\n  } delocal t = (2, 6).1\n  match (3 + 4).min(9) {\n    7 => { out += 1 },\n    _ => { out += 2 }\n  }\n  for i in 0..10 { out += 1 }\n  for i in 0..=10 { out += 1 }",
    );
    let result = check("const-postfix-scoped.rc", &scoped);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

#[test]
fn const_postfix_receivers_imports_rewrite_receivers_and_arguments() {
    let library = Temp::with(
        "const-postfix-lib.rc",
        "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nconst A: u32 = 5\nconst B: u32 = 3\nconst fn twice(v: u32) -> u32 { v * 2 }\nimpl Point {\n  const fn sum(self) -> u32 { self.x + self.y }\n  const fn bump(mut self) -> Point {\n    self.x += 1\n    self\n  }\n}\n",
    );
    let name = library.path().file_name().unwrap().to_str().unwrap();
    let source = format!(
        "edition \"2027\"\nimport \"{name}\" as lib\nconst S = lib::Point {{ x: 1, y: 2 }}.sum()\nconst assert (lib::A + lib::B).count_ones() == 1\nconst assert lib::Point {{ x: 1, y: 2 }}.bump().x == 2\nconst assert [lib::A, lib::B].sum().min(lib::twice(lib::B)) == 6\nconst assert (lib::Point {{ x: lib::A, y: 2 }}).sum().pow(lib::twice(1)) == 49\nout: u32\nfn main() {{\n  out += S + lib::Point {{ x: 1, y: 2 }}.bump().x + (lib::A + lib::B).count_ones() + [lib::A].first()\n}}\n// run: [0] -> [11]\n"
    );
    let file = Temp::with("const-postfix-import.rc", &source);
    let path = file.path().to_str().unwrap();
    for args in [vec!["check", path], vec!["test", path, "--opt"]] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let run = recant(&["run", path]);
    assert_eq!(run.out.trim(), "[11]", "{run:?}");
}

#[test]
fn const_postfix_receivers_reject_invalid_receivers() {
    for (declaration, body, message) in [
        ("", "out += (out + 1).count_ones()", "is not constant"),
        ("", "out += (out, 1).0", "is not constant"),
        ("", "out += [out, 1].sum()", "is not constant"),
        ("", "out += [1, 2][5]", "index out of bounds"),
        (
            "",
            "out += b\"\".first()",
            "cannot take .first() of an empty byte string",
        ),
        (
            "",
            "out += (1 + 2).nope()",
            "unknown built-in const method `.nope`",
        ),
        ("", "out += (1, 2).7", "unknown constant field `7`"),
        (
            "",
            "out += 5.x",
            "field selection requires a constant record or tuple",
        ),
        (
            "",
            "out += (if true { 3 } else { 4 }).pow(2)",
            "require a compile-time context",
        ),
        ("const K = [1, 2][5]", "out += 1", "index out of bounds"),
        (
            "const K = b\"\".first()",
            "out += 1",
            "cannot take .first() of an empty byte string",
        ),
        (
            "const K = 0.ilog2()",
            "out += 1",
            "`.ilog2()` of zero is undefined",
        ),
        (
            "const K = (-1 as i32).ilog2()",
            "out += 1",
            "requires an unsigned u8, u16, u32, or u64",
        ),
        (
            "const K = Point { x: 1, y: 2 }.first()",
            "out += 1",
            "unknown const receiver method `Point::first`",
        ),
        (
            "const assert [1, 2].sum(1) == 3",
            "out += 1",
            "expects 0 argument(s), found 1",
        ),
        (
            "const fn bad(a: u32) -> u32 { [a, 2][2] }\nconst K = bad(1)",
            "out += 1",
            "index out of bounds",
        ),
    ] {
        let result = check("const-postfix-bad.rc", &program(declaration, body));
        assert_ne!(result.code, Exit::Ok, "{declaration} {body}: {result:?}");
        assert!(
            result.err.contains("R-WF-017"),
            "{declaration} {body}: {result:?}"
        );
        assert!(
            result.err.contains(message),
            "{declaration} {body}: {result:?}"
        );
    }
}

#[test]
fn const_postfix_receivers_leave_ranges_lines_and_edition_2026_alone() {
    let ranges = program(
        "const fn count() -> u32 {\n  let mut t = 0\n  for i in 0..10 { t += 1 }\n  for i in 0..=10 { t += 1 }\n  for v in [1, 2].rev() { t += v }\n  for v in [1, 2, 3, 4].step_by(2) { t += v }\n  t + [i for i in 0..4].len()\n}\nconst fn tail(a: u32) -> [u32; 1] {\n  let pair = [a, 6]\n  [pair[1]]\n}\nconst assert count() == 32 && tail(1) == [6]",
        "out += count()",
    );
    let file = Temp::with("const-postfix-ranges.rc", &ranges);
    let run = recant(&["run", file.path().to_str().unwrap()]);
    assert_eq!(run.code, Exit::Ok, "{run:?}");
    assert_eq!(run.out.trim(), "[32]");
    let legacy = "x\nprocedure main\n  x += 16\n";
    let result = check("const-postfix-2026.rc", legacy);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    for body in [
        "x += 16.ilog2()",
        "x += (1 + 2).count_ones()",
        "x += (x)[0]",
    ] {
        let source = format!("x\nprocedure main\n  {body}\n");
        let result = check("const-postfix-2026-bad.rc", &source);
        assert_ne!(result.code, Exit::Ok, "{body}: {result:?}");
        assert!(result.err.contains("R-SYN-001"), "{body}: {result:?}");
    }
}
