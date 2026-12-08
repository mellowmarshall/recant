#![doc = "Const integer arithmetic built-ins through the live language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///const-int-math/main.rc";

const SOURCE: &str = r#"edition "2027"
const U: u32 = 9
const S: i8 = -5
const fn f(x: u16, y: i32, a: [u32; 2]) -> u32 {
  let w = x.wrapping_add(1)
  let le = x.wrapping_add(1).to_le_bytes()
  let be = y.saturating_mul(2).to_be_bytes()
  let up = (x as u32).div_ceil(4).next_multiple_of(8)
  up + a[0] + (w as u32) + (le[0] as u32) + (be[0] as u32) + U.wrapping_neg() + (S.wrapping_sub(1) as u32)
}
out: u32
fn main() { out += f(1, 2, [3, 4]) }
"#;

const TAIL: &str = "  up + a[0] + (w as u32)";

const NEW: [&str; 9] = [
    "wrapping_add",
    "wrapping_sub",
    "wrapping_mul",
    "wrapping_neg",
    "saturating_add",
    "saturating_sub",
    "saturating_mul",
    "div_ceil",
    "next_multiple_of",
];

fn labels(c: &mut Client, expr: &str) -> Vec<String> {
    typed(c, &format!("{expr}."))
}

fn typed(c: &mut Client, expr: &str) -> Vec<String> {
    let probe = format!("  let probe = {expr}\n");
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
fn completion_offers_the_methods_and_chains_keep_integer_receivers() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut c = Client::start();
    c.initialize();
    for expr in [
        "x",
        "U",
        "x.wrapping_add(1)",
        "(x as u32).div_ceil(4)",
        "x.div_ceil(4).next_multiple_of(8)",
        "U.wrapping_neg()",
        "x.saturating_sub(1).wrapping_mul(3)",
    ] {
        let got = labels(&mut c, expr);
        assert!(has(&got, &NEW), "{expr}: {got:?}");
        assert!(has(&got, &["to_le_bytes", "count_ones"]), "{expr}: {got:?}");
        assert!(lacks(&got, &["len", "sort", "first"]), "{expr}: {got:?}");
    }
    for expr in ["y", "S", "y.wrapping_add(1)", "S.saturating_mul(2)"] {
        let got = labels(&mut c, expr);
        assert!(has(&got, &NEW[..7]), "{expr}: {got:?}");
        assert!(has(&got, &["abs", "to_le_bytes"]), "{expr}: {got:?}");
        assert!(
            lacks(&got, &["div_ceil", "next_multiple_of", "len"]),
            "{expr}: {got:?}"
        );
    }
    for expr in ["a", "x.wrapping_add(1).to_le_bytes()"] {
        let got = labels(&mut c, expr);
        assert!(has(&got, &["len", "sort"]), "{expr}: {got:?}");
        assert!(lacks(&got, &NEW), "{expr}: {got:?}");
    }
    assert_eq!(typed(&mut c, "x.wrapping_n"), vec!["wrapping_neg"]);
    c.close();
}

#[test]
fn hover_and_signature_help_describe_the_methods() {
    let mut c = Client::start();
    c.initialize();
    c.open(URI, SOURCE);
    for (marker, label, text) in [
        (
            "x.wrapping_add",
            "fn wrapping_add(self, rhs: Self) -> Self",
            "Sum wrapped",
        ),
        (
            "y.saturating_mul",
            "fn saturating_mul(self, rhs: Self) -> Self",
            "clamped",
        ),
        (
            "div_ceil",
            "fn div_ceil(self, rhs: Self) -> Self",
            "rounded up",
        ),
        (
            "next_multiple_of",
            "fn next_multiple_of(self, rhs: Self) -> Self",
            "multiple",
        ),
        ("U.wrapping_neg", "fn wrapping_neg(self) -> Self", "MIN"),
        (
            "S.wrapping_sub",
            "fn wrapping_sub(self, rhs: Self) -> Self",
            "Difference",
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
        ("x.wrapping_add(", "fn wrapping_add(rhs: Self) -> Self"),
        ("y.saturating_mul(", "fn saturating_mul(rhs: Self) -> Self"),
        ("div_ceil(", "fn div_ceil(rhs: Self) -> Self"),
        (
            "next_multiple_of(",
            "fn next_multiple_of(rhs: Self) -> Self",
        ),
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
fn chained_byte_serialization_gets_exact_inlay_hints() {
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
    for (name, label) in [("le", ": [u8; 2]"), ("be", ": [u8; 4]")] {
        assert!(
            hints.iter().any(|(n, l)| n == name && l == label),
            "{name}: {hints:?}"
        );
    }
    c.close();
}
