#![doc = "Const built-ins v6 (bit counts, exact integer math and repeat::<K>()) through the live language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///const-builtins-v6/main.rc";

const SOURCE: &str = r#"edition "2027"
const U: u32 = 81
const S: i16 = -6
const A: [u32; 2] = [1, 2]
const G: [[u8; 2]; 2] = [[1, 2], [3, 4]]
const TILE = A.repeat::<3>()
const fn f(x: u16, y: u16, a: [u32; 2]) -> u32 {
  let b = (x as u16).midpoint(y).to_le_bytes()
  let r = [1 as u8, 2].repeat::<3>()
  let q = G.repeat::<2>()
  let ok = (x as u32).is_multiple_of(4)
  let root = U.isqrt().ilog(3) + U.ilog10() + x.leading_ones() + y.trailing_ones()
  root + a.repeat::<2>().len() + (b[0] as u32) + (r[5] as u32) + (q[3][0] as u32) + (S.midpoint(2) as u32) + b"ab".repeat::<2>().len()
}
out: u32
fn main() { out += f(1, 2, [3, 4]) + TILE[0] }
"#;

const TAIL: &str = "  root + a.repeat";

const INT: [&str; 6] = [
    "leading_ones",
    "trailing_ones",
    "midpoint",
    "isqrt",
    "ilog10",
    "ilog",
];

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
fn completion_offers_the_methods_by_receiver_kind() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut c = Client::start();
    c.initialize();
    for expr in [
        "x",
        "U",
        "x.midpoint(y)",
        "U.isqrt()",
        "x.leading_ones()",
        "U.ilog10()",
        "U.ilog(3)",
        "(x as u64).midpoint(1).isqrt()",
    ] {
        let got = labels(&mut c, expr);
        assert!(has(&got, &INT), "{expr}: {got:?}");
        assert!(has(&got, &["is_multiple_of"]), "{expr}: {got:?}");
        assert!(lacks(&got, &["repeat", "len"]), "{expr}: {got:?}");
    }
    for expr in ["S", "S.midpoint(2)", "S.isqrt()"] {
        let got = labels(&mut c, expr);
        assert!(has(&got, &INT), "{expr}: {got:?}");
        assert!(
            lacks(&got, &["is_multiple_of", "repeat"]),
            "{expr}: {got:?}"
        );
    }
    for expr in [
        "a",
        "A.repeat::<2>()",
        "b\"ab\"",
        "b\"ab\".repeat::<2>()",
        "G.repeat::<2>()",
    ] {
        let got = labels(&mut c, expr);
        assert!(has(&got, &["repeat", "len", "take"]), "{expr}: {got:?}");
        assert!(lacks(&got, &INT), "{expr}: {got:?}");
    }
    let got = labels(&mut c, "(x as u32).is_multiple_of(4)");
    assert!(lacks(&got, &INT), "{got:?}");
    c.close();
}

#[test]
fn hover_and_signature_help_describe_the_methods() {
    let mut c = Client::start();
    c.initialize();
    c.open(URI, SOURCE);
    for (marker, label, text) in [
        (
            "(x as u16).midpoint",
            "fn midpoint(self, rhs: Self) -> Self",
            "toward zero",
        ),
        (
            "is_multiple_of",
            "fn is_multiple_of(self, rhs: Self) -> bool",
            "multiple of 0",
        ),
        ("U.isqrt", "fn isqrt(self) -> Self", "square root"),
        (
            "U.isqrt().ilog",
            "fn ilog(self, base: Self) -> u32",
            "base below 2",
        ),
        ("U.ilog10", "fn ilog10(self) -> u32", "base-10"),
        (
            "x.leading_ones",
            "fn leading_ones(self) -> u32",
            "One bits above",
        ),
        (
            "y.trailing_ones",
            "fn trailing_ones(self) -> u32",
            "One bits below",
        ),
        (
            "A.repeat",
            "fn repeat::<K>(self) -> [T; N * K]",
            "outer axis",
        ),
        (
            "\"ab\".repeat",
            "fn repeat::<K>(self) -> [T; N * K]",
            "byte string",
        ),
    ] {
        let offset = SOURCE.find(marker).unwrap() + marker.len() - 1;
        let hover = c
            .result("textDocument/hover", at(URI, SOURCE, offset))
            .encode();
        assert!(hover.contains("built-in const method"), "{marker}: {hover}");
        assert!(hover.contains(label), "{marker}: {hover}");
        assert!(hover.contains(text), "{marker}: {hover}");
    }
    for (marker, label) in [
        ("midpoint(", "fn midpoint(rhs: Self) -> Self"),
        ("is_multiple_of(", "fn is_multiple_of(rhs: Self) -> bool"),
        ("ilog(", "fn ilog(base: Self) -> u32"),
        ("A.repeat::<3>(", "fn repeat::<K>() -> [T; N * K]"),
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
fn turbofish_signature_help_shows_the_repeat_count() {
    let mut c = Client::start();
    c.initialize();
    for (typed, active) in [("a.repeat::<", 0), ("b\"ab\".repeat::<", 0)] {
        let probe = format!("  let probe = {typed}");
        let text = SOURCE.replacen(TAIL, &format!("{probe}\n{TAIL}"), 1);
        let offset = text.find(&probe).unwrap() + probe.len();
        c.open(URI, &text);
        let help = c.result("textDocument/signatureHelp", at(URI, &text, offset));
        let signature = &field(&help, "signatures").array().unwrap()[0];
        assert_eq!(
            field(signature, "label").str(),
            Some("fn repeat::<K: u32>(self) -> [T; N * K]"),
            "{typed}"
        );
        assert_eq!(
            field(signature, "parameters").array().unwrap().len(),
            1,
            "{typed}"
        );
        assert_eq!(
            field(&help, "activeParameter").integer::<usize>(),
            Some(active),
            "{typed}"
        );
    }
    c.close();
}

#[test]
fn chained_results_get_exact_inlay_hints() {
    let mut c = Client::start();
    c.initialize();
    c.open(URI, SOURCE);
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(SOURCE, 0)),
            ("end", position(SOURCE, SOURCE.len())),
        ]),
    );
    let hints: Vec<(String, String)> = c
        .result("textDocument/inlayHint", params)
        .array()
        .unwrap()
        .iter()
        .map(|hint| {
            let at = byte(SOURCE, field(hint, "position"));
            let name = SOURCE[..at].rsplit(' ').next().unwrap().to_owned();
            (name, field(hint, "label").str().unwrap().to_owned())
        })
        .collect();
    for (name, label) in [
        ("b", ": [u8; 2]"),
        ("r", ": [u8; 6]"),
        ("q", ": [[u8; 2]; 4]"),
    ] {
        assert!(
            hints.iter().any(|(n, l)| n == name && l == label),
            "{name}: {hints:?}"
        );
    }
    c.close();
}
