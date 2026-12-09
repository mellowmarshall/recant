#![doc = "Typed const fn receivers, turbofish signature help, composite inlay hints, and const refactors over stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///lsp-v9/main.rc";

const SOURCE: &str = r#"edition "2027"
const B = b"ab"
const fn f(u: u32, a: [u32; 4], g: [[u8; 2]; 2]) -> u32 {
  let arr: [u32; 3] = [3, 1, 2]
  let inf = [1, 2, 3]
  let bs = b"hi"
  let n = 16.ilog2()
  let x: u16 = 7
  let be = x.to_be_bytes()
  let s = a.sort()
  let r = a.sort().rotate_left(1)
  let rb = x.to_be_bytes().reverse()
  let fl = a.chunks::<2>().flatten().sum()
  let cl = b"ab".concat(b"cd").len()
  let mn = a.min() + u.min(1) + g.len()
  let sl = a.slice::<(1 + 1), 2>()
  arr[0] + inf[0] + (bs[0] as u32) + n + (be[0] as u32) + s[0] + r[0] + (rb[0] as u32) + fl + cl + mn + sl[0] + (B[0] as u32)
}
out: u32
fn main() { out += f(1, [4, 3, 2, 1], [[1, 2], [3, 4]]) }
"#;

const TAIL: &str = "  arr[0] + inf[0]";

fn labels(c: &mut Client, expr: &str) -> Vec<String> {
    let probe = format!("  let probe = {expr}.\n");
    let text = SOURCE.replacen(TAIL, &format!("{probe}{TAIL}"), 1);
    let offset = text.find(&probe).unwrap() + probe.len() - 1;
    c.open(URI, &text);
    let items = c.result("textDocument/completion", at(URI, &text, offset));
    items
        .array()
        .unwrap()
        .iter()
        .map(|item| field(item, "label").str().unwrap().to_owned())
        .collect()
}

fn has(list: &[String], names: &[&str]) -> bool {
    names.iter().all(|n| list.iter().any(|l| l == n))
}

fn lacks(list: &[String], names: &[&str]) -> bool {
    names.iter().all(|n| !list.iter().any(|l| l == n))
}

#[test]
fn typed_receivers_complete_through_params_lets_parens_and_chains() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut c = Client::start();
    c.initialize();
    let int = ["count_ones", "rotate_left", "to_le_bytes"];
    let array = ["len", "sort", "chunks", "product"];
    for expr in [
        "u",
        "n",
        "x",
        "(1 + 2)",
        "(-3 as i8)",
        "a.sum()",
        "b\"ab\".concat(b\"cd\").len()",
        "a.chunks::<2>().flatten().sum()",
    ] {
        let got = labels(&mut c, expr);
        assert!(has(&got, &int), "{expr}: {got:?}");
        assert!(lacks(&got, &["len", "sort"]), "{expr}: {got:?}");
    }
    assert!(has(&labels(&mut c, "(-3 as i8)"), &["abs", "signum"]));
    assert!(lacks(&labels(&mut c, "u"), &["abs"]));
    for expr in [
        "a",
        "g",
        "arr",
        "inf",
        "be",
        "s",
        "([1, 2])",
        "a.sort().rotate_left(1)",
        "x.to_be_bytes().reverse()",
        "a.chunks::<2>()",
        "a.chunks::<2>().flatten()",
    ] {
        let got = labels(&mut c, expr);
        assert!(has(&got, &array), "{expr}: {got:?}");
        assert!(
            lacks(&got, &["count_ones", "to_le_bytes"]),
            "{expr}: {got:?}"
        );
        let nested = matches!(expr, "g" | "a.chunks::<2>()");
        assert_eq!(has(&got, &["flatten"]), nested, "{expr}: {got:?}");
    }
    for expr in ["bs", "B", "b\"ab\"", "(b\"ab\")", "b\"ab\".concat(b\"cd\")"] {
        let got = labels(&mut c, expr);
        assert!(has(&got, &["len", "sort", "chunks"]), "{expr}: {got:?}");
        assert!(
            lacks(&got, &["flatten", "product", "count_ones"]),
            "{expr}: {got:?}"
        );
    }
    c.close();
}

