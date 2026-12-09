#![doc = "Const `bool` bindings and byte-string splits over stdio: copied `bool` lets hint and hover as `bool`, and `.split_at::<K>()`, `.split_first()` and `.split_last()` on a byte string of known length hint their exact `[u8; N]` shapes."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///lsp-v20/main.rc";

const SOURCE: &str = r#"edition "2027"
struct Hdr { magic: [u8; 4], ver: u8 }
const TEXT = b"abc"
const P: ([u8; 2], u32) = (b"hi", 1)
const G: [[u8; 2]; 2] = [b"ab", b"cd"]
const HD: Hdr = Hdr { magic: b"RECA", ver: 1 }
const WS: [u32; 3] = [1, 2, 3]
const H: u16 = 2
const W: u32 = 3
const T: i8 = -5
const I: i32 = 7
const fn split_pair() -> ([u8; 2], [u8; 2]) {
  b"abcd".split_at::<2>()
}
const fn tag(p: ([u8; 2], u32)) -> u8 {
  p.0[0]
}
const fn probe(a: u8, q: u64, s: i16, l: i64, flag: bool, grid: [[u8; 2]; 2], pair: (u16, i8)) -> u32 {
  a as u32
}
const R: u32 = probe(1, 4, 6, 8, true, [[1, 2], [3, 4]], (5, -3)) + tag(P) as u32
out: u32
fn main() { out += R }
"#;

const TAIL: &str = "  a as u32\n}";
fn probed(lets: &str) -> String {
    SOURCE.replacen(TAIL, &format!("{lets}{TAIL}"), 1)
}

fn labels(c: &mut Client, lets: &str, expr: &str) -> Vec<String> {
    let line = format!("  let probe = {expr}.");
    let text = probed(&format!("{lets}{line}\n"));
    let offset = text.find(&line).unwrap() + line.len();
    c.open(URI, &text);
    c.result("textDocument/completion", at(URI, &text, offset))
        .array()
        .unwrap()
        .iter()
        .map(|item| {
            item.get("label")
                .and_then(Json::str)
                .unwrap_or("")
                .to_owned()
        })
        .collect()
}

fn has(list: &[String], names: &[&str]) -> bool {
    names.iter().all(|n| list.iter().any(|l| l == n))
}

fn lacks(list: &[String], names: &[&str]) -> bool {
    names.iter().all(|n| !list.iter().any(|l| l == n))
}

fn hover(c: &mut Client, text: &str, name: &str) -> String {
    let offset = text.find(&format!(" {name} =")).unwrap() + 1;
    let result = c.result("textDocument/hover", at(URI, text, offset));
    let note = field(field(&result, "contents"), "value").str().unwrap();
    note.lines().next().unwrap().to_owned()
}

fn hints(c: &mut Client, text: &str) -> Vec<(usize, String)> {
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(text, 0)),
            ("end", position(text, text.len())),
        ]),
    );
    c.result("textDocument/inlayHint", params)
        .array()
        .unwrap()
        .iter()
        .map(|hint| {
            (
                byte(text, field(hint, "position")),
                field(hint, "label").str().unwrap().to_owned(),
            )
        })
        .filter(|(_, label)| label.starts_with(": "))
        .collect()
}

fn hinted(c: &mut Client, source: &str, expected: &[(&str, &str)]) {
    recant_syntax::parse_checked(source).unwrap_or_else(|e| panic!("{e:?}\n{source}"));
    c.open(URI, source);
    let got = hints(c, source);
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{source}");
    let named: Vec<(&str, &str)> = got
        .iter()
        .map(|(at, label)| (source[..*at].rsplit(' ').next().unwrap(), label.as_str()))
        .collect();
    assert_eq!(named, expected, "{source}");
    let mut annotated = source.to_owned();
    for (at, label) in got.iter().rev() {
        annotated.insert_str(*at, label);
    }
    recant_syntax::parse_checked(&annotated).unwrap_or_else(|e| panic!("{e:?}\n{annotated}"));
    c.open(URI, &annotated);
    assert!(hints(c, &annotated).is_empty(), "{annotated}");
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{annotated}");
}

fn evaluated(c: &mut Client, lets: &[(&str, &str)]) {
    let body: String = lets
        .iter()
        .map(|(statement, _)| format!("  {statement}\n"))
        .collect();
    let expected: Vec<(&str, &str)> = lets
        .iter()
        .filter(|(_, hint)| !hint.is_empty())
        .map(|(statement, hint)| (statement.split(' ').nth(1).unwrap(), *hint))
        .collect();
    hinted(c, &probed(&body), &expected);
}

const BOOLS: &str = "  let one = 1 as u8\n  let w = 2 as u8\n  let x = one < w\n  let zz = x\n  let r = 1 < 2 as u8\n  let seen = r\n  let b = !flag\n  let y = b\n  let hop = y\n";

