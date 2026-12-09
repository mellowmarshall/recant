#![doc = "Const built-ins v11 over stdio: widening and carrying multiplication, wrapping and overflowing abs, wrapping, overflowing and unbounded shifts, and the transpose of a 2D+ array."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///lsp-v15/main.rc";

const SOURCE: &str = r#"edition "2027"
struct Point { x: u32, tag: [u8; 2] }
enum Mode { Off, On }
const TEXT = b"abc"
const MS: [[Mode; 2]; 2] = [[Mode::Off, Mode::On], [Mode::On, Mode::Off]]
const PAIRS: [[(u8, bool); 2]; 1] = [[(1, true), (2, false)]]
const WIDE: [[u64; 1]; 3] = [[1], [2], [3]]
const P: Point = Point { x: 1, tag: [2, 3] }
const fn flip<const R: u32, const C: u32>(g: [[u32; C]; R]) -> [[u32; R]; C] {
  g.transpose()
}
const WS: [u32; 3] = [1, 2, 3]
const H: u16 = 2
const W: u32 = 3
const T: i8 = -5
const I: i32 = 7
const fn probe(grid: [[u8; 2]; 3], pg: [[Point; 2]; 3], cube: [[[u16; 2]; 3]; 4], a: u8, q: u64, s: i16, l: i64, flag: bool) -> u32 {
  a as u32
}
const R: u32 = probe([[1, 2], [3, 4], [5, 6]], [[P, P], [P, P], [P, P]], [[[1, 2]; 3]; 4], 1, 4, 6, 8, true)
out: u32
fn main() { out += R }
"#;

const TAIL: &str = "  a as u32\n}";
const NONE: [&str; 0] = [];
const WIDENING: [&str; 2] = ["widening_mul", "carrying_mul"];
const ABS: [&str; 2] = ["wrapping_abs", "overflowing_abs"];
const SHIFTS: [&str; 6] = [
    "wrapping_shl",
    "wrapping_shr",
    "overflowing_shl",
    "overflowing_shr",
    "unbounded_shl",
    "unbounded_shr",
];
const FIELDS: [&str; 2] = ["x", "tag"];
const WIDTHS: [&str; 4] = ["8", "16", "32", "64"];

fn probed(lets: &str) -> String {
    SOURCE.replacen(TAIL, &format!("{lets}{TAIL}"), 1)
}

