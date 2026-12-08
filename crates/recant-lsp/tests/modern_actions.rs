#![doc = "Edition 2027 const match, if let, struct literal and let annotation code actions over stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object, string};
use support::*;

const URI: &str = "file:///modern-actions/main.rc";
const LIB_URI: &str = "file:///modern-actions/lib.rc";
const ARMS: &str = "Add missing match arms";
const WILDCARD: &str = "Add wildcard match arm";
const TO_MATCH: &str = "Convert if let to match";
const TO_IF_LET: &str = "Convert match to if let";
const FILL: &str = "Fill missing struct fields";
const ANNOTATE: &str = "Add explicit type annotation";

const SHAPE: &str = "edition \"2027\"\nenum Shape { Nil, Dot(u32), Wide { w: u32, h: u32 } }\nx: u32\nfn main() { x += 1 }\n";
const LIB: &str = "edition \"2027\"\nenum Option { None, Some(u32), Pair { a: u32, b: u32 } }\nstruct Inner { k: u8, on: bool }\nstruct Point { x: u32, y: u32, i: Inner, o: Option }\n";
const TYPES: &str = "edition \"2027\"\nenum Mode { Busy(u32), Idle, Off }\nstruct Point { x: u32, y: u32 }\ntype Small = u8\ntype Pt = Point\nstruct Box { at: Point, ok: bool, xs: [u8; 3], pr: (u32, bool), n: i64, md: Mode, s: Small, g: [[u16; 2]; 2], q: Pt, w: [Point; 2] }\nx: u32\nfn main() { x += 1 }\n";

const CONVERT: &str = r#"edition "2027"
enum Opt { None, Some(u32) }
enum State { Idle, Val(u32) }
const fn a(o: Opt) -> u32 {
  if let Opt::Some(v) = o { v + 1 } else { 0 }
}
const fn b(o: Opt) -> u32 {
  let mut t: u32 = 0
  if let Opt::Some(w) = o {
    t += w
  }
  if let Opt::None = o {
    t += 1
  } else {
    t += 2
  }
  t
}
const K: u32 = if let Opt::Some(k) = Opt::Some(3) { k * 10 } else { 0 }
const J: u32 = match Opt::Some(3) { Opt::Some(j) => j * 10, _ => 0 }
s: State
out: u32
fn main() {
  if let State::Val(p) = s { out += p }
  if let State::Val(q) = s { out += q } else { out += 1 }
  out += K + J + a(Opt::None) + b(Opt::None)
}
"#;

const REFUSED: &str = r#"edition "2027"
enum Opt { None, Some(u32) }
enum Tri { A, B, C }
const fn b(o: Opt, r: Tri) -> u32 {
  let mut t: u32 = 0
  if let Opt::None = o { t += 1 } else if t > 3 { t += 2 }
  match o { Opt::Some(g) if g > 1 => { t += g }, _ => {} }
  match o { Opt::Some(e) => { t += e }, Opt::None => {} }
  match r { Tri::A => { t += 1 }, Tri::B => { t += 2 }, _ => {} }
  match o { // note
    Opt::Some(n) => { t += n }, _ => {} }
  if let Opt::Some(c) = o { t += c } else // dropped
  { t += 1 }
  if let Opt::Some(d) = o { // kept
    t += d
  }
  match o { _ => { t += 4 } }
  t
}
x: u32
fn main() { x += b(Opt::None, Tri::A) }
"#;

const LETS: &str = r#"edition "2027"
struct Point { x: u32, y: u32 }
const fn two() -> (u32, bool) { (1, true) }
const fn arr() -> [u32; 3] { [1, 2, 3] }
const fn f(n: u32) -> u32 {
  let a = n + 1
  let mut b = a as u64
  let p = Point { x: 1, y: 2 }
  let t = (1, true)
  let xs = [1, 2, 3]
  let (c, d) = t
  let e: u32 = 4
  let g = true
  let h = n < 3
  let i = 7
  let j = two()
  let k = arr()
  let l = p
  let m2 = b
  let v = arr()[0]
  let _ = n
  b += 1
  a + (b as u32) + p.x + c + xs[0] + e + i + k[0] + l.x + (m2 as u32)
}
x: u32
fn main() { x += f(1) }
"#;

fn open(c: &mut Client, uri: &str, text: &str) -> Json {
    c.open(uri, text);
    c.result("textDocument/documentSymbol", doc(uri));
    c.diagnostics[uri].clone()
}

