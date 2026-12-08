use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SHOWCASE: &str = r#"edition "2027"

enum Option { None, Some(u32) }
enum Pair { Neither, Both(u32, u32) }
enum Op { Nop, Add { a: u32, b: u32 } }
enum Color { Red, Green, Blue }
struct Point { x: u32, y: u32 }
const ORIGIN: Point = Point { x: 0, y: 0 }
const FLAG: bool = true
const A: u32 = match Option::Some(12) {
  Option::Some(v) if v > 10 => v + 1,
  Option::Some(v) if v > 0 => v,
  Option::Some(_) => 0,
  Option::None => 99,
}
const B: u32 = match 6 {
  0..=10 if A % 2 == 0 => 1,
  0..=10 => 2,
  _ if FLAG => 3,
  _ => 4,
}
const TOP: u32 = match 300 {
  0..=255 => 0,
  _ if FLAG && A > 12 => A,
  _ => 1,
}
const assert A == 13 && B == 2 && TOP == 13
const assert hue(Color::Blue, true) == 1 && hue(Color::Blue, false) == 3 && hue(Color::Green, true) == 4
const assert match Option::Some(3) {
  Option::Some(v) if v > 5 => false,
  Option::Some(v) if v == 3 => true,
  _ => false,
}
const assert same(Pair::Both(3, 3)) == 3 && same(Pair::Both(3, 4)) == 0 && same(Pair::Neither) == 1
const assert op(Op::Add { a: 4, b: 2 }) == 4 && op(Op::Add { a: 1, b: 2 }) == 3 && op(Op::Nop) == 0
const assert class(4) == 1 && class(5) == 2 && class(300) == 3 && class(301) == 4
const assert bits(3) == 1 && bits(7) == 2 && at(ORIGIN) == 1 && at(Point { x: 1, y: 0 }) == 0
const assert small::<4>(3) == 3 && small::<4>(9) == 4 && count(6) == 3 && fact(5) == 2
const assert Option::Some(8).big() && !Option::Some(2).big() && nested(Option::Some(5), 2) == 7
x: u32
y: u32
const fn hue(c: Color, flag: bool) -> u32 {
  match c {
    Color::Red | Color::Blue if flag => 1,
    Color::Red => 2,
    Color::Blue => 3,
    Color::Green => 4,
  }
}
const fn same(p: Pair) -> u32 {
  match p {
    Pair::Both(a, b) if a == b => a,
    Pair::Both(_, _) => 0,
    Pair::Neither => 1,
  }
}
const fn op(o: Op) -> u32 {
  match o {
    Op::Add { a, b } if a + b > 5 => {
      return a
    },
    Op::Add { a, b } => {
      return a + b
    },
    _ => {
      return 0
    },
  }
}
const fn class(x: u32) -> u32 {
  match x {
    0..=255 if x % 2 == 0 => {
      return 1
    },
    0..=255 => {
      return 2
    },
    300 | 302 if x == 300 => {
      return 3
    },
    _ if x > 1000 => {
      return 5
    },
    _ => {
      return 4
    },
  }
}
const fn bits(v: u32) -> u32 {
  match v {
    _ if v.count_ones() == 2 => 1,
    _ => 2,
  }
}
const fn at(p: Point) -> u32 {
  match 0 {
    0 if p == ORIGIN => 1,
    _ => 0,
  }
}
const fn small<const N: u32>(v: u32) -> u32 {
  match v {
    0..=100 if v < N => v,
    _ => N,
  }
}
const fn count(n: u32) -> u32 {
  let mut i: u32 = 0
  let mut hits: u32 = 0
  while i < n {
    match i {
      _ if i % 2 == 0 => {
        hits += 1
      },
      _ => {},
    }
    i += 1
  }
  hits
}
const fn fact(n: u32) -> u32 {
  match n {
    0 | 1 => 1,
    _ if fact(n - 1) > 0 => 2,
    _ => 3,
  }
}
const fn nested(o: Option, k: u32) -> u32 {
  match o {
    Option::Some(v) if match k {
      2 if v > 4 => true,
      _ => false,
    } => v + k,
    _ => 0,
  }
}
impl Option {
  const fn big(self) -> bool {
    match self {
      Self::Some(v) if v > 4 => true,
      _ => false,
    }
  }
}
fn main() {
  x += A + B
  y += TOP + class(4)
}
// run: [0, 0] -> [15, 14]
"#;