const RUNTIME: &str = "edition \"2027\"\na: u32\nd: bool\nout: u32\nfn main() {\n  with {\n    let x = a\n    let on = d\n    let twice = x + a\n  } do {\n    out += twice\n  }\n  local copy = a { out += copy } delocal copy = a\n}\n";

const LEGACY: &str = "u32 out\nprocedure main\n local u32 y = 3 do\n  out += y\n delocal y = 3;\n with\n  let z = out\n do\n  skip\n end\n";

#[test]
fn copied_bool_lets_hint_bool() {
    let mut c = Client::start();
    c.initialize();
    evaluated(
        &mut c,
        &[
            ("let one = 1 as u8", ""),
            ("let w = 2 as u8", ""),
            ("let x = one < w", ": bool"),
            ("let zz = x", ": bool"),
            ("let r = 1 < 2 as u8", ": bool"),
            ("let seen = r", ": bool"),
            ("let b = !flag", ": bool"),
            ("let y = b", ": bool"),
            ("let hop = y", ": bool"),
            ("let far = hop", ": bool"),
            ("let p5 = !(1 < 2)", ": bool"),
            ("let p6 = p5", ": bool"),
            ("let wide = one as u32 < 5", ": bool"),
            ("let both = x && seen", ": bool"),
            ("let either = zz || !far", ": bool"),
            ("let lit = true", ""),
            ("let same = lit", ": bool"),
            ("let param = flag", ": bool"),
            ("let again = param", ": bool"),
            ("let k1 = (!flag) as u8", ""),
            ("let k2 = !(1 < 2) as u8", ""),
            ("let k3 = (one < w) as u8", ""),
            ("let k4 = k1", ": u8"),
            ("let t = (x, 1 as u8)", ": (bool, u8)"),
            ("let u = (zz, seen, y)", ": (bool, bool, bool)"),
            ("let arr = [x, true]", ": [bool; 2]"),
            ("let flags = [zz, seen, hop]", ": [bool; 3]"),
            ("let first = t.0", ": bool"),
            ("let chk: bool = zz", ""),
            ("let typed: (bool, u8) = (seen, w)", ""),
        ],
    );
    for name in ["zz", "seen", "y", "hop"] {
        let wrong = probed(&format!("{BOOLS}  let chk: u32 = {name}\n"));
        assert!(recant_syntax::parse_checked(&wrong).is_err(), "{name}");
        let right = probed(&format!("{BOOLS}  let chk: bool = {name}\n"));
        recant_syntax::parse_checked(&right).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    }
    c.close();
}

#[test]
fn copied_bool_lets_offer_no_integer_methods() {
    let mut c = Client::start();
    c.initialize();
    for name in ["x", "zz", "r", "seen", "b", "y", "hop"] {
        assert_eq!(labels(&mut c, BOOLS, name), [""; 0], "{name}");
    }
    let byte = labels(&mut c, BOOLS, "one");
    assert!(has(&byte, &["count_ones", "is_ascii"]), "{byte:?}");
    c.close();
}

#[test]
fn bool_lets_hover_as_bool_in_const_fn_only() {
    let mut c = Client::start();
    c.initialize();
    let text = probed(&format!(
        "{BOOLS}  let p5 = !(1 < 2)\n  let k1 = (!flag) as u8\n  let lit = true\n  let same = lit\n  let sum = one + w\n"
    ));
    recant_syntax::parse_checked(&text).unwrap_or_else(|e| panic!("{e:?}"));
    c.open(URI, &text);
    for name in ["x", "zz", "r", "seen", "b", "y", "hop", "p5", "lit", "same"] {
        assert_eq!(hover(&mut c, &text, name), "**variable · bool**", "{name}");
    }
    for name in ["one", "w", "k1", "sum"] {
        assert_eq!(hover(&mut c, &text, name), "**variable · u8**", "{name}");
    }
    let flag = text.find("flag: bool").unwrap();
    let note = c.result("textDocument/hover", at(URI, &text, flag));
    let note = field(field(&note, "contents"), "value").str().unwrap();
    assert!(note.starts_with("**variable · bool**"), "{note}");
    c.close();
}