fn actions(c: &mut Client, text: &str, range: (usize, usize), only: Option<&str>) -> Json {
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(text, range.0)),
            ("end", position(text, range.1)),
        ]),
    );
    let mut context = object([("diagnostics", Json::Array(vec![]))]);
    if let Some(only) = only {
        put(&mut context, "only", Json::Array(vec![string(only)]));
    }
    put(&mut params, "context", context);
    c.result("textDocument/codeAction", params)
}

fn pick(actions: &Json, title: &str) -> Option<Json> {
    actions
        .array()
        .unwrap()
        .iter()
        .find(|action| field(action, "title").str() == Some(title))
        .cloned()
}

fn applied(c: &mut Client, text: &str, action: &Json, kind: &str) -> String {
    assert_eq!(field(action, "kind").str(), Some(kind));
    let next = apply(text, field(field(field(action, "edit"), "changes"), URI));
    assert_ne!(next, text);
    assert_eq!(open(c, URI, &next), Json::Array(vec![]), "{next}");
    next
}

fn fixed(c: &mut Client, text: &str, title: &str) -> String {
    assert_ne!(open(c, URI, text), Json::Array(vec![]), "{text}");
    let offered = actions(c, text, (0, text.len()), Some("quickfix"));
    let action = pick(&offered, title).unwrap_or_else(|| panic!("{title}: {text}\n{offered:?}"));
    applied(c, text, &action, "quickfix")
}

fn rewritten(c: &mut Client, text: &str, needle: &str, title: &str) -> String {
    assert_eq!(open(c, URI, text), Json::Array(vec![]), "{text}");
    let at = text
        .find(needle)
        .unwrap_or_else(|| panic!("{needle}: {text}"));
    let offered = actions(c, text, (at, at), Some("refactor.rewrite"));
    let action = pick(&offered, title).unwrap_or_else(|| panic!("{needle}: {offered:?}"));
    applied(c, text, &action, "refactor.rewrite")
}

fn refused(c: &mut Client, text: &str, needle: &str, only: Option<&str>, title: &str) {
    let at = text
        .find(needle)
        .unwrap_or_else(|| panic!("{needle}: {text}"));
    let offered = actions(c, text, (at, at), only);
    assert!(pick(&offered, title).is_none(), "{needle}: {offered:?}");
}

fn shape(body: &str) -> String {
    SHAPE.replace("x: u32\n", &format!("{body}x: u32\n"))
}

#[test]
fn const_match_enum_arms_are_added_for_every_variant_form() {
    let mut c = Client::start();
    c.initialize();
    for (body, arms) in [
        (
            "const fn area(s: Shape) -> u32 {\n  match s {\n    Shape::Nil => { return 0 }\n  }\n  1\n}\n",
            "    Shape::Nil => { return 0 },\n    Shape::Dot(_) => {},\n    Shape::Wide { .. } => {},\n  }",
        ),
        (
            "const fn area(s: Shape) -> u32 {\n  match s {\n    Shape::Nil => 0,\n    Shape::Dot(v) if v > 3 => v\n  }\n}\n",
            "    Shape::Dot(v) if v > 3 => v,\n    Shape::Dot(_) => 0,\n    Shape::Wide { .. } => 0,\n  }",
        ),
        (
            "const fn area(s: Shape) -> u32 {\n  match s { Shape::Nil => { return 0 }, }\n}\n",
            "match s { Shape::Nil => { return 0 }, Shape::Dot(_) => { return 0 }, Shape::Wide { .. } => { return 0 }, }",
        ),
        (
            "const fn wide(s: Shape) -> bool {\n  let k: bool = match s { Shape::Wide { .. } => true };\n  k\n}\n",
            "match s { Shape::Wide { .. } => true, Shape::Nil => false, Shape::Dot(_) => false }",
        ),
        (
            "const K: u32 = match Shape::Dot(4) {\n  Shape::Dot(v) => v,\n}\n",
            "  Shape::Dot(v) => v,\n  Shape::Nil => 0,\n  Shape::Wide { .. } => 0,\n}",
        ),
        (
            "const fn same(s: Shape) -> Shape {\n  match s {}\n}\n",
            "match s { Shape::Nil => { return Shape::Nil }, Shape::Dot(_) => { return Shape::Nil }, Shape::Wide { .. } => { return Shape::Nil } }",
        ),
        (
            "const fn same(s: Shape) -> Shape {\n  match s { _ if true => Shape::Nil }\n}\n",
            "_ if true => Shape::Nil, Shape::Nil => Shape::Nil, Shape::Dot(_) => Shape::Nil, Shape::Wide { .. } => Shape::Nil }",
        ),
    ] {
        let text = shape(body);
        let next = fixed(&mut c, &text, ARMS);
        assert!(next.contains(arms), "{next}");
        recant_syntax::parse_checked(&next).unwrap();
    }
    c.close();
}

