#![doc = "Const built-ins v10 over stdio: the remaining ASCII predicates, signed-only integer methods, Euclidean division, and the split_first and split_last splitters."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///lsp-v14/main.rc";

const SOURCE: &str = r#"edition "2027"
struct Point { x: u32, tag: [u8; 2] }
const TEXT = b"abc"
const WS: [u32; 3] = [10, 20, 30]
const W: u64 = 3
struct Flat { x: u32, y: u8 }
enum Mode { Off, On }
const FS: [Flat; 3] = [Flat { x: 1, y: 2 }, Flat { x: 3, y: 4 }, Flat { x: 5, y: 6 }]
const MS: [Mode; 2] = [Mode::Off, Mode::On]
const GS: [[Flat; 1]; 2] = [[Flat { x: 1, y: 2 }], [Flat { x: 3, y: 4 }]]
const L: i64 = -4
const fn probe(ws: [u32; 3], bs: [u8; 3], grid: [[u8; 2]; 3], ps: [Point; 3], one: [u32; 1], a: u8, s: i16, flag: bool) -> u32 {
  a as u32
}
const P: Point = Point { x: 1, tag: [2, 3] }
const R: u32 = probe(WS, [1, 2, 3], [[1, 2], [3, 4], [5, 6]], [P, P, P], [7], 1, 2, true)
out: u32
fn main() { out += R }
"#;

const TAIL: &str = "  a as u32\n}";
const NONE: [&str; 0] = [];
const ASCII: [&str; 3] = [
    "is_ascii_control",
    "is_ascii_graphic",
    "is_ascii_punctuation",
];
const SIGNED: [&str; 5] = [
    "is_positive",
    "is_negative",
    "saturating_abs",
    "saturating_neg",
    "unsigned_abs",
];
const EUCLID: [&str; 2] = ["div_euclid", "rem_euclid"];
const SPLITS: [&str; 2] = ["split_first", "split_last"];
const FIELDS: [&str; 2] = ["x", "tag"];
const WIDTHS: [&str; 4] = ["8", "16", "32", "64"];

fn probed(lets: &str) -> String {
    SOURCE.replacen(TAIL, &format!("{lets}{TAIL}"), 1)
}

fn completions(c: &mut Client, name: &str, expr: &str) -> Vec<(String, String)> {
    let line = format!("  let {name} = {expr}.");
    let text = probed(&format!("{line}\n"));
    let offset = text.find(&line).unwrap() + line.len();
    c.open(URI, &text);
    c.result("textDocument/completion", at(URI, &text, offset))
        .array()
        .unwrap()
        .iter()
        .map(|item| {
            let part = |name: &str| item.get(name).and_then(Json::str).unwrap_or("").to_owned();
            (part("label"), part("detail"))
        })
        .collect()
}

fn named(c: &mut Client, name: &str, expr: &str) -> Vec<String> {
    completions(c, name, expr)
        .into_iter()
        .map(|(label, _)| label)
        .collect()
}

fn labels(c: &mut Client, expr: &str) -> Vec<String> {
    named(c, "probe", expr)
}

fn accepted(c: &mut Client, expr: &str) -> bool {
    bound(c, "probe", expr)
}

fn bound(c: &mut Client, name: &str, expr: &str) -> bool {
    let text = probed(&format!("  let {name} = {expr}\n"));
    c.open(URI, &text);
    c.result("textDocument/documentSymbol", doc(URI));
    let clean = c.diagnostics[URI] == Json::Array(vec![]);
    let compiled = recant_syntax::parse_checked(&text);
    assert_eq!(clean, compiled.is_ok(), "{expr}: {:?}", c.diagnostics[URI]);
    compiled.is_ok()
}

fn has(list: &[String], names: &[&str]) -> bool {
    names.iter().all(|n| list.iter().any(|l| l == n))
}

fn lacks(list: &[String], names: &[&str]) -> bool {
    names.iter().all(|n| !list.iter().any(|l| l == n))
}