#[test]
fn runtime_procedures_keep_their_word_types() {
    let mut c = Client::start();
    c.initialize();
    hinted(
        &mut c,
        RUNTIME,
        &[
            ("x", ": u32"),
            ("on", ": bool"),
            ("twice", ": u32"),
            ("copy", ": u32"),
        ],
    );
    c.open(URI, RUNTIME);
    for (name, detail) in [
        ("x", "u32"),
        ("on", "bool"),
        ("twice", "u32"),
        ("copy", "u32"),
    ] {
        assert_eq!(
            hover(&mut c, RUNTIME, name),
            format!("**variable · {detail}**"),
            "{name}"
        );
    }
    recant_syntax::parse_checked(LEGACY).unwrap_or_else(|e| panic!("{e:?}"));
    c.open(URI, LEGACY);
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    for (name, detail) in [("y", "u32"), ("z", "u32")] {
        assert_eq!(
            hover(&mut c, LEGACY, name),
            format!("**variable · {detail}**"),
            "{name}"
        );
    }
    c.close();
}

#[test]
fn byte_string_splits_hint_exact_shapes() {
    let mut c = Client::start();
    c.initialize();
    evaluated(
        &mut c,
        &[
            (
                "let cut = b\"abcd\".split_at::<2>()",
                ": ([u8; 2], [u8; 2])",
            ),
            ("let cut0 = cut.0", ": [u8; 2]"),
            ("let cut1 = cut.1", ": [u8; 2]"),
            (
                "let lead = b\"abcd\".split_at::<1>()",
                ": ([u8; 1], [u8; 3])",
            ),
            (
                "let trail = b\"abcd\".split_at::<3>()",
                ": ([u8; 3], [u8; 1])",
            ),
            ("let named = TEXT.split_at::<2>()", ": ([u8; 2], [u8; 1])"),
            ("let named1 = named.1", ": [u8; 1]"),
            ("let front = b\"abc\".split_first()", ": (u8, [u8; 2])"),
            ("let front0 = front.0", ": u8"),
            ("let front1 = front.1", ": [u8; 2]"),
            ("let back = b\"abc\".split_last()", ": ([u8; 2], u8)"),
            ("let back0 = back.0", ": [u8; 2]"),
            ("let back1 = back.1", ": u8"),
            ("let nf = TEXT.split_first()", ": (u8, [u8; 2])"),
            ("let nl = TEXT.split_last()", ": ([u8; 2], u8)"),
            (
                "let esc = b\"a\\x41\\n\\\\\\\"\".split_at::<2>()",
                ": ([u8; 2], [u8; 3])",
            ),
            ("let escf = b\"\\0\\t\\r\".split_first()", ": (u8, [u8; 2])"),
            ("let direct = b\"abcd\".split_at::<2>().1", ": [u8; 2]"),
            ("let rest = b\"abc\".split_first().1", ": [u8; 2]"),
            ("let z0 = b\"ab\".split_at::<0>()", ""),
            ("let z2 = b\"ab\".split_at::<2>()", ""),
            ("let z5 = TEXT.split_at::<3>()", ""),
            ("let z6 = TEXT.split_at::<0>()", ""),
            ("let z3 = b\"a\".split_first()", ""),
            ("let z4 = b\"a\".split_last()", ""),
            ("let mut live = b\"abcd\"", ""),
            ("let moved = live.split_at::<2>()", ""),
            (
                "let whole: ([u8; 2], [u8; 2]) = b\"abcd\".split_at::<2>()",
                "",
            ),
            ("let head: (u8, [u8; 2]) = b\"abc\".split_first()", ""),
            ("let tail: ([u8; 2], u8) = b\"abc\".split_last()", ""),
        ],
    );
    for statement in [
        "let bad = b\"\".split_first()",
        "let bad = b\"\".split_last()",
        "let bad = b\"ab\".split_at::<3>()",
        "let bad = TEXT.split_at::<9>()",
    ] {
        let text = probed(&format!("  {statement}\n"));
        assert!(recant_syntax::parse_checked(&text).is_err(), "{statement}");
        c.open(URI, &text);
        let got = hints(&mut c, &text);
        assert!(got.is_empty(), "{statement}: {got:?}");
    }
    c.close();
}

#[test]
fn byte_string_split_halves_offer_byte_array_methods() {
    let mut c = Client::start();
    c.initialize();
    let lets = "  let cut = b\"abcd\".split_at::<2>()\n  let front = b\"abc\".split_first()\n  let back = b\"abc\".split_last()\n";
    let bytes = labels(&mut c, lets, "cut.0");
    assert!(
        has(&bytes, &["len", "first", "is_ascii", "reverse"]),
        "{bytes:?}"
    );
    assert!(lacks(&bytes, &["count_ones"]), "{bytes:?}");
    for expr in ["cut.1", "front.1", "back.0"] {
        assert_eq!(labels(&mut c, lets, expr), bytes, "{expr}");
    }
    for expr in ["front.0", "back.1"] {
        let byte = labels(&mut c, lets, expr);
        assert!(has(&byte, &["count_ones", "is_ascii"]), "{expr}: {byte:?}");
        assert!(lacks(&byte, &["len"]), "{expr}: {byte:?}");
    }
    c.close();
}
