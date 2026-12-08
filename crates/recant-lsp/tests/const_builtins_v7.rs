#![doc = "Const built-ins v7 (set, swap, fill and the ASCII byte methods) through the live language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///const-builtins-v7/main.rc";

const SOURCE: &str = r#"edition "2027"
struct Point { x: u32, y: u32 }
const C: u8 = 0x61
const U16: u16 = 0x61
const BY: [u8; 4] = [0x41, 0x62, 0x80, 0xFF]
const W: [u16; 4] = [1, 2, 3, 4]
const PS: [Point; 2] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]
const fn f(c: u8, u: u32, x: word, s: i8, by: [u8; 4], w: [u16; 4], ps: [Point; 2]) -> u32 {
  let put = w.set(0, 9)
  let turn = by.swap(0, 3)
  let flat = w.fill(7)
  let moved = ps.swap(0, 1)
  let spot = ps.set(0, Point { x: 7, y: 8 })
  let plain = by.is_ascii()
  let same = c.eq_ignore_ascii_case('A')
  let up = c.to_ascii_uppercase()
  let low = by.to_ascii_lowercase()
  let msg = b"hi".set(0, 'H').to_ascii_uppercase()
  let n = b"hi".fill('z').to_ascii_lowercase().len()
  let eq = b"hi".eq_ignore_ascii_case(b"HI")
  let chain = by.set(1, c).swap(0, 1).to_ascii_uppercase().reverse()
  let seed = [1, 2].set(0, 5)
  let neg = [1, 2].set(0, -1)
  let mixed = [1, 2].fill(5 as u8)
  let pair = [1, 2].swap(0, 1)
  u + (put[0] as u32) + (turn[0] as u32) + (flat[1] as u32) + moved[0].x + spot[0].y + (up as u32) + (low[0] as u32) + n + (chain[0] as u32) + seed[0] + pair[0] + (mixed[0] as u32) + (s as u32) + x + msg.len()
}
out: u32
fn main() { out += f(C, 1, 2, 3, BY, W, PS) }
"#;

const TAIL: &str = "  u + (put[0] as u32)";

const ASCII: [&str; 4] = [
    "is_ascii",
    "to_ascii_uppercase",
    "to_ascii_lowercase",
    "eq_ignore_ascii_case",
];

const UPDATES: [&str; 3] = ["set", "swap", "fill"];

fn probed(statement: &str) -> String {
    SOURCE.replacen(TAIL, &format!("  let probe = {statement}\n{TAIL}"), 1)
}

fn labels(c: &mut Client, expr: &str) -> Vec<String> {
    let text = probed(&format!("{expr}."));
    let offset = text.find("  let probe = ").unwrap() + "  let probe = ".len() + expr.len() + 1;
    c.open(URI, &text);
    let items = c.result("textDocument/completion", at(URI, &text, offset));
    items
        .array()
        .unwrap()
        .iter()
        .map(|item| field(item, "label").str().unwrap().to_owned())
        .collect()
}

fn accepted(c: &mut Client, statement: &str) -> bool {
    let text = probed(statement);
    c.open(URI, &text);
    c.result("textDocument/documentSymbol", doc(URI));
    c.diagnostics[URI] == Json::Array(vec![]) && recant_syntax::parse_checked(&text).is_ok()
}

fn has(list: &[String], names: &[&str]) -> bool {
    names.iter().all(|n| list.iter().any(|l| l == n))
}

fn lacks(list: &[String], names: &[&str]) -> bool {
    names.iter().all(|n| !list.iter().any(|l| l == n))
}