#[test]
fn const_match_arms_keep_the_import_qualifier() {
    let mut c = Client::start();
    c.initialize();
    c.open(LIB_URI, LIB);
    for (body, arms) in [
        (
            "match o { lib::Option::Some(v) => v }",
            "match o { lib::Option::Some(v) => v, lib::Option::None => 0, lib::Option::Pair { .. } => 0 }",
        ),
        (
            "match o { _ if o == lib::Option::None => 1 }",
            "=> 1, lib::Option::None => 0, lib::Option::Some(_) => 0, lib::Option::Pair { .. } => 0 }",
        ),
    ] {
        let text = format!(
            "edition \"2027\"\nimport \"lib.rc\" as lib\nconst fn get(o: lib::Option) -> u32 {{ {body} }}\nx: u32\nfn main() {{ x += get(lib::Option::Some(2)) }}\n"
        );
        let next = fixed(&mut c, &text, ARMS);
        assert!(next.contains(arms), "{next}");
    }
    c.close();
}

#[test]
fn scalar_const_match_gets_a_wildcard_arm() {
    let mut c = Client::start();
    c.initialize();
    for (body, arm) in [
        (
            "const fn pick(n: u32) -> u32 {\n  match n {\n    0 => 1,\n    _ if n > 4 => 2 // keep\n  }\n}\n",
            "    _ if n > 4 => 2, // keep\n    _ => 0,\n  }",
        ),
        (
            "const fn side(n: u8) -> u32 {\n  let mut t: u32 = 0\n  match n {\n    0 => { t += 1 }\n  }\n  t\n}\n",
            "    0 => { t += 1 },\n    _ => {},\n  }",
        ),
        (
            "const J: u32 = match 3 { 1 => 2 }\n",
            "match 3 { 1 => 2, _ => 0 }",
        ),
        (
            "const fn odd(n: u8) -> bool {\n  match n & 1 {\n    1 => true,\n  }\n}\n",
            "    1 => true,\n    _ => false,\n  }",
        ),
    ] {
        let text = shape(body);
        let next = fixed(&mut c, &text, WILDCARD);
        assert!(next.contains(arm), "{next}");
        recant_syntax::parse_checked(&next).unwrap();
    }
    let runtime = "edition \"2027\"\nx: u32\nfn main() { match x & 3 { 0 => {} } }\n";
    assert!(fixed(&mut c, runtime, WILDCARD).contains("_ => {}"));
    c.close();
}

#[test]
fn if_let_and_match_convert_both_ways() {
    let mut c = Client::start();
    c.initialize();
    for (from, to) in [
        (
            "if let Opt::Some(v) = o { v + 1 } else { 0 }",
            "match o { Opt::Some(v) => { v + 1 }, _ => { 0 } }",
        ),
        (
            "if let Opt::Some(w) = o {\n    t += w\n  }",
            "match o {\n    Opt::Some(w) => {\n      t += w\n    },\n    _ => {},\n  }",
        ),
        (
            "if let Opt::None = o {\n    t += 1\n  } else {\n    t += 2\n  }",
            "match o {\n    Opt::None => {\n      t += 1\n    },\n    _ => {\n      t += 2\n    },\n  }",
        ),
        (
            "if let Opt::Some(k) = Opt::Some(3) { k * 10 } else { 0 }",
            "match Opt::Some(3) { Opt::Some(k) => { k * 10 }, _ => { 0 } }",
        ),
        (
            "if let State::Val(p) = s { out += p }",
            "match s { State::Val(p) => { out += p }, _ => {} }",
        ),
        (
            "if let State::Val(q) = s { out += q } else { out += 1 }",
            "match s { State::Val(q) => { out += q }, _ => { out += 1 } }",
        ),
    ] {
        let next = rewritten(&mut c, CONVERT, from, TO_MATCH);
        assert_eq!(next, CONVERT.replacen(from, to, 1));
        recant_syntax::parse_checked(&next).unwrap();
        refused(&mut c, &next, to, None, TO_MATCH);
        let back = rewritten(&mut c, &next, to, TO_IF_LET);
        assert_eq!(back, CONVERT, "{from}");
    }
    let from = "match Opt::Some(3) { Opt::Some(j) => j * 10, _ => 0 }";
    let to = "if let Opt::Some(j) = Opt::Some(3) { j * 10 } else { 0 }";
    let next = rewritten(&mut c, CONVERT, from, TO_IF_LET);
    assert_eq!(next, CONVERT.replacen(from, to, 1));
    rewritten(&mut c, &next, to, TO_MATCH);
    c.close();
}

