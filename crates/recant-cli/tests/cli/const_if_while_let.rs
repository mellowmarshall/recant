use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SHOWCASE: &str = r#"edition "2027"

enum Phase { Idle, Busy }
enum Option { None, Some(u32) }
enum Packet { Empty, Data { len: u32, tag: u32 }, Pair(u32, u32) }
enum Step { Done, Next(u32) }
enum Solo { Only(u32) }
const P: Packet = Packet::Data { len: 7, tag: 2 }
const K: u32 = if let Step::Next(v) = step(5) {
  v * 10
} else {
  0
}
const L: u32 = if let Packet::Data { len, .. } = P {
  len
} else if let Packet::Pair(a, b) = P {
  a + b
} else {
  0
}
const M: Option = if let 1..=3 = K {
  Option::None
} else {
  Option::Some(K)
}
const assert K == 40 && L == 7 && M == Option::Some(40)
const assert if let Option::Some(v) = M {
  v == 40
} else {
  false
}
const assert sum_down(5) == 10 && unwrap(Option::Some(4)) == 5 && unwrap(Option::None) == 0
const assert phase(Phase::Idle) == 1 && phase(Phase::Busy) == 0 && solo(Solo::Only(9)) == 9
const assert chain(Packet::Empty, 3) == 3 && chain(Packet::Pair(2, 5), 0) == 7 && chain(P, 0) == 9
const assert bucket(2) == 10 && bucket(3) == 20 && bucket(9) == 30 && drain(20) == 84
const assert Option::Some(3).or_zero() == 3 && evens(9) == 20 && first_big(6) == 4
const assert sum_down(0) == 0 && drain(3) == 0 && drain(2) == 100 && rest(P) == 1 && rest(Packet::Empty) == 0
x: u32
y: u32
const fn step(n: u32) -> Step {
  if n == 0 {
    Step::Done
  } else {
    Step::Next(n - 1)
  }
}
const fn sum_down(start: u32) -> u32 {
  let mut cur = start
  let mut acc: u32 = 0
  while let Step::Next(next) = step(cur) {
    acc += next
    cur = next
  }
  acc
}
const fn unwrap(opt: Option) -> u32 {
  if let Option::Some(v) = opt {
    v + 1
  } else {
    0
  }
}
const fn phase(p: Phase) -> u32 {
  let mut out: u32 = 0
  if let Phase::Idle = p {
    out = 1
  }
  out
}
const fn solo(s: Solo) -> u32 {
  if let Solo::Only(v) = s {
    return v
  }
  0
}
const fn chain(p: Packet, bias: u32) -> u32 {
  if bias > 2 {
    bias
  } else if let Packet::Data { len, tag } = p {
    len + tag
  } else if let Packet::Pair(a, b) = p {
    a + b
  } else {
    bias
  }
}
const fn bucket(n: u32) -> u32 {
  if let 1 | 2 = n {
    return 10
  } else if n == 3 {
    return 20
  } else {
    return 30
  }
}
const fn drain(start: u32) -> u32 {
  let mut n = start
  let mut acc: u32 = 0
  while let 4..=20 = n {
    n -= 1
    if n % 2 == 0 {
      continue
    }
    if n < 8 {
      break
    }
    acc += n
  }
  while let 1 | 2 = n {
    acc += 100
    n += 2
  }
  acc
}
const fn evens(start: u32) -> u32 {
  let mut cur = start
  let mut acc: u32 = 0
  while let Step::Next(v) = step(cur) {
    cur = v
    if v % 2 == 1 {
      continue
    }
    acc += v
  }
  acc
}
const fn first_big(start: u32) -> u32 {
  let mut cur = start
  while let Step::Next(v) = step(cur) {
    if v * v < 20 {
      return v
    }
    cur = v
  }
  0
}
const fn rest(p: Packet) -> u32 {
  let mut hits: u32 = 0
  if let Packet::Data { .. } = p {
    hits += 1
  }
  if let Packet::Pair(_, b) = p {
    hits += b
  }
  hits
}
impl Option {
  const fn or_zero(self) -> u32 {
    if let Self::Some(v) = self {
      v
    } else {
      0
    }
  }
}
fn main() {
  x += K + L
  y += sum_down(5) + drain(20)
}
// run: [0, 0] -> [47, 94]
"#;