fn completions(c: &mut Client, expr: &str) -> Vec<(String, String)> {
    let line = format!("  let probe = {expr}.");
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

fn labels(c: &mut Client, expr: &str) -> Vec<String> {
    completions(c, expr)
        .into_iter()
        .map(|(label, _)| label)
        .collect()
}

fn accepted(c: &mut Client, expr: &str) -> bool {
    let text = probed(&format!("  let probe = {expr}\n"));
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

fn array(got: &[String]) -> bool {
    has(got, &["len", "first"])
        && lacks(got, &["count_ones"])
        && lacks(got, &SHIFTS)
        && lacks(got, &WIDENING)
        && lacks(got, &ABS)
}

fn unsigned(got: &[String]) -> bool {
    has(got, &["count_ones", "carrying_add"])
        && has(got, &WIDENING)
        && has(got, &SHIFTS)
        && lacks(got, &ABS)
        && lacks(got, &["transpose"])
}

fn signed(got: &[String]) -> bool {
    has(got, &["count_ones", "abs"])
        && has(got, &ABS)
        && has(got, &SHIFTS)
        && lacks(got, &WIDENING)
        && lacks(got, &["transpose"])
}

fn record(got: &[String]) -> bool {
    has(got, &FIELDS) && lacks(got, &["len", "count_ones", "transpose"])
}

#[test]
fn widening_multiplication_is_offered_only_on_unsigned_receivers() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut c = Client::start();
    c.initialize();
    for width in WIDTHS {
        let (int, uint) = (format!("(3 as i{width})"), format!("(3 as u{width})"));
        let (plain, natural) = (labels(&mut c, &int), labels(&mut c, &uint));
        assert!(signed(&plain), "i{width}: {plain:?}");
        assert!(unsigned(&natural), "u{width}: {natural:?}");
        for (name, args) in [
            ("widening_mul", uint.clone()),
            ("carrying_mul", format!("{uint}, {uint}")),
        ] {
            let call = format!("{uint}.{name}({args})");
            assert!(accepted(&mut c, &call), "{call}");
            assert_eq!(labels(&mut c, &call), NONE, "{call}");
            assert_eq!(labels(&mut c, &format!("{call}.0")), natural, "{call}.0");
            assert_eq!(labels(&mut c, &format!("{call}.1")), natural, "{call}.1");
            assert_eq!(labels(&mut c, &format!("{call}.2")), NONE, "{call}.2");
            assert!(accepted(&mut c, &format!("{call}.0.{name}({args}).1")));
            assert!(accepted(&mut c, &format!("{call}.1.count_ones()")));
            assert!(!accepted(&mut c, &format!("{call}.count_ones()")));
            let call = format!("{int}.{name}({})", args.replace(" as u", " as i"));
            assert!(!accepted(&mut c, &call), "{call}");
            assert_eq!(labels(&mut c, &call), NONE, "{call}");
            assert_eq!(labels(&mut c, &format!("{call}.0")), NONE, "{call}.0");
            assert!(!accepted(&mut c, &format!("{uint}.{name}({int})")));
            assert!(!accepted(&mut c, &format!("{uint}.{name}()")));
        }
        assert!(!accepted(
            &mut c,
            &format!("{uint}.carrying_mul({uint}, true)")
        ));
        let top = format!("u{width}::MAX.carrying_mul(u{width}::MAX, u{width}::MAX)");
        assert!(accepted(&mut c, &top), "{top}");
        assert_eq!(labels(&mut c, &format!("{top}.1")), natural, "{top}");
    }
    for expr in ["a", "H", "W", "q", "7", "WS[0]", "grid[0][1]", "P.x"] {
        let got = labels(&mut c, expr);
        assert!(has(&got, &WIDENING) && lacks(&got, &ABS), "{expr}: {got:?}");
        assert!(accepted(&mut c, &format!("{expr}.widening_mul(2)")));
        assert!(accepted(&mut c, &format!("{expr}.carrying_mul(2, 1)")));
    }
    assert!(unsigned(&labels(&mut c, "7.widening_mul(3).1")));
    assert!(unsigned(&labels(&mut c, "a.widening_mul(a).0")));
    assert_eq!(
        labels(&mut c, "a.carrying_mul(a, a).1"),
        labels(&mut c, "a")
    );
    for expr in [
        "T", "s", "I", "l", "flag", "true", "WS", "grid", "TEXT", "pg",
    ] {
        let got = labels(&mut c, expr);
        assert!(lacks(&got, &WIDENING), "{expr}: {got:?}");
        assert!(!accepted(&mut c, &format!("{expr}.widening_mul(1)")));
        assert!(!accepted(&mut c, &format!("{expr}.carrying_mul(1, 1)")));
    }
    assert!(!accepted(&mut c, "(-7).widening_mul(1)"));
    assert!(!accepted(&mut c, "7.widening_mul(4294967296)"));
    assert!(!accepted(&mut c, "a.widening_mul(H)"));
    c.close();
}

#[test]
fn wrapping_and_overflowing_abs_are_offered_only_on_signed_receivers() {
    let mut c = Client::start();
    c.initialize();
    for width in WIDTHS {
        let (int, uint) = (format!("(-3 as i{width})"), format!("(3 as u{width})"));
        let plain = labels(&mut c, &int);
        assert!(signed(&plain), "i{width}: {plain:?}");
        let wrapped = format!("{int}.wrapping_abs()");
        assert!(accepted(&mut c, &wrapped), "{wrapped}");
        assert_eq!(labels(&mut c, &wrapped), plain, "{wrapped}");
        let pair = format!("{int}.overflowing_abs()");
        assert!(accepted(&mut c, &pair), "{pair}");
        assert_eq!(labels(&mut c, &pair), NONE, "{pair}");
        assert_eq!(labels(&mut c, &format!("{pair}.0")), plain, "{pair}.0");
        assert_eq!(labels(&mut c, &format!("{pair}.1")), NONE, "{pair}.1");
        assert!(accepted(&mut c, &format!("{pair}.0.wrapping_abs()")));
        assert!(!accepted(&mut c, &format!("{pair}.1.wrapping_abs()")));
        let floor = format!("i{width}::MIN.overflowing_abs().0");
        assert_eq!(labels(&mut c, &floor), plain, "{floor}");
        for name in ABS {
            let call = format!("{uint}.{name}()");
            assert!(!accepted(&mut c, &call), "{call}");
            assert_eq!(labels(&mut c, &call), NONE, "{call}");
            assert_eq!(labels(&mut c, &format!("{call}.0")), NONE, "{call}.0");
            assert!(!accepted(&mut c, &format!("{int}.{name}(1)")));
        }
    }
    for expr in ["T", "s", "I", "l"] {
        assert!(signed(&labels(&mut c, expr)), "{expr}");
    }
    for expr in [
        "a", "q", "7", "flag", "true", "WS", "grid", "TEXT", "pg[0][0]",
    ] {
        let got = labels(&mut c, expr);
        assert!(lacks(&got, &ABS), "{expr}: {got:?}");
        for name in ABS {
            assert!(!accepted(&mut c, &format!("{expr}.{name}()")), "{expr}");
        }
    }
    assert!(!accepted(&mut c, "(-7).wrapping_abs()"));
    c.close();
}

#[test]
fn shifts_are_offered_on_all_integer_receivers() {
    let mut c = Client::start();
    c.initialize();
    for width in WIDTHS {
        for sign in ["i", "u"] {
            let x = format!("(3 as {sign}{width})");
            let own = labels(&mut c, &x);
            assert!(has(&own, &SHIFTS), "{x}: {own:?}");
            for name in SHIFTS {
                let detail = if name.starts_with("overflowing") {
                    format!("fn {name}(self, n: u32) -> (Self, bool)")
                } else {
                    format!("fn {name}(self, n: u32) -> Self")
                };
                let got = completions(&mut c, &x);
                assert!(got.iter().any(|(l, d)| l == name && *d == detail), "{x}");
                let call = format!("{x}.{name}({width})");
                assert!(accepted(&mut c, &call), "{call}");
                if name.starts_with("overflowing") {
                    assert_eq!(labels(&mut c, &call), NONE, "{call}");
                    assert_eq!(labels(&mut c, &format!("{call}.0")), own, "{call}.0");
                    assert_eq!(labels(&mut c, &format!("{call}.1")), NONE, "{call}.1");
                    assert!(accepted(&mut c, &format!("{call}.0.{name}(W).1")));
                } else {
                    assert_eq!(labels(&mut c, &call), own, "{call}");
                    assert!(accepted(&mut c, &format!("{call}.{name}(W)")));
                }
                assert!(!accepted(&mut c, &format!("{x}.{name}(-1)")), "{name}");
                assert!(!accepted(&mut c, &format!("{x}.{name}(1 as i32)")));
                assert!(!accepted(&mut c, &format!("{x}.{name}(1 as u8)")));
                assert!(!accepted(&mut c, &format!("{x}.{name}(flag)")));
                assert!(!accepted(&mut c, &format!("{x}.{name}(4294967296)")));
                assert!(!accepted(&mut c, &format!("{x}.{name}()")));
            }
        }
    }
    assert!(unsigned(&labels(&mut c, "7.wrapping_shl(1)")));
    assert!(unsigned(&labels(&mut c, "7.overflowing_shr(40).0")));
    assert!(accepted(&mut c, "7.unbounded_shl(u32::MAX)"));
    assert!(!accepted(&mut c, "(-7).wrapping_shr(1)"));
    for expr in ["flag", "true", "WS", "grid", "TEXT", "pg", "pg[0][0]"] {
        let got = labels(&mut c, expr);
        assert!(lacks(&got, &SHIFTS), "{expr}: {got:?}");
        for name in SHIFTS {
            assert!(!accepted(&mut c, &format!("{expr}.{name}(1)")), "{expr}");
        }
    }
    c.close();
}

#[test]
fn transpose_is_offered_on_arrays_and_keeps_depth_and_members() {
    let mut c = Client::start();
    c.initialize();
    let detail = "fn transpose(self) -> [[T; R]; C]";
    for expr in ["grid", "pg", "cube", "cube[0]", "MS", "PAIRS", "WIDE"] {
        let got = completions(&mut c, expr);
        assert!(
            got.iter().any(|(l, d)| l == "transpose" && d == detail),
            "{expr}: {got:?}"
        );
    }
    for expr in ["WS", "grid[0]", "cube[0][0]"] {
        let got = labels(&mut c, expr);
        assert!(lacks(&got, &["transpose"]), "{expr}: {got:?}");
    }
    for expr in ["grid", "pg", "cube", "cube[0]", "MS", "PAIRS", "WIDE"] {
        let call = format!("{expr}.transpose()");
        assert!(accepted(&mut c, &call), "{call}");
        let got = labels(&mut c, &call);
        assert!(array(&got) && lacks(&got, &FIELDS), "{call}: {got:?}");
        assert!(has(&got, &["transpose", "flatten"]), "{call}: {got:?}");
        assert_eq!(got, labels(&mut c, &format!("{call}.transpose()")));
        assert!(array(&labels(&mut c, &format!("{call}.first()"))), "{call}");
        assert!(array(&labels(&mut c, &format!("{call}[0]"))), "{call}");
        assert!(accepted(&mut c, &format!("{call}.transpose() == {expr}")));
        assert!(accepted(&mut c, &format!("{call}.first().len()")));
        assert!(!accepted(&mut c, &format!("{call}.count_ones()")));
    }
    for expr in [
        "pg.transpose().first().first()",
        "pg.transpose()[0][0]",
        "pg.transpose().last()[2]",
        "pg.transpose().transpose().first().last()",
        "pg.transpose().first().reverse().first()",
    ] {
        let got = labels(&mut c, expr);
        assert!(record(&got), "{expr}: {got:?}");
        assert!(accepted(&mut c, &format!("{expr}.x.count_ones()")));
        assert!(accepted(&mut c, &format!("{expr}.tag.len()")));
        assert!(!accepted(&mut c, &format!("{expr}.len()")), "{expr}");
    }
    for expr in [
        "pg.transpose()",
        "pg.transpose().first()",
        "pg.transpose()[1]",
    ] {
        let got = labels(&mut c, expr);
        assert!(array(&got) && lacks(&got, &FIELDS), "{expr}: {got:?}");
    }
    let byte = labels(&mut c, "grid.transpose()[0][0]");
    assert!(unsigned(&byte) && has(&byte, &["is_ascii"]), "{byte:?}");
    assert_eq!(byte, labels(&mut c, "grid.transpose().first().first()"));
    let row = labels(&mut c, "grid.transpose().first()");
    assert!(array(&row) && has(&row, &["is_ascii"]), "{row:?}");
    assert!(lacks(&row, &["transpose", "flatten"]), "{row:?}");
    let cell = labels(&mut c, "cube.transpose()[0][0]");
    assert!(array(&cell) && lacks(&cell, &["is_ascii"]), "{cell:?}");
    let leaf = labels(&mut c, "cube.transpose().first().first().first()");
    assert!(unsigned(&leaf) && lacks(&leaf, &["is_ascii"]), "{leaf:?}");
    assert!(unsigned(&labels(&mut c, "WIDE.transpose()[0][2]")));
    for expr in ["WS", "grid[0]", "[1, 2]"] {
        let call = format!("{expr}.transpose()");
        assert!(!accepted(&mut c, &call), "{call}");
        assert_eq!(labels(&mut c, &call), NONE, "{call}");
    }
    for expr in ["TEXT", "b\"ab\"", "a", "s", "7", "flag", "pg[0][0]", "P"] {
        let got = labels(&mut c, expr);
        assert!(lacks(&got, &["transpose"]), "{expr}: {got:?}");
        let call = format!("{expr}.transpose()");
        assert!(!accepted(&mut c, &call), "{call}");
        assert_eq!(labels(&mut c, &call), NONE, "{call}");
    }
    assert!(!accepted(&mut c, "grid.transpose(1)"));
    assert!(!accepted(&mut c, "grid.transpose::<1>()"));
    c.close();
}

#[test]
fn new_methods_hover_and_show_signature_help() {
    let mut c = Client::start();
    c.initialize();
    for (receiver, name, label, args) in [
        ("a", "widening_mul", "(rhs: Self) -> (Self, Self)", "a"),
        (
            "q",
            "carrying_mul",
            "(rhs: Self, carry: Self) -> (Self, Self)",
            "q, q",
        ),
        ("s", "wrapping_abs", "() -> Self", ""),
        ("l", "overflowing_abs", "() -> (Self, bool)", ""),
        ("a", "wrapping_shl", "(n: u32) -> Self", "W"),
        ("T", "wrapping_shr", "(n: u32) -> Self", "W"),
        ("H", "overflowing_shl", "(n: u32) -> (Self, bool)", "W"),
        ("I", "overflowing_shr", "(n: u32) -> (Self, bool)", "W"),
        ("q", "unbounded_shl", "(n: u32) -> Self", "W"),
        ("l", "unbounded_shr", "(n: u32) -> Self", "W"),
        ("grid", "transpose", "() -> [[T; R]; C]", ""),
        ("pg", "transpose", "() -> [[T; R]; C]", ""),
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
    let call = "q.carrying_mul(q, q)";
    let text = probed(&format!("  let probe = {call}\n"));
    c.open(URI, &text);
    let carry = text.find(call).unwrap() + call.len() - 1;
    let (shown, active) = signature(&mut c, &text, carry).unwrap();
    assert!(shown.contains("carry: Self"), "{shown}");
    assert_eq!(active, 1);
    c.close();
}

#[test]
fn new_methods_hint_sound_types() {
    let mut c = Client::start();
    c.initialize();
    evaluated(
        &mut c,
        &[
            ("let wide = a.widening_mul(3)", ": (u8, u8)"),
            ("let word = W.widening_mul(W)", ": (u32, u32)"),
            ("let full = q.carrying_mul(q, q)", ": (u64, u64)"),
            (
                "let top = u64::MAX.carrying_mul(u64::MAX, u64::MAX)",
                ": (u64, u64)",
            ),
            ("let low = H.widening_mul(2).0", ": u16"),
            ("let high = H.carrying_mul(2, 1).1", ": u16"),
            ("let part = wide.1", ": u8"),
            ("let bits = q.widening_mul(q).1.count_ones()", ": u32"),
            ("let plain = 7.widening_mul(3)", ""),
            ("let size = s.wrapping_abs()", ": i16"),
            ("let floor = i64::MIN.wrapping_abs()", ": i64"),
            ("let pair = T.overflowing_abs()", ": (i8, bool)"),
            ("let value = pair.0", ": i8"),
            ("let wrapped = pair.1", ": bool"),
            ("let edge = i32::MIN.overflowing_abs()", ": (i32, bool)"),
            ("let up = a.wrapping_shl(9)", ": u8"),
            ("let down = l.wrapping_shr(W)", ": i64"),
            ("let spill = I.overflowing_shl(40)", ": (i32, bool)"),
            ("let drop = q.overflowing_shr(64)", ": (u64, bool)"),
            ("let lost = spill.1", ": bool"),
            ("let kept = H.overflowing_shr(W).0", ": u16"),
            ("let gone = a.unbounded_shl(8)", ": u8"),
            ("let sign = s.unbounded_shr(u32::MAX)", ": i16"),
            ("let literal = 1.wrapping_shl(4)", ": u32"),
            (
                "let chain = T.wrapping_abs().wrapping_shl(1).unbounded_shr(W)",
                ": i8",
            ),
            ("let turned = grid.transpose()", ": [[u8; 3]; 2]"),
            ("let again = grid.transpose().transpose()", ": [[u8; 2]; 3]"),
            ("let column = grid.transpose().first()", ": [u8; 3]"),
            ("let byte = grid.transpose()[1][2]", ": u8"),
            ("let points = pg.transpose()", ": [[Point; 3]; 2]"),
            ("let point = pg.transpose().first().first()", ": Point"),
            ("let cubes = cube.transpose()", ": [[[u16; 2]; 4]; 3]"),
            ("let modes = MS.transpose()", ": [[Mode; 2]; 2]"),
            ("let pairs = PAIRS.transpose()", ": [[(u8, bool); 1]; 2]"),
            ("let longs = WIDE.transpose()", ": [[u64; 3]; 1]"),
            ("let thin = [[1, 2, 3]].transpose()", ": [[u32; 1]; 3]"),
            ("let moved = turned.transpose()", ": [[u8; 2]; 3]"),
        ],
    );
    for statement in [
        "let bad = WS.transpose()",
        "let bad = grid[0].transpose()",
        "let bad = b\"ab\".transpose()",
        "let bad = TEXT.transpose()",
        "let bad = a.transpose()",
        "let bad = grid.transpose(1)",
        "let bad = s.widening_mul(s)",
        "let bad = a.widening_mul(H)",
        "let bad = a.carrying_mul(a, flag)",
        "let bad = a.carrying_mul(a)",
        "let bad = a.widening_mul(a, a)",
        "let bad = flag.widening_mul(flag)",
        "let bad = a.wrapping_abs()",
        "let bad = 7.overflowing_abs()",
        "let bad = s.wrapping_abs(1)",
        "let bad = flag.wrapping_shl(1)",
        "let bad = a.wrapping_shl(s)",
        "let bad = a.overflowing_shr(a)",
        "let bad = a.unbounded_shl(flag)",
        "let bad = WS.wrapping_shr(1)",
    ] {
        let text = probed(&format!("  {statement}\n"));
        assert!(recant_syntax::parse_checked(&text).is_err(), "{statement}");
        c.open(URI, &text);
        assert!(hints(&mut c, &text).is_empty(), "{statement}");
    }
    c.close();
}

#[test]
fn transpose_hints_symbolic_dimensions_in_a_generic_const_fn() {
    let mut c = Client::start();
    c.initialize();
    let body = "  g.transpose()\n}";
    let lets = "  let turned = g.transpose()\n  let again = turned.transpose()\n  let column = g.transpose().first()\n";
    let source = SOURCE.replacen(body, &format!("{lets}{body}"), 1);
    hinted(
        &mut c,
        &source,
        &[
            ("turned", ": [[u32; R]; C]"),
            ("again", ": [[u32; C]; R]"),
            ("column", ": [u32; R]"),
        ],
    );
    c.close();
}