#[test]
fn conversions_respect_guards_chains_comments_and_filters() {
    let mut c = Client::start();
    c.initialize();
    assert_eq!(open(&mut c, URI, REFUSED), Json::Array(vec![]));
    for (needle, title) in [
        ("if let Opt::None", TO_MATCH),
        ("match o { Opt::Some(g)", TO_IF_LET),
        ("match o { Opt::Some(e)", TO_IF_LET),
        ("match r {", TO_IF_LET),
        ("match o { // note", TO_IF_LET),
        ("if let Opt::Some(c)", TO_MATCH),
        ("match o { _ =>", TO_IF_LET),
    ] {
        refused(&mut c, REFUSED, needle, None, title);
    }
    let kept = rewritten(&mut c, REFUSED, "if let Opt::Some(d)", TO_MATCH);
    assert!(
        kept.contains(
            "match o {\n    Opt::Some(d) => { // kept\n      t += d\n    },\n    _ => {},\n  }"
        ),
        "{kept}"
    );
    assert_eq!(open(&mut c, URI, CONVERT), Json::Array(vec![]));
    let needle = "if let Opt::Some(w)";
    refused(&mut c, CONVERT, needle, Some("quickfix"), TO_MATCH);
    refused(&mut c, CONVERT, needle, Some("refactor.extract"), TO_MATCH);
    refused(&mut c, CONVERT, "t += w", None, TO_MATCH);
    refused(&mut c, CONVERT, "const fn b", None, TO_MATCH);
    let at = CONVERT.find(needle).unwrap();
    let end = CONVERT.find("  if let Opt::None").unwrap();
    for range in [(at, end), (at + 3, at + 3)] {
        let offered = actions(&mut c, CONVERT, range, Some("refactor"));
        assert!(pick(&offered, TO_MATCH).is_some(), "{offered:?}");
    }
    let legacy = "enum State { Idle, Val(u32) }\nenum State s\nprocedure main match s { State::Val(v) => { skip }, _ => { skip } }\n";
    assert_eq!(open(&mut c, URI, legacy), Json::Array(vec![]));
    refused(&mut c, legacy, "match s", None, TO_IF_LET);
    c.close();
}

#[test]
fn missing_struct_fields_are_filled_with_typed_defaults() {
    let mut c = Client::start();
    c.initialize();
    let point = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nstruct Line { a: Point, b: Point }\nx: u32\nfn main() { x += 1 }\n";
    for (body, filled) in [
        ("const P: Point = Point {}\n", "Point { x: 0, y: 0 }\n"),
        (
            "const P: Point = Point { x: 1 }\n",
            "Point { x: 1, y: 0 }\n",
        ),
        (
            "const P: Point = Point { y: 1, }\n",
            "Point { y: 1, x: 0, }\n",
        ),
        (
            "const P: Point = Point {\n  x: 1\n}\n",
            "Point {\n  x: 1,\n  y: 0,\n}\n",
        ),
        (
            "const P: Point = Point {\n}\n",
            "Point {\n  x: 0,\n  y: 0,\n}\n",
        ),
        (
            "const fn mk(n: u32) -> Point { Point { y: n } }\n",
            "{ Point { y: n, x: 0 } }\n",
        ),
        (
            "const L: Line = Line { a: Point { x: 4 }, b: Point { x: 1, y: 2 } }\n",
            "Line { a: Point { x: 4, y: 0 }, b: Point { x: 1, y: 2 } }\n",
        ),
        (
            "const L: Line = Line { b: Point { x: 1, y: 2 } }\n",
            "Line { b: Point { x: 1, y: 2 }, a: Point { x: 0, y: 0 } }\n",
        ),
    ] {
        let text = point.replace("x: u32\nfn", &format!("{body}x: u32\nfn"));
        let next = fixed(&mut c, &text, FILL);
        assert!(next.contains(filled), "{next}");
        recant_syntax::parse_checked(&next).unwrap();
    }
    let text = TYPES.replace("x: u32\nfn", "const B: Box = Box { ok: true, }\nx: u32\nfn");
    let next = fixed(&mut c, &text, FILL);
    assert!(
        next.contains(
            "Box { ok: true, at: Point { x: 0, y: 0 }, xs: [0; 3], pr: (0, false), n: 0, md: Mode::Idle, s: 0, g: [[0; 2]; 2], q: Point { x: 0, y: 0 }, w: [Point { x: 0, y: 0 }; 2], }"
        ),
        "{next}"
    );
    recant_syntax::parse_checked(&next).unwrap();
    c.open(LIB_URI, LIB);
    let text = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst P: lib::Point = lib::Point { x: 1 }\nx: u32\nfn main() { x += P.x }\n";
    let next = fixed(&mut c, text, FILL);
    assert!(
        next.contains(
            "lib::Point { x: 1, y: 0, i: lib::Inner { k: 0, on: false }, o: lib::Option::None }"
        ),
        "{next}"
    );
    c.close();
}