const LIBRARY: &str = r#"edition "2027"

enum Option { None, Some(u32) }
const LIMIT: u32 = 7
const v: u32 = 1000
const fn pred(n: u32) -> bool {
  n > 3
}
const fn pick(o: Option) -> u32 {
  match o {
    Option::Some(v) if v == LIMIT => 1,
    Option::Some(v) if pred(v) => v,
    Option::Some(_) => 2,
    Option::None => v,
  }
}
"#;

const HEADER: &str = "edition \"2027\"\nenum Phase { Idle, Busy }\nenum Option { None, Some(u32) }\nenum Packet { Empty, Data { len: u32, tag: u32 }, Pair(u32, u32) }\nstruct Point { x: u32, y: u32 }\n";

fn check(body: &str) -> crate::support::Ran {
    let file = Temp::with(
        "const-match-guards-case.rc",
        &format!("{HEADER}{body}\nx: u32\nfn main() {{ x += 1 }}\n"),
    );
    recant(&["check", file.path().to_str().unwrap()])
}

#[test]
fn const_match_guards_showcase_engines_and_tools() {
    let file = Temp::with("const-match-guards.rc", SHOWCASE);
    let path = file.path().to_str().unwrap();
    let check = recant(&["check", path]);
    assert_eq!(check.code, Exit::Ok, "{check:?}");
    let run = recant(&["run", path]);
    assert_eq!(run.code, Exit::Ok, "{run:?}");
    assert!(run.out.contains("[15, 14]"), "{run:?}");
    for args in [
        vec!["test", path, "--opt"],
        vec!["test", path, "--engine", "both"],
        vec!["fmt", "--check", path],
        vec!["lint", path, "--json"],
        vec!["doc", path],
        vec!["mir", path],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
        match args[0] {
            "doc" => {
                for text in [
                    "Option::Some(v) if v > 10 => v + 1,",
                    "0..=10 if A % 2 == 0 => 1,",
                    "_ if FLAG => 3,",
                    "→ `13`",
                ] {
                    assert!(result.out.contains(text), "{text}: {result:?}");
                }
            }
            "mir" => {
                assert!(result.out.contains("+= (13 + 2)"), "{result:?}");
                for name in ["class", "Option::", "match", " if "] {
                    assert!(!result.out.contains(name), "{name}: {result:?}");
                }
            }
            _ => {}
        }
    }
}