const LIBRARY: &str = r#"edition "2027"
enum Step { Done, Next(u32) }
enum Packet { Empty, Data { len: u32, tag: u32 } }
const next: u32 = 1000
const len: u32 = 2000
const BASE: Packet = Packet::Data { len: 6, tag: 1 }
const fn step(n: u32) -> Step {
  if n == 0 {
    Step::Done
  } else {
    Step::Next(n - 1)
  }
}
const fn sum_down(start: u32) -> u32 {
  let mut cur = start
  let mut acc: u32 = 0
  while let Step::Next(next) = step(cur) {
    acc += next
    cur = next
  }
  acc + next
}
const fn size(p: Packet) -> u32 {
  if let Packet::Data { len, .. } = p {
    len
  } else {
    len
  }
}
const fn pick(p: Packet) -> u32 {
  match p {
    Packet::Data { len, .. } => len,
    _ => len,
  }
}
const BASE_LEN: u32 = if let Packet::Data { len, .. } = BASE { len } else { len }
"#;

const HEADER: &str = "edition \"2027\"\nenum Phase { Idle, Busy }\nenum Option { None, Some(u32) }\nenum Packet { Empty, Data { len: u32, tag: u32 }, Pair(u32, u32) }\n";

fn check(body: &str) -> crate::support::Ran {
    let file = Temp::with(
        "const-if-while-let-case.rc",
        &format!("{HEADER}{body}\nx: u32\nfn main() {{ x += 1 }}\n"),
    );
    recant(&["check", file.path().to_str().unwrap()])
}

#[test]
fn const_if_while_let_showcase_engines_and_tools() {
    let file = Temp::with("const-if-while-let.rc", SHOWCASE);
    let path = file.path().to_str().unwrap();
    let check = recant(&["check", path]);
    assert_eq!(check.code, Exit::Ok, "{check:?}");
    let run = recant(&["run", path]);
    assert_eq!(run.code, Exit::Ok, "{run:?}");
    assert!(run.out.contains("[47, 94]"), "{run:?}");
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
                    "`if let Step::Next(v) = step(5) { v * 10 } else { 0 }` → `40`",
                    "`Option::Some(40)`",
                ] {
                    assert!(result.out.contains(text), "{text}: {result:?}");
                }
            }
            "mir" => {
                assert!(result.out.contains("+= (40 + 7)"), "{result:?}");
                for name in ["sum_down", "Step::", "while", "let"] {
                    assert!(!result.out.contains(name), "{name}: {result:?}");
                }
            }
            _ => {}
        }
    }
}