#[test]
fn untyped_const_fn_lets_get_explicit_annotations() {
    let mut c = Client::start();
    c.initialize();
    for (from, to) in [
        ("a = n + 1", "a: u32 = n + 1"),
        ("b = a as u64", "b: u64 = a as u64"),
        ("p = Point", "p: Point = Point"),
        ("t = (1, true)", "t: (u32, bool) = (1, true)"),
        ("xs = [1, 2, 3]", "xs: [u32; 3] = [1, 2, 3]"),
        ("g = true", "g: bool = true"),
        ("h = n < 3", "h: bool = n < 3"),
        ("i = 7", "i: u32 = 7"),
        ("j = two()", "j: (u32, bool) = two()"),
        ("k = arr()", "k: [u32; 3] = arr()"),
        ("l = p", "l: Point = p"),
        ("m2 = b", "m2: u64 = b"),
        ("v = arr()[0]", "v: u32 = arr()[0]"),
    ] {
        let next = rewritten(&mut c, LETS, from, ANNOTATE);
        assert_eq!(next, LETS.replacen(from, to, 1));
        recant_syntax::parse_checked(&next).unwrap();
        refused(&mut c, &next, to, None, ANNOTATE);
    }
    assert_eq!(open(&mut c, URI, LETS), Json::Array(vec![]));
    for needle in ["e: u32 = 4", "c, d) = t", "d) = t", "_ = n", "n + 1"] {
        refused(&mut c, LETS, needle, None, ANNOTATE);
    }
    refused(&mut c, LETS, "a = n + 1", Some("quickfix"), ANNOTATE);
    let enum_let = "edition \"2027\"\nenum Opt { None, Some(u32) }\nconst fn pick(x: u32) -> u32 {\n  let opt = Opt::None\n  let sm = Opt::Some(x)\n  let tag = Opt::None\n  let a: u32 = if opt == Opt::None { 0 } else { 1 }\n  a + match sm { Opt::None => 0, Opt::Some(v) => v } + tag\n}\nx: u32\nfn main() { x += pick(3) }\n";
    let next = rewritten(&mut c, enum_let, "opt = Opt::None", ANNOTATE);
    assert!(next.contains("let opt: Opt = Opt::None"), "{next}");
    recant_syntax::parse_checked(&next).unwrap();
    let next = rewritten(&mut c, enum_let, "sm = Opt::Some(x)", ANNOTATE);
    assert!(next.contains("let sm: Opt = Opt::Some(x)"), "{next}");
    recant_syntax::parse_checked(&next).unwrap();
    refused(&mut c, enum_let, "tag = Opt::None", None, ANNOTATE);
    c.open(LIB_URI, LIB);
    let imported = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst fn pick() -> u32 {\n  let opt = lib::Option::None\n  if opt == lib::Option::None { 0 } else { 1 }\n}\nx: u32\nfn main() { x += pick() }\n";
    let next = rewritten(&mut c, imported, "opt = lib::Option::None", ANNOTATE);
    assert!(
        next.contains("let opt: lib::Option = lib::Option::None"),
        "{next}"
    );
    c.close();
}