fn call(expr: &str, name: &str) -> String {
    match name {
        "set" => format!("{expr}.set(0, {expr}.first())"),
        "swap" => format!("{expr}.swap(0, 1)"),
        "fill" => format!("{expr}.fill({expr}.first())"),
        "eq_ignore_ascii_case" => format!("{expr}.eq_ignore_ascii_case({expr})"),
        _ => format!("{expr}.{name}()"),
    }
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

#[test]
fn completion_offers_exactly_the_methods_the_compiler_accepts() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut c = Client::start();
    c.initialize();
    for expr in [
        "c",
        "C",
        "(u as u8)",
        "by.first()",
        "BY.max()",
        "b\"hi\".last()",
        "c.to_ascii_uppercase()",
        "c.rotate_left(1)",
    ] {
        let got = labels(&mut c, expr);
        assert!(has(&got, &ASCII), "{expr}: {got:?}");
        assert!(has(&got, &["count_ones", "ilog2"]), "{expr}: {got:?}");
        assert!(lacks(&got, &UPDATES), "{expr}: {got:?}");
        assert!(lacks(&got, &["len"]), "{expr}: {got:?}");
        for name in ASCII {
            assert!(accepted(&mut c, &call(expr, name)), "{expr}.{name}");
        }
        for name in UPDATES {
            assert!(!accepted(&mut c, &format!("{expr}.{name}(0, 0)")));
        }
    }
    for expr in [
        "u",
        "x",
        "s",
        "65",
        "U16",
        "(c as u32)",
        "(c as i8)",
        "(u as u16)",
        "c.is_ascii()",
        "c.count_ones()",
        "w.first()",
    ] {
        let got = labels(&mut c, expr);
        assert!(lacks(&got, &ASCII), "{expr}: {got:?}");
        assert!(lacks(&got, &UPDATES), "{expr}: {got:?}");
        for name in ASCII {
            assert!(!accepted(&mut c, &call(expr, name)), "{expr}.{name}");
        }
    }
    for expr in [
        "by",
        "BY",
        "b\"hi\"",
        "by.set(0, 1)",
        "by.swap(0, 1)",
        "BY.fill(0)",
        "by.to_ascii_uppercase()",
        "b\"hi\".to_ascii_lowercase()",
        "b\"hi\".fill(0)",
        "u.to_le_bytes()",
        "by.reverse()",
        "by.set(0, 1).swap(0, 1).to_ascii_lowercase()",
    ] {
        let got = labels(&mut c, expr);
        assert!(has(&got, &ASCII), "{expr}: {got:?}");
        assert!(has(&got, &UPDATES), "{expr}: {got:?}");
        assert!(has(&got, &["len", "reverse"]), "{expr}: {got:?}");
        assert!(lacks(&got, &["count_ones"]), "{expr}: {got:?}");
        for name in ASCII.into_iter().chain(UPDATES) {
            assert!(accepted(&mut c, &call(expr, name)), "{expr}.{name}");
        }
    }
    for expr in [
        "w",
        "W",
        "ps",
        "PS",
        "w.set(0, 1)",
        "ps.swap(0, 1)",
        "w.fill(1).reverse()",
        "[1, 2]",
        "by.chunks::<2>()",
    ] {
        let got = labels(&mut c, expr);
        assert!(has(&got, &UPDATES), "{expr}: {got:?}");
        assert!(has(&got, &["len", "reverse"]), "{expr}: {got:?}");
        assert!(lacks(&got, &ASCII), "{expr}: {got:?}");
        for name in UPDATES {
            assert!(accepted(&mut c, &call(expr, name)), "{expr}.{name}");
        }
        for name in ASCII {
            assert!(!accepted(&mut c, &call(expr, name)), "{expr}.{name}");
        }
    }
    c.close();
}