fn hover(c: &mut Client, text: &str, offset: usize) -> Option<String> {
    let result = c.result("textDocument/hover", at(URI, text, offset));
    (result != Json::Null).then(|| {
        field(field(&result, "contents"), "value")
            .str()
            .unwrap()
            .to_owned()
    })
}

fn signature(c: &mut Client, text: &str, offset: usize) -> Option<(String, usize)> {
    let result = c.result("textDocument/signatureHelp", at(URI, text, offset));
    (result != Json::Null).then(|| {
        let label = field(&field(&result, "signatures").array().unwrap()[0], "label");
        let active: usize = field(&result, "activeParameter").integer().unwrap();
        (label.str().unwrap().to_owned(), active)
    })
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

fn evaluated(c: &mut Client, lets: &[(&str, &str)]) {
    let body: String = lets
        .iter()
        .map(|(statement, _)| format!("  {statement}\n"))
        .collect();
    let source = probed(&body);
    recant_syntax::parse_checked(&source).unwrap_or_else(|e| panic!("{e:?}\n{source}"));
    c.open(URI, &source);
    let got = hints(c, &source);
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{source}");
    let named: Vec<(&str, &str)> = got
        .iter()
        .map(|(at, label)| (source[..*at].rsplit(' ').next().unwrap(), label.as_str()))
        .collect();
    let expected: Vec<(&str, &str)> = lets
        .iter()
        .filter(|(_, hint)| !hint.is_empty())
        .map(|(statement, hint)| (statement.split(' ').nth(1).unwrap(), *hint))
        .collect();
    assert_eq!(named, expected, "{source}");
    let mut annotated = source.clone();
    for (at, label) in got.iter().rev() {
        annotated.insert_str(*at, label);
    }
    recant_syntax::parse_checked(&annotated).unwrap_or_else(|e| panic!("{e:?}\n{annotated}"));
    c.open(URI, &annotated);
    assert!(hints(c, &annotated).is_empty(), "{annotated}");
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{annotated}");
}

fn array(got: &[String]) -> bool {
    has(got, &["len", "first"]) && has(got, &SPLITS) && lacks(got, &["count_ones"])
}

fn unsigned(got: &[String]) -> bool {
    has(got, &["count_ones", "ilog2", "carrying_add"])
        && has(got, &EUCLID)
        && lacks(got, &SIGNED)
        && lacks(got, &SPLITS)
}

fn signed(got: &[String]) -> bool {
    has(got, &["count_ones", "abs"])
        && has(got, &EUCLID)
        && has(got, &SIGNED)
        && lacks(got, &SPLITS)
}

fn record(got: &[String]) -> bool {
    has(got, &FIELDS) && lacks(got, &["len", "count_ones"]) && lacks(got, &SPLITS)
}

#[test]
fn signed_methods_are_offered_only_on_signed_receivers() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut c = Client::start();
    c.initialize();
    for width in WIDTHS {
        let (int, uint) = (format!("(3 as i{width})"), format!("(3 as u{width})"));
        let (plain, natural) = (labels(&mut c, &int), labels(&mut c, &uint));
        assert!(signed(&plain), "i{width}: {plain:?}");
        assert!(unsigned(&natural), "u{width}: {natural:?}");
        for name in SIGNED {
            let call = format!(".{name}()");
            assert!(accepted(&mut c, &format!("{int}{call}")), "i{width}{call}");
            assert!(
                !accepted(&mut c, &format!("{uint}{call}")),
                "u{width}{call}"
            );
        }
        for name in EUCLID {
            for expr in [&int, &uint] {
                let call = format!("{expr}.{name}({expr})");
                assert!(accepted(&mut c, &call), "{call}");
                assert_eq!(labels(&mut c, &call), labels(&mut c, expr), "{call}");
            }
            assert!(!accepted(&mut c, &format!("{int}.{name}({uint})")));
            assert!(!accepted(&mut c, &format!("{int}.{name}(0)")));
        }
        for name in ["saturating_abs", "saturating_neg"] {
            assert_eq!(labels(&mut c, &format!("{int}.{name}()")), plain, "{name}");
            assert_eq!(labels(&mut c, &format!("{uint}.{name}()")), NONE, "{name}");
        }
        for name in ["is_positive", "is_negative"] {
            assert_eq!(labels(&mut c, &format!("{int}.{name}()")), NONE, "{name}");
        }
        let magnitude = format!("{int}.unsigned_abs()");
        assert_eq!(labels(&mut c, &magnitude), natural, "{magnitude}");
        assert_eq!(labels(&mut c, &format!("{uint}.unsigned_abs()")), NONE);
        assert!(accepted(&mut c, &format!("{magnitude}.ilog2()")));
        assert!(!accepted(&mut c, &format!("{magnitude}.is_negative()")));
        assert!(!accepted(&mut c, &format!("{magnitude}.unsigned_abs()")));
        let floor = format!("i{width}::MIN.unsigned_abs()");
        assert_eq!(labels(&mut c, &floor), natural, "{floor}");
        assert!(accepted(&mut c, &format!("{floor}.carrying_add(1, true)")));
    }
    let byte = labels(&mut c, "(-1 as i8).unsigned_abs()");
    assert!(unsigned(&byte) && has(&byte, &ASCII), "{byte:?}");
    assert_eq!(byte, labels(&mut c, "a"));
    let word = labels(&mut c, "i32::MIN.unsigned_abs()");
    assert!(unsigned(&word) && lacks(&word, &ASCII), "{word:?}");
    assert!(signed(&labels(&mut c, "s")) && signed(&labels(&mut c, "L")));
    assert!(unsigned(&labels(&mut c, "W")) && unsigned(&labels(&mut c, "s.unsigned_abs()")));
    for expr in [
        "flag",
        "true",
        "ws",
        "bs",
        "TEXT",
        "ps",
        "ps[0]",
        "s.is_positive()",
    ] {
        let got = labels(&mut c, expr);
        assert!(
            lacks(&got, &SIGNED) && lacks(&got, &EUCLID),
            "{expr}: {got:?}"
        );
        for name in SIGNED {
            assert!(
                !accepted(&mut c, &format!("{expr}.{name}()")),
                "{expr}.{name}"
            );
        }
        for name in EUCLID {
            assert!(
                !accepted(&mut c, &format!("{expr}.{name}(1)")),
                "{expr}.{name}"
            );
        }
    }
    let untyped = labels(&mut c, "7");
    assert!(unsigned(&untyped), "{untyped:?}");
    assert!(accepted(&mut c, "7.div_euclid(2).rem_euclid(3)"));
    assert!(unsigned(&labels(&mut c, "7.div_euclid(2)")));
    for name in SIGNED {
        assert!(!accepted(&mut c, &format!("7.{name}()")), "{name}");
        assert!(!accepted(&mut c, &format!("(-7).{name}()")), "{name}");
    }
    c.close();
}