#[test]
fn const_match_guards_imported_module_alias_in_pattern_and_guard() {
    let library = Temp::with("const-match-guards-lib.rc", LIBRARY);
    let name = library.path().file_name().unwrap().to_str().unwrap();
    let source = Temp::with(
        "const-match-guards-import.rc",
        &format!(
            "edition \"2027\"\n\nimport \"{name}\" as lib\n\nenum Option {{ None, Some(u32) }}\nconst C: u32 = match lib::Option::Some(7) {{\n  lib::Option::Some(v) if v == lib::LIMIT => 70,\n  lib::Option::Some(v) if lib::pred(v) => v,\n  _ => 0,\n}}\nconst fn near(o: Option) -> u32 {{\n  match o {{\n    Option::Some(lib) if lib > 3 => lib,\n    Option::Some(v) if lib::pred(v + 3) => lib::LIMIT,\n    Option::Some(_) => 2,\n    Option::None => 0,\n  }}\n}}\nconst assert C == 70 && near(Option::Some(5)) == 5 && near(Option::Some(1)) == 7 && near(Option::Some(0)) == 2\nconst assert lib::pick(lib::Option::Some(7)) == 1 && lib::pick(lib::Option::Some(5)) == 5\nconst assert lib::pick(lib::Option::Some(2)) == 2 && lib::pick(lib::Option::None) == 1000\nx: u32\nfn main() {{\n  x += C + lib::pick(lib::Option::Some(9))\n}}\n// run: [0] -> [79]\n"
        ),
    );
    let path = source.path().to_str().unwrap();
    for args in [
        vec!["check", path],
        vec!["test", path, "--opt"],
        vec!["test", path, "--engine", "both"],
        vec!["fmt", "--check", path],
        vec!["lint", path, "--json"],
        vec!["doc", path],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let run = recant(&["run", path]);
    assert!(run.out.contains("[79]"), "{run:?}");
}

#[test]
fn const_match_guards_accept_repeated_patterns_and_fallthrough() {
    for body in [
        "const fn f(o: Option) -> u32 { match o { Option::Some(v) if v > 10 => 2, Option::Some(v) if v > 0 => 1, Option::Some(v) => v, Option::None => 9 } }\nconst assert f(Option::Some(11)) == 2 && f(Option::Some(4)) == 1 && f(Option::Some(0)) == 0 && f(Option::None) == 9",
        "const fn f(p: Phase, flag: bool) -> u32 { match p { Phase::Idle | Phase::Busy if flag => 1, Phase::Idle => 2, Phase::Busy => 3 } }\nconst assert f(Phase::Busy, true) == 1 && f(Phase::Busy, false) == 3 && f(Phase::Idle, false) == 2",
        "const fn f(o: Option, flag: bool) -> u32 { match o { _ if flag => 1, _ if !flag && false => 2, Option::None => 0, Option::Some(_) => 3 } }\nconst assert f(Option::None, false) == 0 && f(Option::None, true) == 1 && f(Option::Some(1), false) == 3",
        "const fn f(x: u32) -> u32 { match x { 0..=10 if x % 2 == 0 => 1, 0..=10 => 2, _ => 3 } }\nconst assert f(4) == 1 && f(5) == 2 && f(11) == 3",
        "const fn f(x: u32) -> u32 { match x { 5 if x > 9 => 1, 1 | 2 if x == 2 => 2, 0..=5 if x == 5 => 3, _ if x == 1 => 4, _ => 5 } }\nconst assert f(5) == 3 && f(2) == 2 && f(1) == 4 && f(0) == 5",
        "const fn f(o: Option) -> u32 { match o { Option::Some(v) if v > 3 => { return v }, Option::Some(_) => { return 2 }, Option::None => { return 1 } } }\nconst assert f(Option::Some(1)) == 2 && f(Option::Some(4)) == 4",
        "const fn f(o: Option) -> u32 { let mut t: u32 = 0; match o { Option::Some(v) if v > 3 => { t += v }, _ => {} }; match o { Option::Some(v) if v > 1 => { t += v }, _ => {} }; t }\nconst assert f(Option::Some(5)) == 10 && f(Option::Some(2)) == 2 && f(Option::None) == 0",
        "const fn f(o: Option) -> u32 { if let Option::Some(v) = o { match v { 0..=9 if v > 4 => 1, _ => 2 } } else { 0 } }\nconst assert f(Option::Some(5)) == 1 && f(Option::Some(3)) == 2 && f(Option::None) == 0",
        "const fn f(p: Packet) -> u32 { match p { Packet::Data { len, .. } if len > 4 => len, Packet::Pair(a, b) if a == b => a, _ => 0 } }\nconst assert f(Packet::Data { len: 5, tag: 1 }) == 5 && f(Packet::Data { len: 1, tag: 1 }) == 0 && f(Packet::Pair(2, 2)) == 2 && f(Packet::Pair(2, 3)) == 0",
        "const fn f(o: Option) -> u32 { match o { Option::Some(v) if v > 3 => 1, _ => { let v = 7; v } } }\nconst assert f(Option::Some(1)) == 7",
        "const A: Phase = match Option::Some(1) { Option::Some(v) if v == 1 => Phase::Busy, _ => Phase::Idle }\nconst assert A == Phase::Busy",
    ] {
        let result = check(body);
        assert_eq!(result.code, Exit::Ok, "{body}: {result:?}");
    }
}

#[test]
fn const_match_guards_reject_unsound_coverage_types_and_scopes() {
    for (body, code, message) in [
        (
            "const fn f(o: Option, flag: bool) -> u32 { match o { Option::Some(v) if v > 0 => v, Option::None if flag => 0 } }",
            "R-WF-017",
            "match is missing variants None, Some",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some(v) if v > 3 => { return v }, Option::None => { return 1 } } }",
            "R-WF-017",
            "match is missing variants Some",
        ),
        (
            "const fn f(o: Option, flag: bool) -> u32 { match o { Option::Some(v) => v, _ if flag => 0 } }",
            "R-WF-017",
            "match is missing variants None",
        ),
        (
            "const A: u32 = match Option::Some(3) { Option::Some(v) if v > 5 => v, Option::None => 0 }",
            "R-WF-017",
            "match is missing variants Some",
        ),
        (
            "const fn f(n: u32) -> u32 { match n { 0..=10 if n > 2 => 1, _ if n > 20 => 2 } }",
            "R-WF-017",
            "match is not exhaustive",
        ),
        (
            "const A: u32 = match 3 { 0..=0xFFFF_FFFF if FLAG => 1 }\nconst FLAG: bool = true",
            "R-WF-017",
            "match is not exhaustive",
        ),
        (
            "const fn f(o: Option, flag: bool) -> u32 { match o { _ => 1, Option::None if flag => 0 } }",
            "R-WF-017",
            "arm after wildcard is unreachable",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some(v) => v, Option::Some(v) if v > 1 => 0, Option::None => 1 } }",
            "R-WF-017",
            "variant `Some` is already matched",
        ),
        (
            "const fn f(p: Phase, flag: bool) -> u32 { match p { Phase::Idle | Phase::Idle if flag => 1, _ => 0 } }",
            "R-WF-017",
            "variant `Idle` is already matched",
        ),
        (
            "const fn f(n: u32) -> u32 { match n { _ => 1, 5 if n > 2 => 1 } }",
            "R-WF-017",
            "arm after wildcard is unreachable",
        ),
        (
            "const fn f(n: u32) -> u32 { match n { 0..=10 => 1, 5 if n > 2 => 1, _ => 2 } }",
            "R-WF-017",
            "match patterns overlap",
        ),
        (
            "const fn f(n: u32) -> u32 { match n { 1 | 1 if n > 2 => 1, _ => 0 } }",
            "R-WF-017",
            "match patterns overlap",
        ),
        (
            "const fn f(n: u32, p: Point) -> u32 { match n { 1 if p => 1, _ => 0 } }",
            "R-WF-017",
            "condition requires bool or word",
        ),
        (
            "const fn f(n: u32, o: Option) -> u32 { match n { 1 if o => 1, _ => 0 } }",
            "R-WF-017",
            "condition requires bool or word",
        ),
        (
            "const fn f(o: Option, a: [u32; 2]) -> u32 { match o { Option::Some(v) if a => v, _ => 0 } }",
            "R-WF-017",
            "condition requires bool or word",
        ),
        (
            "const fn f(n: u64) -> u32 { match 1 { 1 if n + 1 => 1, _ => 0 } }",
            "R-WF-017",
            "condition requires bool or word",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some(v) if v > 3 => v, _ => v } }",
            "R-WF-017",
            "`v` is not a constant or local",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some(v) if v > 3 => v, _ if v > 1 => 0, _ => 1 } }",
            "R-WF-017",
            "`v` is not a constant or local",
        ),
        (
            "const A: u32 = match Option::Some(3) { Option::Some(v) if v > 5 => v, Option::Some(w) if v > 1 => w, _ => 0 }",
            "R-WF-017",
            "`v` is not a constant or local",
        ),
        (
            "const fn f(o: Option) -> u32 { let t = match o { Option::Some(v) if v > 3 => v, _ => 1 }; t + v }",
            "R-WF-017",
            "`v` is not a constant or local",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some(v) if 10 / v > 3 => v, _ => 1 } }\nconst A: u32 = f(Option::Some(0))",
            "R-WF-017",
            "division or remainder by zero",
        ),
        (
            "const fn spin(n: u32) -> bool { let mut i: u32 = n; while true { i += 1 }; true }\nconst fn f(n: u32) -> u32 { match n { _ if spin(n) => 1, _ => 0 } }\nconst A: u32 = f(1)",
            "R-WF-017",
            "MAX_CONST_STEPS (100000) exceeded",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some(v) | Option::None if true => 1, _ => 0 } }",
            "R-WF-017",
            "OR-pattern cannot bind",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some(v) if => v, _ => 0 } }",
            "R-SYN-001",
            "syntax",
        ),
        (
            "o: Option\nfn g() { match o { Option::Some(v) if v > 0 => { x += v } Option::None => { x += 1 } } }",
            "R-SYN-001",
            "found `if`",
        ),
        (
            "n: u32\nfn g() { match n { 1 if x > 0 => { x += 1 } _ => { x += 2 } } }",
            "R-SYN-001",
            "found `if`",
        ),
    ] {
        let result = check(body);
        assert_eq!(result.code, Exit::Diagnostics, "{body}: {result:?}");
        let text = format!("{}{}", result.out, result.err);
        assert!(text.contains(code), "{body}: {result:?}");
        assert!(text.contains(message), "{body}: {result:?}");
    }
}
