#![doc = "Sign casts, powers, wrapping division completions, and aggregate byte-string shapes."]

use crate::json::{Json, object};
use crate::protocol::*;

pub(crate) const URI: &str = "file:///lsp-v19/main.rc";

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
const NONE: [&str; 0] = [];
const POWERS: [&str; 3] = ["wrapping_pow", "saturating_pow", "overflowing_pow"];
const DIVISIONS: [&str; 4] = [
    "wrapping_div",
    "wrapping_rem",
    "wrapping_div_euclid",
    "wrapping_rem_euclid",
];
const CASTS: [&str; 2] = ["cast_signed", "cast_unsigned"];
const WIDTHS: [&str; 4] = ["8", "16", "32", "64"];

pub(crate) fn probed(lets: &str) -> String {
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

pub(crate) fn evaluated(c: &mut Client, lets: &[(&str, &str)]) {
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

fn unsigned(got: &[String]) -> bool {
    has(got, &["count_ones", "cast_signed"])
        && has(got, &POWERS)
        && has(got, &DIVISIONS)
        && lacks(
            got,
            &["cast_unsigned", "unsigned_abs", "is_negative", "len"],
        )
}

fn signed(got: &[String]) -> bool {
    has(got, &["count_ones", "cast_unsigned", "unsigned_abs"])
        && has(got, &["is_negative"])
        && has(got, &POWERS)
        && has(got, &DIVISIONS)
        && lacks(got, &["cast_signed", "len"])
}

fn other(got: &[String]) -> bool {
    lacks(got, &CASTS) && lacks(got, &POWERS) && lacks(got, &DIVISIONS)
}

#[test]
fn sign_casts_are_offered_on_the_opposite_sign_only() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut c = Client::start();
    c.initialize();
    for width in WIDTHS {
        let (int, uint) = (format!("(3 as i{width})"), format!("(3 as u{width})"));
        let (plain, natural) = (labels(&mut c, &int), labels(&mut c, &uint));
        assert!(signed(&plain), "i{width}: {plain:?}");
        assert!(unsigned(&natural), "u{width}: {natural:?}");
        let (down, up) = (
            format!("{uint}.cast_signed()"),
            format!("{int}.cast_unsigned()"),
        );
        assert!(accepted(&mut c, &down) && accepted(&mut c, &up));
        assert_eq!(labels(&mut c, &down), plain, "{down}");
        assert_eq!(labels(&mut c, &up), natural, "{up}");
        assert_eq!(labels(&mut c, &format!("{down}.cast_unsigned()")), natural);
        assert_eq!(labels(&mut c, &format!("{up}.cast_signed()")), plain);
        assert!(accepted(&mut c, &format!("{down}.unsigned_abs()")));
        assert!(accepted(&mut c, &format!("{down}.is_negative()")));
        assert!(accepted(&mut c, &format!("{up}.cast_signed()")));
        assert!(!accepted(&mut c, &format!("{up}.unsigned_abs()")));
        assert!(!accepted(&mut c, &format!("{int}.cast_signed()")));
        assert!(!accepted(&mut c, &format!("{uint}.cast_unsigned()")));
        assert_eq!(labels(&mut c, &format!("{int}.cast_signed()")), NONE);
        assert_eq!(labels(&mut c, &format!("{uint}.cast_unsigned()")), NONE);
        for limit in ["MIN", "MAX"] {
            let (low, high) = (format!("i{width}::{limit}"), format!("u{width}::{limit}"));
            assert_eq!(labels(&mut c, &format!("{high}.cast_signed()")), plain);
            assert_eq!(labels(&mut c, &format!("{low}.cast_unsigned()")), natural);
        }
    }
    for expr in ["a", "q", "H", "W", "grid[0][1]", "pair.0", "P.1", "HD.ver"] {
        let got = labels(&mut c, expr);
        assert!(unsigned(&got), "{expr}: {got:?}");
        assert!(accepted(&mut c, &format!("{expr}.cast_signed()")), "{expr}");
        assert!(!accepted(&mut c, &format!("{expr}.cast_unsigned()")));
    }
    for expr in ["s", "l", "T", "I", "pair.1", "a.cast_signed()"] {
        let got = labels(&mut c, expr);
        assert!(signed(&got), "{expr}: {got:?}");
        assert!(
            accepted(&mut c, &format!("{expr}.cast_unsigned()")),
            "{expr}"
        );
        assert!(!accepted(&mut c, &format!("{expr}.cast_signed()")));
    }
    for expr in [
        "flag", "true", "WS", "grid", "grid[0]", "TEXT", "P", "P.0", "HD", "HD.magic", "G[0]",
        "b\"hi\"",
    ] {
        let got = labels(&mut c, expr);
        assert!(other(&got), "{expr}: {got:?}");
        for method in CASTS {
            assert!(!accepted(&mut c, &format!("{expr}.{method}()")), "{expr}");
        }
    }
    c.close();
}

#[test]
fn powers_and_wrapping_divisions_are_offered_on_all_integer_receivers() {
    let mut c = Client::start();
    c.initialize();
    for expr in [
        "a",
        "q",
        "s",
        "l",
        "H",
        "W",
        "T",
        "I",
        "grid[0][1]",
        "pair.0",
        "pair.1",
        "P.1",
        "u8::MAX",
        "i64::MIN",
        "u32::BITS",
    ] {
        let got = labels(&mut c, expr);
        assert!(
            has(&got, &POWERS) && has(&got, &DIVISIONS),
            "{expr}: {got:?}"
        );
        for method in POWERS {
            let call = format!("{expr}.{method}(3)");
            assert!(accepted(&mut c, &call), "{call}");
            assert!(accepted(&mut c, &format!("{expr}.{method}(W)")), "{call}");
            assert!(!accepted(&mut c, &format!("{expr}.{method}(-1)")), "{call}");
            assert!(
                !accepted(&mut c, &format!("{expr}.{method}(flag)")),
                "{call}"
            );
            assert!(!accepted(&mut c, &format!("{expr}.{method}()")), "{call}");
        }
        for method in DIVISIONS {
            let call = format!("{expr}.{method}(3)");
            assert!(accepted(&mut c, &call), "{call}");
            assert_eq!(labels(&mut c, &call), got, "{call}");
            assert!(!accepted(&mut c, &format!("{expr}.{method}(0)")), "{call}");
            assert!(
                !accepted(&mut c, &format!("{expr}.{method}(flag)")),
                "{call}"
            );
            assert!(!accepted(&mut c, &format!("{expr}.{method}()")), "{call}");
        }
        for method in ["wrapping_pow", "saturating_pow"] {
            assert_eq!(
                labels(&mut c, &format!("{expr}.{method}(3)")),
                got,
                "{expr}"
            );
        }
        let pair = format!("{expr}.overflowing_pow(3)");
        assert_eq!(labels(&mut c, &pair), NONE, "{pair}");
        assert_eq!(labels(&mut c, &format!("{pair}.0")), got, "{pair}.0");
        assert_eq!(labels(&mut c, &format!("{pair}.1")), NONE, "{pair}.1");
        assert_eq!(labels(&mut c, &format!("{pair}.2")), NONE, "{pair}.2");
        assert!(accepted(&mut c, &format!("{pair}.0.wrapping_div(3)")));
        assert!(accepted(&mut c, &format!("{pair}.1 && flag")));
        assert!(!accepted(&mut c, &format!("{pair}.wrapping_div(3)")));
        assert!(!accepted(&mut c, &format!("{pair}.1.wrapping_div(3)")));
    }
    assert!(!accepted(&mut c, "a.wrapping_div(H)"));
    assert!(!accepted(&mut c, "s.wrapping_rem(a)"));
    assert!(!accepted(&mut c, "a.wrapping_pow(a)"));
    for expr in ["flag", "true", "WS", "grid", "TEXT", "P", "P.0", "HD"] {
        let got = labels(&mut c, expr);
        assert!(other(&got), "{expr}: {got:?}");
        for method in POWERS.iter().chain(&DIVISIONS) {
            assert!(!accepted(&mut c, &format!("{expr}.{method}(1)")), "{expr}");
        }
    }
    let chain = "u8::MAX.cast_signed().wrapping_div(-1).cast_unsigned()";
    assert!(accepted(&mut c, chain));
    assert!(unsigned(&labels(&mut c, chain)), "{chain}");
    let chain = "s.overflowing_pow(8).0.cast_unsigned()";
    assert!(accepted(&mut c, chain));
    assert!(unsigned(&labels(&mut c, chain)), "{chain}");
    let chain = "i8::MIN.wrapping_div(-1).unsigned_abs()";
    assert!(accepted(&mut c, chain));
    assert!(unsigned(&labels(&mut c, chain)), "{chain}");
    c.close();
}

#[test]
fn byte_strings_in_typed_aggregates_keep_their_declared_shape() {
    let mut c = Client::start();
    c.initialize();
    let bytes = labels(&mut c, "P.0");
    assert!(
        has(&bytes, &["len", "first", "is_ascii", "reverse"]) && other(&bytes),
        "{bytes:?}"
    );
    assert!(lacks(&bytes, &["count_ones"]), "{bytes:?}");
    for expr in ["HD.magic", "G[0]", "split_pair().0", "split_pair().1"] {
        assert_eq!(labels(&mut c, expr), bytes, "{expr}");
    }
    assert!(unsigned(&labels(&mut c, "P.1")));
    assert!(unsigned(&labels(&mut c, "P.0[0]")));
    assert!(unsigned(&labels(&mut c, "tag(P)")));
    assert!(unsigned(&labels(&mut c, "G[1][0]")));
    for expr in [
        "P.0.len()",
        "P.0[1].cast_signed()",
        "P.1.wrapping_pow(2)",
        "P.0 == b\"hi\"",
        "P == (b\"hi\", 1)",
        "HD.magic == b\"RECA\"",
        "G == [b\"ab\", b\"cd\"]",
        "split_pair() == (b\"ab\", b\"cd\")",
        "tag((b\"hi\", 1))",
        "b\"abcd\".split_at::<2>()",
        "b\"abcd\".split_at::<2>().0.len()",
    ] {
        assert!(accepted(&mut c, expr), "{expr}");
    }
    for expr in ["P.0 == b\"hi!\"", "tag((b\"hey\", 1))", "P.0.cast_signed()"] {
        assert!(!accepted(&mut c, expr), "{expr}");
    }
    let text = probed("");
    c.open(URI, &text);
    c.result("textDocument/documentSymbol", doc(URI));
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    let at = text.find("const P").unwrap() + "const ".len();
    let note = hover(&mut c, &text, at).unwrap();
    assert!(note.contains("([u8; 2], u32)"), "{note}");
    evaluated(
        &mut c,
        &[
            ("let whole = P", ": ([u8; 2], u32)"),
            ("let text = P.0", ": [u8; 2]"),
            ("let count = P.1", ": u32"),
            ("let first = P.0[0]", ": u8"),
            ("let rows = G", ": [[u8; 2]; 2]"),
            ("let row = G[1]", ": [u8; 2]"),
            ("let magic = HD.magic", ": [u8; 4]"),
            ("let halves = split_pair()", ": ([u8; 2], [u8; 2])"),
            ("let left = split_pair().0", ": [u8; 2]"),
            ("let code = tag(P)", ": u8"),
            ("let same = tag((b\"hi\", 1))", ": u8"),
            ("let sized = tag(P).wrapping_pow(2)", ": u8"),
            ("let typed: ([u8; 2], u32) = (b\"hi\", 1)", ""),
            ("let grid2: [[u8; 2]; 2] = [b\"ab\", b\"cd\"]", ""),
            ("let head: Hdr = Hdr { magic: b\"RECA\", ver: 1 }", ""),
        ],
    );
    c.close();
}