#[test]
fn ascii_predicates_are_offered_only_on_byte_receivers() {
    let mut c = Client::start();
    c.initialize();
    for expr in [
        "a",
        "bs",
        "TEXT",
        "b\"ab\"",
        "grid[0]",
        "bs[1]",
        "ps[0].tag",
        "(65 as u8)",
    ] {
        let got = completions(&mut c, "probe", expr);
        for name in ASCII {
            let detail = format!("fn {name}(self) -> bool");
            assert!(
                got.iter().any(|(l, d)| l == name && *d == detail),
                "{expr}: {got:?}"
            );
            let call = format!("{expr}.{name}()");
            assert!(accepted(&mut c, &call), "{call}");
            assert_eq!(labels(&mut c, &call), NONE, "{call}");
        }
    }
    for expr in [
        "s",
        "W",
        "L",
        "flag",
        "ws",
        "grid",
        "ps",
        "ps[0]",
        "(1 as u16)",
        "(1 as i8)",
        "WS",
        "ws[0]",
    ] {
        let got = labels(&mut c, expr);
        assert!(lacks(&got, &ASCII), "{expr}: {got:?}");
        for name in ASCII {
            assert!(
                !accepted(&mut c, &format!("{expr}.{name}()")),
                "{expr}.{name}"
            );
        }
    }
    c.close();
}