#[test]
fn typed_receivers_drive_hover_and_signature_help() {
    let mut c = Client::start();
    c.initialize();
    c.open(URI, SOURCE);
    let hover = |c: &mut Client, marker: &str| {
        let offset = SOURCE.find(marker).unwrap() + marker.len() - 1;
        c.result("textDocument/hover", at(URI, SOURCE, offset))
            .encode()
    };
    for (marker, label) in [
        ("a.min", "fn min(self) -> T"),
        ("u.min", "fn min(self, other: Self) -> Self"),
        ("g.len", "fn len(self) -> u32"),
        ("sort().rotate_left", "fn rotate_left(self, n: u32) -> Self"),
        ("bytes().reverse", "fn reverse(self) -> Self"),
        ("flatten().sum", "fn sum(self) -> T"),
    ] {
        let text = hover(&mut c, marker);
        assert!(text.contains("built-in const method"), "{marker}: {text}");
        assert!(text.contains(label), "{marker}: {text}");
    }
    assert!(hover(&mut c, "sort().rotate_left").contains("Elements rotated left"));
    for (marker, label) in [
        ("a.min(", "fn min() -> T"),
        ("u.min(", "fn min(other: Self) -> Self"),
        ("sort().rotate_left(", "fn rotate_left(n: u32) -> Self"),
    ] {
        let offset = SOURCE.find(marker).unwrap() + marker.len();
        let help = c
            .result("textDocument/signatureHelp", at(URI, SOURCE, offset))
            .encode();
        assert!(help.contains(label), "{marker}: {help}");
    }
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    c.close();
}

#[test]
fn turbofish_signature_help_tracks_const_arguments() {
    let mut c = Client::start();
    c.initialize();
    for (typed, label, active, count) in [
        (
            "a.slice::<",
            "fn slice::<START: u32, LEN: u32>(self) -> [T; LEN]",
            0,
            2,
        ),
        (
            "a.slice::<1, ",
            "fn slice::<START: u32, LEN: u32>(self) -> [T; LEN]",
            1,
            2,
        ),
        (
            "a.slice::<(1 + 1), ",
            "fn slice::<START: u32, LEN: u32>(self) -> [T; LEN]",
            1,
            2,
        ),
        (
            "a.slice::<(1, 2).0",
            "fn slice::<START: u32, LEN: u32>(self) -> [T; LEN]",
            0,
            2,
        ),
        ("a.take::<", "fn take::<K: u32>(self) -> [T; K]", 0, 1),
        (
            "a.chunks::<",
            "fn chunks::<K: u32>(self) -> [[T; K]; N / K]",
            0,
            1,
        ),
        (
            "a.windows::<",
            "fn windows::<K: u32>(self) -> [[T; K]; N - K + 1]",
            0,
            1,
        ),
    ] {
        let probe = format!("  let probe = {typed}");
        let text = SOURCE.replacen(TAIL, &format!("{probe}\n{TAIL}"), 1);
        let offset = text.find(&probe).unwrap() + probe.len();
        c.open(URI, &text);
        let help = c.result("textDocument/signatureHelp", at(URI, &text, offset));
        let signature = &field(&help, "signatures").array().unwrap()[0];
        assert_eq!(field(signature, "label").str(), Some(label), "{typed}");
        assert_eq!(
            field(signature, "parameters").array().unwrap().len(),
            count,
            "{typed}"
        );
        assert_eq!(
            field(&help, "activeParameter").integer::<usize>(),
            Some(active),
            "{typed}"
        );
    }
    c.open(URI, SOURCE);
    let marker = "a.slice::<(1 + 1), 2>(";
    let offset = SOURCE.find(marker).unwrap() + marker.len();
    let help = c
        .result("textDocument/signatureHelp", at(URI, SOURCE, offset))
        .encode();
    assert!(
        help.contains("fn slice::<START, LEN>() -> [T; LEN]"),
        "{help}"
    );
    c.close();
}