#[test]
fn hover_and_signature_help_describe_the_methods() {
    let mut c = Client::start();
    c.initialize();
    c.open(URI, SOURCE);
    for (marker, label, text) in [
        (
            "w.set",
            "fn set(self, index: u32, value: T) -> Self",
            "replaced by `value`",
        ),
        (
            "by.swap",
            "fn swap(self, i: u32, j: u32) -> Self",
            "exchanged",
        ),
        (
            "w.fill",
            "fn fill(self, value: T) -> Self",
            "every element set to `value`",
        ),
        ("by.is_ascii", "fn is_ascii(self) -> bool", "at most `0x7f`"),
        (
            "c.to_ascii_uppercase",
            "fn to_ascii_uppercase(self) -> Self",
            "mapped to `A..=Z`",
        ),
        (
            "by.to_ascii_lowercase",
            "fn to_ascii_lowercase(self) -> Self",
            "mapped to `a..=z`",
        ),
        (
            "c.eq_ignore_ascii_case",
            "fn eq_ignore_ascii_case(self, other: Self) -> bool",
            "different lengths give `false`",
        ),
        (
            "b\"hi\".set",
            "fn set(self, index: u32, value: T) -> Self",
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
    for (marker, label, params, active) in [
        ("w.set(", "fn set(index: u32, value: T) -> Self", 2, 0),
        ("w.set(0, ", "fn set(index: u32, value: T) -> Self", 2, 1),
        ("by.swap(", "fn swap(i: u32, j: u32) -> Self", 2, 0),
        ("by.swap(0, ", "fn swap(i: u32, j: u32) -> Self", 2, 1),
        ("w.fill(", "fn fill(value: T) -> Self", 1, 0),
        ("by.is_ascii(", "fn is_ascii() -> bool", 0, 0),
        (
            "c.to_ascii_uppercase(",
            "fn to_ascii_uppercase() -> Self",
            0,
            0,
        ),
        (
            "by.to_ascii_lowercase(",
            "fn to_ascii_lowercase() -> Self",
            0,
            0,
        ),
        (
            "c.eq_ignore_ascii_case(",
            "fn eq_ignore_ascii_case(other: Self) -> bool",
            1,
            0,
        ),
    ] {
        let offset = SOURCE.find(marker).unwrap() + marker.len();
        let help = c.result("textDocument/signatureHelp", at(URI, SOURCE, offset));
        let signature = &field(&help, "signatures").array().unwrap()[0];
        assert_eq!(field(signature, "label").str(), Some(label), "{marker}");
        assert_eq!(
            field(signature, "parameters").array().unwrap().len(),
            params,
            "{marker}"
        );
        assert_eq!(
            field(&help, "activeParameter").integer::<usize>(),
            Some(active),
            "{marker}"
        );
    }
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    c.close();
}

#[test]
fn inlay_hints_in_a_called_const_fn_compile_when_inserted() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut c = Client::start();
    c.initialize();
    c.open(URI, SOURCE);
    let got = hints(&mut c, SOURCE);
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    let named: Vec<(&str, &str)> = got
        .iter()
        .map(|(at, label)| (SOURCE[..*at].rsplit(' ').next().unwrap(), label.as_str()))
        .collect();
    assert_eq!(
        named,
        vec![
            ("put", ": [u16; 4]"),
            ("turn", ": [u8; 4]"),
            ("flat", ": [u16; 4]"),
            ("moved", ": [Point; 2]"),
            ("spot", ": [Point; 2]"),
            ("plain", ": bool"),
            ("same", ": bool"),
            ("up", ": u8"),
            ("low", ": [u8; 4]"),
            ("n", ": u32"),
            ("eq", ": bool"),
            ("chain", ": [u8; 4]"),
            ("seed", ": [u32; 2]"),
            ("pair", ": [u32; 2]"),
        ]
    );
    let mut annotated = SOURCE.to_owned();
    for (at, label) in got.iter().rev() {
        annotated.insert_str(*at, label);
    }
    recant_syntax::parse_checked(&annotated).unwrap_or_else(|e| panic!("{e:?}\n{annotated}"));
    c.open(URI, &annotated);
    assert!(hints(&mut c, &annotated).is_empty(), "{annotated}");
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{annotated}");
    c.close();
}

#[test]
fn invalid_receivers_get_no_inlay_hints() {
    let mut c = Client::start();
    c.initialize();
    for statement in [
        "u.is_ascii()",
        "x.is_ascii()",
        "s.to_ascii_uppercase()",
        "U16.to_ascii_lowercase()",
        "u.eq_ignore_ascii_case(u)",
        "w.is_ascii()",
        "w.to_ascii_uppercase()",
        "ps.to_ascii_lowercase()",
        "w.eq_ignore_ascii_case(w)",
        "65.is_ascii()",
        "u.set(0, 1)",
        "c.swap(0, 1)",
        "x.fill(1)",
    ] {
        let text = probed(statement);
        assert!(recant_syntax::parse_checked(&text).is_err(), "{statement}");
        c.open(URI, &text);
        let got = hints(&mut c, &text);
        let at = text.find("probe").unwrap() + "probe".len();
        assert!(
            got.iter().all(|(hint, _)| *hint != at),
            "{statement}: {got:?}"
        );
    }
    c.close();
}