#[test]
fn const_if_while_let_imported_module_keeps_payload_bindings_local() {
    let library = Temp::with("const-if-while-let-lib.rc", LIBRARY);
    let name = library.path().file_name().unwrap().to_str().unwrap();
    let source = Temp::with(
        "const-if-while-let-import.rc",
        &format!(
            "edition \"2027\"\nimport \"{name}\" as lib\nconst A: u32 = lib::sum_down(5) + lib::size(lib::BASE) + lib::size(lib::Packet::Empty)\nconst B: u32 = if let lib::Step::Next(v) = lib::step(4) {{ v }} else {{ 0 }}\nconst assert A == 3016 && B == 3 && lib::BASE_LEN == 6\nconst assert lib::pick(lib::BASE) == 6 && lib::pick(lib::Packet::Empty) == 2000\nx: u32\nfn main() {{\n  x += A + B\n}}\n// run: [0] -> [3019]\n"
        ),
    );
    let path = source.path().to_str().unwrap();
    for args in [
        vec!["check", path],
        vec!["test", path, "--opt"],
        vec!["test", path, "--engine", "both"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let run = recant(&["run", path]);
    assert!(run.out.contains("[3019]"), "{run:?}");
}

#[test]
fn const_if_while_let_accepts_scoped_and_irrefutable_forms() {
    for body in [
        "const fn f(o: Option) -> u32 { if let Option::Some(v) = o { v } else { let v = 2; v } }\nconst assert f(Option::None) == 2 && f(Option::Some(5)) == 5",
        "const fn f(o: Option) -> u32 { let mut t: u32 = 0; if let Option::Some(v) = o { t += v }; if let Option::Some(v) = o { t += v }; while let Option::Some(v) = o { t += v; break }; t }\nconst assert f(Option::Some(4)) == 12 && f(Option::None) == 0",
        "enum Solo { Only(u32) }\nconst fn f(s: Solo) -> u32 { if let Solo::Only(v) = s { v } else { 0 } }\nconst assert f(Solo::Only(9)) == 9",
        "const fn f(n: u32) -> u32 { if let 0..=0xFFFF_FFFF = n { 1 } else { 0 } }\nconst assert f(7) == 1",
        "const fn f(o: Option) -> u32 { while let Option::Some(v) = o { return v }; if let Option::Some(v) = o { v } else { 7 } }\nconst assert f(Option::None) == 7 && f(Option::Some(2)) == 2",
        "const fn f(p: Packet) -> u32 { if let Packet::Data { .. } = p { 1 } else if let Packet::Pair(_, b) = p { b } else { 0 } }\nconst assert f(Packet::Data { len: 1, tag: 2 }) == 1 && f(Packet::Pair(3, 4)) == 4 && f(Packet::Empty) == 0",
        "const fn f(o: Option, a: u32) -> u32 { let r = if let Option::Some(v) = o { v } else { 3 }; r + a }\nconst assert f(Option::Some(1), 1) == 2 && f(Option::None, 1) == 4",
        "const A: Phase = if let Option::Some(v) = Option::Some(1) { Phase::Busy } else { Phase::Idle }\nconst assert A == Phase::Busy",
    ] {
        let result = check(body);
        assert_eq!(result.code, Exit::Ok, "{body}: {result:?}");
    }
}

#[test]
fn const_if_while_let_reject_invalid_patterns_scopes_and_types() {
    for (body, code, message) in [
        (
            "const fn f(o: Option) -> u32 { if let Option::Nope(v) = o { v } else { 0 } }",
            "R-WF-017",
            "unknown variant `Nope`",
        ),
        (
            "const fn f(o: Option) -> u32 { if let Option::Some(a, b) = o { a } else { 0 } }",
            "R-WF-017",
            "the pattern has 2",
        ),
        (
            "const fn f(o: Option) -> u32 { if let Option::Some = o { 1 } else { 0 } }",
            "R-WF-017",
            "has a payload",
        ),
        (
            "const fn f(p: Packet) -> u32 { if let Packet::Data { len, zz } = p { len } else { 0 } }",
            "R-WF-017",
            "unknown variant field `zz`",
        ),
        (
            "const fn f(p: Packet) -> u32 { while let Packet::Data { len } = p { break }; 0 }",
            "R-WF-017",
            "use `..` to discard",
        ),
        (
            "const fn f(o: Option, v: u32) -> u32 { if let Option::Some(v) = o { v } else { 0 } }",
            "R-WF-017",
            "shadow",
        ),
        (
            "const fn f(o: Option, v: u32) -> u32 { while let Option::Some(v) = o { break }; 0 }",
            "R-WF-017",
            "shadow",
        ),
        (
            "const fn f(o: Option) -> u32 { if let Option::Some(v) = o { let v = 2; v } else { 0 } }",
            "R-WF-017",
            "shadow",
        ),
        (
            "const fn f(p: Packet) -> u32 { if let Packet::Pair(a, a) = p { a } else { 0 } }",
            "R-WF-017",
            "duplicate payload binding `a`",
        ),
        (
            "const fn f(p: Packet) -> u32 { while let Packet::Pair(a, a) = p { break }; 0 }",
            "R-WF-017",
            "duplicate",
        ),
        (
            "const fn f(o: Option) -> u32 { if let Option::Some(self) = o { 1 } else { 0 } }",
            "R-WF-017",
            "payload binding `self`",
        ),
        (
            "const fn f(o: Option) -> u32 { if let Option::Some(m) = o { 1 } else { 0 } }",
            "R-SYN-001",
            "syntax",
        ),
        (
            "const fn f(o: Option) -> u32 { if let Option::Some(v) = o { v } else { v } }",
            "R-WF-017",
            "`v` is not a constant or local",
        ),
        (
            "const fn f(o: Option) -> u32 { if let Option::Some(v) = o { return v }; v }",
            "R-WF-017",
            "`v` is not a constant or local",
        ),
        (
            "const fn f(o: Option) -> u32 { while let Option::Some(v) = o { break }; v }",
            "R-WF-017",
            "`v` is not a constant or local",
        ),
        (
            "const fn f(o: Option, a: u32, b: u64) -> u32 { let r = if let Option::Some(v) = o { a } else { b }; 1 }",
            "R-WF-017",
            "value branch type mismatch",
        ),
        (
            "const A: u32 = if let Option::Some(v) = Option::Some(1) { v }",
            "R-SYN-001",
            "expected \"else\"",
        ),
        (
            "const fn f(o: Option) -> u32 { let x = if let Option::Some(v) = o { v }; x }",
            "R-SYN-001",
            "expected \"else\"",
        ),
        (
            "const fn f(o: Option) -> u32 { if let Option::Some(v) = o { return 1 } }",
            "R-WF-017",
            "may reach its end without returning",
        ),
        (
            "const fn f(n: u32) -> u32 { if let Option::Some(v) = n { v } else { 0 } }",
            "R-WF-017",
            "requires an enum scrutinee",
        ),
        (
            "const fn f(o: Option) -> u32 { if let 1..=3 = o { 1 } else { 0 } }",
            "R-WF-017",
            "requires variant patterns",
        ),
        (
            "const fn f(o: Option) -> u32 { while let 1 | 2 = o { break }; 0 }",
            "R-WF-017",
            "requires variant patterns",
        ),
        (
            "const fn f(o: Option) -> u32 { if let Phase::Idle = o { 1 } else { 0 } }",
            "R-WF-017",
            "not a variant of the matched enum",
        ),
        (
            "const fn f(o: Option) -> u32 { if let Option::Some(v) | Option::None = o { 1 } else { 0 } }",
            "R-WF-017",
            "OR-pattern cannot bind",
        ),
        (
            "const fn f(n: u32) -> u32 { if let 5..=3 = n { 1 } else { 0 } }",
            "R-WF-017",
            "empty or inverted",
        ),
        (
            "const fn f(o: Option) -> u32 { if let _ = o { 1 } else { 0 } }",
            "R-WF-017",
            "always matches",
        ),
        (
            "const fn f(o: Option) -> u32 { while let _ = o { break }; 0 }",
            "R-WF-017",
            "always matches",
        ),
        (
            "const fn f(o: Option) -> u32 { let mut n: u32 = 0; while let Option::Some(v) = o { n += v }; n }\nconst A: u32 = f(Option::Some(1))",
            "R-WF-017",
            "MAX_CONST_STEPS (100000) exceeded",
        ),
        (
            "const fn f(n: u32) -> u32 { let mut k = n; while let 0..=0xFFFF_FFFF = k { k = 1 }; k }\nconst A: u32 = f(1)",
            "R-WF-017",
            "MAX_CONST_STEPS (100000) exceeded",
        ),
    ] {
        let result = check(body);
        assert_eq!(result.code, Exit::Diagnostics, "{body}: {result:?}");
        let text = format!("{}{}", result.out, result.err);
        assert!(text.contains(code), "{body}: {result:?}");
        assert!(text.contains(message), "{body}: {result:?}");
    }
}