const HINTS: &str = r#"edition "2027"
struct Point { x: u32, y: u32 }
const fn h(w: u32, q: u64, a: [i16; 3]) -> u32 {
  let xs = [1, 2, 3]
  let zs = [0; 4]
  let cs = [0 as u8; 4]
  let ws = [w, w]
  let le = (7 as u16).to_le_bytes()
  let be = w.to_be_bytes()
  let qb = q.to_be_bytes()
  let rv = a.reverse()
  let so = a.sort()
  let ro = a.rotate_left(1)
  let p = Point { x: 1, y: 2 }
  let t = (1, true)
  let n = 5
  let bs = b"hi"
  xs[0] + (zs[0] as u32) + (cs[0] as u32) + ws[0] + (le[0] as u32) + (be[0] as u32) + (qb[0] as u32) + (rv[0] as u32) + (so[0] as u32) + (ro[0] as u32) + p.x + t.0 + n + (bs[0] as u32)
}
out: u32
fn main() { out += h(1, 2, [3, 2, 1]) }
"#;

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

#[test]
fn composite_let_bindings_get_sound_type_hints() {
    recant_syntax::parse_checked(HINTS).unwrap();
    let mut c = Client::start();
    c.initialize();
    c.open(URI, HINTS);
    let got = hints(&mut c, HINTS);
    let named: Vec<(String, String)> = got
        .iter()
        .map(|(at, label)| {
            let name = HINTS[..*at].rsplit(' ').next().unwrap().to_owned();
            (name, label.clone())
        })
        .collect();
    let expected = [
        ("xs", ": [u32; 3]"),
        ("zs", ": [u32; 4]"),
        ("cs", ": [u8; 4]"),
        ("ws", ": [u32; 2]"),
        ("le", ": [u8; 2]"),
        ("be", ": [u8; 4]"),
        ("qb", ": [u8; 8]"),
        ("rv", ": [i16; 3]"),
        ("so", ": [i16; 3]"),
        ("ro", ": [i16; 3]"),
        ("p", ": Point"),
        ("t", ": (u32, bool)"),
        ("n", ": u32"),
    ]
    .map(|(n, l)| (n.to_owned(), l.to_owned()));
    assert_eq!(named, expected.to_vec());
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    let mut annotated = HINTS.to_owned();
    for (at, label) in got.iter().rev() {
        annotated.insert_str(*at, label);
    }
    recant_syntax::parse_checked(&annotated).unwrap();
    c.open(URI, &annotated);
    assert!(hints(&mut c, &annotated).is_empty(), "{annotated}");
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{annotated}");
    c.close();
}

const ANNOTATE: &str = "Add explicit type annotation";
const USE: &str = "Use struct field shorthand";
const EXPAND: &str = "Expand struct field shorthand";

const CONSTS: &str = r#"edition "2027"
struct Point { x: u32, y: u32 }
const N = 7
const S = -3 as i32
const OK = true
const XS: [u32; 3] = [1, 2, 3]
const W: [i16; 2] = [1, -2]
const WR = W.reverse()
const LE = (5 as u16).to_le_bytes()
const ROWS = XS.concat([4, 5, 6]).chunks::<3>()
const P = Point { x: 1, y: 2 }
const T = (1, true)
const BS = b"hi"
const DONE: u32 = 4
out: u32
fn main() { out += N + DONE + XS[0] + P.x + (S as u32) + ROWS[0][0] + (WR[0] as u32) + (LE[0] as u32) + (BS[0] as u32) }
"#;

fn actions(c: &mut Client, text: &str, at: usize) -> Json {
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([("start", position(text, at)), ("end", position(text, at))]),
    );
    put(
        &mut params,
        "context",
        object([("diagnostics", Json::Array(vec![]))]),
    );
    c.result("textDocument/codeAction", params)
}

fn offered(c: &mut Client, text: &str, needle: &str, title: &str) -> Option<String> {
    c.open(URI, text);
    let at = text.find(needle).unwrap_or_else(|| panic!("{needle}"));
    let all = actions(c, text, at);
    let action = all
        .array()
        .unwrap()
        .iter()
        .find(|a| field(a, "title").str() == Some(title))?
        .clone();
    assert_eq!(field(&action, "kind").str(), Some("refactor.rewrite"));
    Some(apply(
        text,
        field(field(field(&action, "edit"), "changes"), URI),
    ))
}