#[test]
fn split_ends_are_offered_on_sequences_and_propagate_their_halves() {
    let mut c = Client::start();
    c.initialize();
    for expr in [
        "ws", "bs", "grid", "ps", "TEXT", "b\"ab\"", "WS", "grid[0]", "[1, 2]",
    ] {
        let got = completions(&mut c, "probe", expr);
        for (name, detail) in [
            ("split_first", "fn split_first(self) -> (T, [T; N - 1])"),
            ("split_last", "fn split_last(self) -> ([T; N - 1], T)"),
        ] {
            assert!(
                got.iter().any(|(l, d)| l == name && *d == detail),
                "{expr}: {got:?}"
            );
            let call = format!("{expr}.{name}()");
            assert!(accepted(&mut c, &call), "{call}");
            assert_eq!(labels(&mut c, &call), NONE, "{call}");
            assert_eq!(labels(&mut c, &format!("{call}.2")), NONE, "{call}.2");
            assert!(!accepted(&mut c, &format!("{call}.len()")), "{call}");
        }
    }
    for expr in [
        "a",
        "s",
        "W",
        "flag",
        "7",
        "ps[0]",
        "ws[0]",
        "s.unsigned_abs()",
    ] {
        let got = labels(&mut c, expr);
        assert!(lacks(&got, &SPLITS), "{expr}: {got:?}");
        for name in SPLITS {
            assert!(
                !accepted(&mut c, &format!("{expr}.{name}()")),
                "{expr}.{name}"
            );
        }
    }
    for (item, rest) in [
        ("ws.split_first().0", "ws.split_first().1"),
        ("ws.split_last().1", "ws.split_last().0"),
        ("WS.split_first().0", "WS.split_last().0"),
        ("WS.split_last().1", "WS.split_first().1"),
    ] {
        let got = labels(&mut c, item);
        assert!(unsigned(&got) && lacks(&got, &ASCII), "{item}: {got:?}");
        assert!(accepted(&mut c, &format!("{item}.count_ones()")), "{item}");
        assert!(!accepted(&mut c, &format!("{item}.len()")), "{item}");
        let got = labels(&mut c, rest);
        assert!(array(&got) && lacks(&got, &ASCII), "{rest}: {got:?}");
        assert!(accepted(&mut c, &format!("{rest}.len()")), "{rest}");
        assert!(!accepted(&mut c, &format!("{rest}.count_ones()")), "{rest}");
    }
    for (item, rest) in [
        ("bs.split_first().0", "bs.split_first().1"),
        ("bs.split_last().1", "bs.split_last().0"),
        ("TEXT.split_first().0", "TEXT.split_first().1"),
        ("TEXT.split_last().1", "TEXT.split_last().0"),
        ("b\"ab\".split_first().0", "b\"ab\".split_last().0"),
        ("grid.split_first().0[1]", "grid.split_first().0"),
        ("grid.split_last().1.first()", "grid.split_last().1"),
        ("grid.split_first().1[0][1]", "grid.split_last().0.first()"),
        ("ps.split_first().0.tag[0]", "ps.split_first().0.tag"),
        (
            "ps.split_last().0.first().tag.split_first().0",
            "ps.split_last().1.tag",
        ),
    ] {
        let got = labels(&mut c, item);
        assert!(unsigned(&got) && has(&got, &ASCII), "{item}: {got:?}");
        assert!(
            accepted(&mut c, &format!("{item}.is_ascii_graphic()")),
            "{item}"
        );
        assert!(!accepted(&mut c, &format!("{item}.len()")), "{item}");
        let got = labels(&mut c, rest);
        assert!(array(&got) && has(&got, &ASCII), "{rest}: {got:?}");
        assert!(
            accepted(&mut c, &format!("{rest}.is_ascii_control()")),
            "{rest}"
        );
        assert!(accepted(&mut c, &format!("{rest}.len()")), "{rest}");
    }
    for expr in [
        "grid.split_first().1",
        "grid.split_last().0",
        "ps.split_first().1",
        "ps.split_last().0",
    ] {
        let got = labels(&mut c, expr);
        assert!(
            array(&got) && lacks(&got, &ASCII) && lacks(&got, &FIELDS),
            "{expr}: {got:?}"
        );
        assert!(accepted(&mut c, &format!("{expr}.len()")), "{expr}");
    }
    for expr in [
        "ps.split_first().0",
        "ps.split_last().1",
        "ps.split_first().1[0]",
        "ps.split_last().0.first()",
        "ps.split_first().1.split_last().1",
        "ps.split_last().0.split_first().0",
    ] {
        let got = labels(&mut c, expr);
        assert!(record(&got), "{expr}: {got:?}");
        assert!(
            accepted(&mut c, &format!("{expr}.x.count_ones()")),
            "{expr}"
        );
        assert!(accepted(&mut c, &format!("{expr}.tag.len()")), "{expr}");
        assert!(!accepted(&mut c, &format!("{expr}.len()")), "{expr}");
    }
    assert!(accepted(
        &mut c,
        "ps.split_first().0.x + ps.split_first().1.len()"
    ));
    assert!(accepted(
        &mut c,
        "ps.split_last().0.first().x + ps.split_last().1.x"
    ));
    for expr in [
        "one.split_first()",
        "one.split_last()",
        "b\"\".split_first()",
        "b\"\".split_last()",
    ] {
        assert!(!accepted(&mut c, expr), "{expr}");
        assert_eq!(labels(&mut c, expr), NONE, "{expr}");
    }
    c.close();
}