fn clean(c: &mut Client, text: &str) {
    recant_syntax::parse_checked(text).unwrap_or_else(|e| panic!("{e:?}\n{text}"));
    c.open(URI, text);
    c.result("textDocument/documentSymbol", doc(URI));
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{text}");
}

#[test]
fn untyped_top_level_consts_gain_exact_type_annotations() {
    let mut c = Client::start();
    c.initialize();
    clean(&mut c, CONSTS);
    let mut text = CONSTS.to_owned();
    for (needle, typed) in [
        ("N = 7", "const N: u32 = 7"),
        ("S = -3", "const S: i32 = -3 as i32"),
        ("OK = true", "const OK: bool = true"),
        ("WR = ", "const WR: [i16; 2] = W.reverse()"),
        ("LE = ", "const LE: [u8; 2] = (5 as u16)"),
        ("ROWS = ", "const ROWS: [[u32; 3]; 2] = "),
        ("P = Point", "const P: Point = Point"),
        ("T = (", "const T: (u32, bool) = (1, true)"),
    ] {
        let next =
            offered(&mut c, &text, needle, ANNOTATE).unwrap_or_else(|| panic!("{needle}: {text}"));
        assert!(next.contains(typed), "{needle}: {next}");
        clean(&mut c, &next);
        text = next;
    }
    for needle in ["BS = b", "DONE: u32", "XS: [", "edition"] {
        assert!(
            offered(&mut c, &text, needle, ANNOTATE).is_none(),
            "{needle}"
        );
    }
    let legacy = "const N = 7\nout\nprocedure main\n  out += N\n";
    clean(&mut c, legacy);
    assert!(offered(&mut c, legacy, "N = 7", ANNOTATE).is_none());
    c.close();
}

const FIELDS: &str = r#"edition "2027"
struct Point { x: u32, y: u32 }
const fn make(x: u32, y: u32) -> Point {
  Point {
    x: x, // keep
    y: 2,
  }
}
const fn sum(p: Point) -> u32 {
  let Point { x: x, y: mut y } = p
  y += 1
  x + y
}
const fn rest(p: Point) -> u32 {
  let Point { x, .. } = p
  x
}
out: u32
fn main() { out += sum(make(1, 2)) + rest(make(3, 4)) }
"#;

#[test]
fn struct_field_shorthand_round_trips_on_literals_and_patterns() {
    let mut c = Client::start();
    c.initialize();
    clean(&mut c, FIELDS);
    let literal = offered(&mut c, FIELDS, "x: x, //", USE).unwrap();
    assert!(literal.contains("    x, // keep\n    y: 2,\n"), "{literal}");
    clean(&mut c, &literal);
    let back = offered(&mut c, &literal, "x, //", EXPAND).unwrap();
    assert_eq!(back, FIELDS);
    let pattern = offered(&mut c, FIELDS, "x: x, y: mut", USE).unwrap();
    assert!(
        pattern.contains("let Point { x, y: mut y } = p"),
        "{pattern}"
    );
    clean(&mut c, &pattern);
    let muted = offered(&mut c, &pattern, "y: mut y", USE).unwrap();
    assert!(muted.contains("let Point { x, mut y } = p"), "{muted}");
    clean(&mut c, &muted);
    let expanded = offered(&mut c, &muted, "mut y }", EXPAND).unwrap();
    assert!(
        expanded.contains("let Point { x, y: mut y } = p"),
        "{expanded}"
    );
    clean(&mut c, &expanded);
    let full = offered(&mut c, &expanded, "x, y: mut", EXPAND).unwrap();
    assert_eq!(full, FIELDS);
    let rest = offered(&mut c, FIELDS, "x, .. }", EXPAND).unwrap();
    assert!(rest.contains("let Point { x: x, .. } = p"), "{rest}");
    clean(&mut c, &rest);
    for needle in [".. }", "y: 2", "// keep", "x + y"] {
        assert!(offered(&mut c, FIELDS, needle, USE).is_none(), "{needle}");
        assert!(
            offered(&mut c, FIELDS, needle, EXPAND).is_none(),
            "{needle}"
        );
    }
    c.close();
}