#[test]
fn new_methods_hover_and_show_signature_help() {
    let mut c = Client::start();
    c.initialize();
    for (receiver, name, label, args) in [
        ("a", "is_ascii_control", "() -> bool", ""),
        ("bs", "is_ascii_graphic", "() -> bool", ""),
        ("TEXT", "is_ascii_punctuation", "() -> bool", ""),
        ("s", "is_positive", "() -> bool", ""),
        ("L", "is_negative", "() -> bool", ""),
        ("s", "saturating_abs", "() -> Self", ""),
        ("L", "saturating_neg", "() -> Self", ""),
        ("s", "unsigned_abs", "() -> Unsigned", ""),
        ("s", "div_euclid", "(rhs: Self) -> Self", "s"),
        ("W", "rem_euclid", "(rhs: Self) -> Self", "W"),
        ("ws", "split_first", "() -> (T, [T; N - 1])", ""),
        ("ps", "split_last", "() -> ([T; N - 1], T)", ""),
    ] {
        let call = format!("{receiver}.{name}({args})");
        let text = probed(&format!("  let probe = {call}\n"));
        recant_syntax::parse_checked(&text).unwrap_or_else(|e| panic!("{call}: {e:?}"));
        c.open(URI, &text);
        let method = text.find(&call).unwrap() + receiver.len() + 1;
        let note = hover(&mut c, &text, method).unwrap();
        assert!(note.contains("built-in const method"), "{note}");
        assert!(note.contains(&format!("fn {name}(self")), "{note}");
        assert!(note.contains(label.split_once("-> ").unwrap().1), "{note}");
        let (shown, active) = signature(&mut c, &text, method + name.len() + 1).unwrap();
        assert_eq!(shown, format!("fn {name}{label}"));
        assert_eq!(active, 0);
    }
    c.close();
}

#[test]
fn new_methods_hint_sound_types() {
    let mut c = Client::start();
    c.initialize();
    evaluated(
        &mut c,
        &[
            ("let small = (-1 as i8).unsigned_abs()", ": u8"),
            ("let size = s.unsigned_abs()", ": u16"),
            ("let huge = L.unsigned_abs()", ": u64"),
            ("let floor = i32::MIN.unsigned_abs()", ": u32"),
            ("let above = s.is_positive()", ": bool"),
            ("let below = L.is_negative()", ": bool"),
            ("let near = s.saturating_abs()", ": i16"),
            ("let far = L.saturating_neg()", ": i64"),
            ("let quotient = (-7 as i32).div_euclid(4)", ": i32"),
            ("let rest = a.rem_euclid(3)", ": u8"),
            ("let wide = W.div_euclid(W)", ": u64"),
            ("let bits = s.unsigned_abs().count_ones()", ": u32"),
            ("let control = a.is_ascii_control()", ": bool"),
            ("let graphic = bs.is_ascii_graphic()", ": bool"),
            ("let marks = b\"!?\".is_ascii_punctuation()", ": bool"),
            ("let older = TEXT.is_ascii()", ": bool"),
            ("let named = TEXT.is_ascii_punctuation()", ": bool"),
            ("let front = ws.split_first()", ": (u32, [u32; 2])"),
            ("let back = ws.split_last()", ": ([u32; 2], u32)"),
            ("let rows = grid.split_first()", ": ([u8; 2], [[u8; 2]; 2])"),
            ("let cells = grid.split_last()", ": ([[u8; 2]; 2], [u8; 2])"),
            ("let points = ps.split_first()", ""),
            ("let point = ps.split_first().0", ": Point"),
            ("let after = ps.split_first().1", ": [Point; 2]"),
            ("let others = ps.split_last()", ""),
            ("let flats = FS.split_first()", ": (Flat, [Flat; 2])"),
            ("let plain = FS.split_last()", ": ([Flat; 2], Flat)"),
            ("let modes = MS.split_first()", ": (Mode, [Mode; 1])"),
            ("let mode = MS.split_first().0", ": Mode"),
            ("let layers = GS.split_last()", ""),
            ("let layer = GS.split_last().0", ": [[Flat; 1]; 1]"),
            ("let before = ps.split_last().0", ": [Point; 2]"),
            ("let close = ps.split_last().1", ": Point"),
            ("let row = grid.split_first().0", ": [u8; 2]"),
            ("let below2 = grid.split_first().1", ": [[u8; 2]; 2]"),
            ("let head = ws.split_first().0", ": u32"),
            ("let tail = ws.split_first().1", ": [u32; 2]"),
            ("let lead = bs.split_last().0", ": [u8; 2]"),
            ("let last = bs.split_last().1", ": u8"),
            (
                "let short = ws.split_first().1.split_last()",
                ": ([u32; 1], u32)",
            ),
            ("let half = front.1", ": [u32; 2]"),
            ("let item = back.1", ": u32"),
            ("let bytes = TEXT.split_first()", ": (u8, [u8; 2])"),
        ],
    );
    for statement in [
        "let bad = one.split_first()",
        "let bad = one.split_last()",
        "let bad = ws.split_first().1.split_last().0.split_first()",
        "let bad = b\"\".split_first()",
        "let bad = b\"\".split_last()",
        "let bad = a.split_first()",
        "let bad = a.is_positive()",
        "let bad = W.unsigned_abs()",
        "let bad = a.saturating_neg()",
        "let bad = 7.unsigned_abs()",
        "let bad = flag.div_euclid(flag)",
        "let bad = a.rem_euclid(s)",
        "let bad = s.is_ascii_graphic()",
        "let bad = ws.is_ascii_control()",
    ] {
        let text = probed(&format!("  {statement}\n"));
        assert!(recant_syntax::parse_checked(&text).is_err(), "{statement}");
        c.open(URI, &text);
        assert!(hints(&mut c, &text).is_empty(), "{statement}");
    }
    c.close();
}
