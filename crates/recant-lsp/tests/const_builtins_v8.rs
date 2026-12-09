#![doc = "Const built-ins v8 (T::BITS, skip, split_at and the ASCII character-class predicates) through the live language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///const-builtins-v8/main.rc";

const SOURCE: &str = r#"edition "2027"
struct Point { x: u32, y: u32 }
const C: u8 = 0x61
const U16: u16 = 0x61
const BY: [u8; 4] = [0x41, 0x62, 0x30, 0x20]
const W: [u16; 4] = [1, 2, 3, 4]
const PS: [Point; 3] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }, Point { x: 5, y: 6 }]
const fn f(c: u8, u: u32, x: word, s: i8, by: [u8; 4], w: [u16; 4], ps: [Point; 3]) -> u32 {
  let bits = u64::BITS
  let low = u8::BITS.trailing_zeros()
  let rest = w.skip::<1>()
  let all = by.skip::<0>()
  let tail = ps.skip::<2>()
  let halves = w.split_at::<1>()
  let pair = ps.split_at::<2>()
  let digit = c.is_ascii_digit()
  let alpha = by.is_ascii_alphabetic()
  let alnum = b"a1".is_ascii_alphanumeric()
  let hex = c.is_ascii_hexdigit()
  let upper = by.is_ascii_uppercase()
  let lower = b"hi".is_ascii_lowercase()
  let space = c.is_ascii_whitespace()
  let cut = b"hello".skip::<2>()
  let parts = b"hello".split_at::<2>()
  let chain = by.skip::<1>().to_ascii_uppercase()
  let seed = [1, 2, 3].skip::<1>()
  let (lo, hi) = w.split_at::<2>()
  u + bits + low + (rest[0] as u32) + (all[0] as u32) + tail[0].x + (halves.1[0] as u32) + pair.0[1].y + cut.len() + (parts.0[0] as u32) + (chain[0] as u32) + seed[0] + (lo[0] as u32) + (hi[1] as u32) + (s as u32) + x
}
out: u32
fn main() { out += f(C, 1, 2, 3, BY, W, PS) }
"#;

const TAIL: &str = "  u + bits + low";

const PREDICATES: [&str; 7] = [
    "is_ascii_digit",
    "is_ascii_alphabetic",
    "is_ascii_alphanumeric",
    "is_ascii_hexdigit",
    "is_ascii_uppercase",
    "is_ascii_lowercase",
    "is_ascii_whitespace",
];

const DIVIDERS: [&str; 2] = ["skip", "split_at"];

const INTEGERS: [(&str, u32); 8] = [
    ("u8", 8),
    ("i8", 8),
    ("u16", 16),
    ("i16", 16),
    ("u32", 32),
    ("i32", 32),
    ("u64", 64),
    ("i64", 64),
];

fn probed(statement: &str) -> String {
    SOURCE.replacen(TAIL, &format!("  let probe = {statement}\n{TAIL}"), 1)
}

fn completions(c: &mut Client, expr: &str, separator: &str) -> Vec<(String, String)> {
    let text = probed(&format!("{expr}{separator}"));
    let offset = text.find("  let probe = ").unwrap()
        + "  let probe = ".len()
        + expr.len()
        + separator.len();
    c.open(URI, &text);
    let items = c.result("textDocument/completion", at(URI, &text, offset));
    items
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
    completions(c, expr, ".")
        .into_iter()
        .map(|(label, _)| label)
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
        "skip" | "split_at" => format!("{expr}.{name}::<1>()"),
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

fn probe_hint(c: &mut Client, statement: &str) -> Option<String> {
    let text = probed(statement);
    c.open(URI, &text);
    let at = text.find("probe").unwrap() + "probe".len();
    hints(c, &text)
        .into_iter()
        .find(|(hint, _)| *hint == at)
        .map(|(_, label)| label)
}

#[test]
fn bits_completes_hovers_and_is_a_u32_receiver() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut c = Client::start();
    c.initialize();
    for (ty, width) in INTEGERS {
        let found = completions(&mut c, ty, "::");
        let bits: Vec<_> = found.iter().filter(|(label, _)| label == "BITS").collect();
        assert_eq!(bits.len(), 1, "{ty}: {found:?}");
        assert_eq!(bits[0].1, "const BITS: u32", "{ty}");
        let limit = format!("const MAX: {ty}");
        assert!(found.iter().any(|(_, detail)| *detail == limit), "{ty}");
        let only = completions(&mut c, &format!("{ty}::B"), "");
        let names: Vec<_> = only.iter().map(|(label, _)| label.as_str()).collect();
        assert_eq!(names, ["BITS", "BYTES"], "{ty}");

        let expr = format!("{ty}::BITS");
        let got = labels(&mut c, &expr);
        assert!(
            has(&got, &["count_ones", "ilog2", "is_power_of_two", "pow"]),
            "{expr}: {got:?}"
        );
        assert!(lacks(&got, &PREDICATES), "{expr}: {got:?}");
        assert!(lacks(&got, &DIVIDERS), "{expr}: {got:?}");
        assert!(
            lacks(&got, &["abs", "signum", "len", "is_ascii", "BITS"]),
            "{expr}: {got:?}"
        );
        for name in ["count_ones", "ilog2", "is_power_of_two", "trailing_zeros"] {
            assert!(accepted(&mut c, &call(&expr, name)), "{expr}.{name}");
        }
        for name in ["abs", "signum", "len", "is_ascii_digit"] {
            assert!(!accepted(&mut c, &call(&expr, name)), "{expr}.{name}");
        }

        let text = probed(&expr);
        c.open(URI, &text);
        let offset = text.find("  let probe = ").unwrap() + "  let probe = ".len() + ty.len() + 3;
        let hover = c.result("textDocument/hover", at(URI, &text, offset));
        let note = field(field(&hover, "contents"), "value").str().unwrap();
        let code = format!("```recant\nconst BITS: u32 = {width}\n```");
        assert!(note.contains(&code), "{ty}: {note}");
        assert!(
            note.contains(&format!("Bit width of the integer type `{ty}`")),
            "{ty}: {note}"
        );
        assert_eq!(probe_hint(&mut c, &expr).as_deref(), Some(": u32"), "{ty}");
        assert!(
            accepted(&mut c, &format!("{expr}\n  let typed: u32 = probe")),
            "{ty}"
        );
    }
    let boolean = completions(&mut c, "bool", "::");
    assert!(
        boolean.iter().all(|(label, _)| label != "BITS"),
        "{boolean:?}"
    );
    assert_eq!(probe_hint(&mut c, "bool::BITS"), None);
    for expr in ["bool::BITS", "u8::WIDTH"] {
        assert!(!accepted(&mut c, expr), "{expr}");
        let text = probed(expr);
        c.open(URI, &text);
        let offset = text.find("  let probe = ").unwrap() + "  let probe = ".len() + expr.len() - 1;
        assert_eq!(
            c.result("textDocument/hover", at(URI, &text, offset)),
            Json::Null,
            "{expr}"
        );
    }
    c.close();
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
        "by.skip::<1>().first()",
        "BY.skip::<2>().last()",
        "b\"hi\".skip::<1>().first()",
        "c.to_ascii_uppercase()",
    ] {
        let got = labels(&mut c, expr);
        assert!(has(&got, &PREDICATES), "{expr}: {got:?}");
        assert!(has(&got, &["count_ones", "is_ascii"]), "{expr}: {got:?}");
        assert!(lacks(&got, &DIVIDERS), "{expr}: {got:?}");
        for name in PREDICATES {
            assert!(accepted(&mut c, &call(expr, name)), "{expr}.{name}");
        }
        for name in DIVIDERS {
            assert!(!accepted(&mut c, &call(expr, name)), "{expr}.{name}");
        }
    }
    for expr in [
        "u",
        "x",
        "s",
        "65",
        "U16",
        "b\"hi\"[0]",
        "(c as u32)",
        "(c as i8)",
        "u64::BITS",
        "c.is_ascii_digit()",
        "by.is_ascii_alphabetic()",
        "w.first()",
        "w.skip::<1>().first()",
    ] {
        let got = labels(&mut c, expr);
        assert!(lacks(&got, &PREDICATES), "{expr}: {got:?}");
        assert!(lacks(&got, &DIVIDERS), "{expr}: {got:?}");
        for name in PREDICATES.into_iter().chain(DIVIDERS) {
            assert!(!accepted(&mut c, &call(expr, name)), "{expr}.{name}");
        }
    }
    for expr in [
        "by",
        "BY",
        "b\"hi\"",
        "by.skip::<1>()",
        "BY.skip::<0>()",
        "b\"hello\".skip::<2>()",
        "by.skip::<1>().to_ascii_uppercase()",
        "by.skip::<1>().skip::<1>()",
        "by.split_at::<2>().0",
        "by.split_at::<2>().1",
        "b\"hello\".split_at::<2>().0",
        "b\"hello\".split_at::<2>().1",
        "by.reverse().skip::<1>()",
    ] {
        let got = labels(&mut c, expr);
        assert!(has(&got, &PREDICATES), "{expr}: {got:?}");
        assert!(has(&got, &DIVIDERS), "{expr}: {got:?}");
        assert!(has(&got, &["len", "take", "is_ascii"]), "{expr}: {got:?}");
        assert!(lacks(&got, &["count_ones"]), "{expr}: {got:?}");
        for name in PREDICATES.into_iter().chain(DIVIDERS) {
            assert!(accepted(&mut c, &call(expr, name)), "{expr}.{name}");
        }
    }
    for expr in [
        "w",
        "W",
        "ps",
        "PS",
        "w.skip::<1>()",
        "ps.skip::<1>()",
        "w.split_at::<2>().0",
        "w.split_at::<2>().1",
        "[1, 2, 3]",
        "by.chunks::<2>()",
    ] {
        let got = labels(&mut c, expr);
        assert!(has(&got, &DIVIDERS), "{expr}: {got:?}");
        assert!(has(&got, &["len", "take"]), "{expr}: {got:?}");
        assert!(lacks(&got, &PREDICATES), "{expr}: {got:?}");
        assert!(lacks(&got, &["is_ascii"]), "{expr}: {got:?}");
        for name in DIVIDERS {
            assert!(accepted(&mut c, &call(expr, name)), "{expr}.{name}");
        }
        for name in PREDICATES {
            assert!(!accepted(&mut c, &call(expr, name)), "{expr}.{name}");
        }
    }
    for expr in [
        "w.split_at::<2>()",
        "b\"hello\".split_at::<2>()",
        "ps.split_at::<1>()",
    ] {
        let got = labels(&mut c, expr);
        assert!(lacks(&got, &PREDICATES), "{expr}: {got:?}");
        assert!(lacks(&got, &DIVIDERS), "{expr}: {got:?}");
        assert!(lacks(&got, &["len", "count_ones"]), "{expr}: {got:?}");
        for name in ["len", "skip", "is_ascii_digit"] {
            assert!(!accepted(&mut c, &call(expr, name)), "{expr}.{name}");
        }
    }
    let got = labels(&mut c, "halves");
    assert!(got.is_empty(), "halves: {got:?}");
    assert!(!accepted(&mut c, "halves.len()"));
    for expr in ["halves.0", "pair.1"] {
        let got = labels(&mut c, expr);
        assert!(has(&got, &["len", "skip"]), "{expr}: {got:?}");
        assert!(accepted(&mut c, &format!("{expr}.len()")), "{expr}");
    }
    for expr in ["(halves.0)", "(w.split_at::<1>()).1"] {
        let got = labels(&mut c, expr);
        assert!(
            has(&got, &["len", "skip"]) || got.is_empty(),
            "{expr}: {got:?}"
        );
        assert!(accepted(&mut c, &format!("{expr}.len()")), "{expr}");
    }
    for expr in [
        "ps.skip::<1>().first()",
        "PS.skip::<2>().last()",
        "ps.skip::<1>()[0]",
    ] {
        let got = labels(&mut c, expr);
        assert_eq!(got, vec!["x".to_owned(), "y".to_owned()], "{expr}");
        assert!(accepted(&mut c, &format!("{expr}.x")), "{expr}");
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
            "w.skip",
            "fn skip::<K>(self) -> [T; N - K]",
            "an array needs `K < N`",
        ),
        (
            "b\"hello\".skip",
            "fn skip::<K>(self) -> [T; N - K]",
            "a byte string needs `K <= N`",
        ),
        (
            "ps.split_at",
            "fn split_at::<K>(self) -> ([T; K], [T; N - K])",
            "an array needs `1 <= K < N`",
        ),
        (
            "c.is_ascii_digit",
            "fn is_ascii_digit(self) -> bool",
            "decimal digit `0..=9`",
        ),
        (
            "by.is_ascii_alphabetic",
            "fn is_ascii_alphabetic(self) -> bool",
            "a letter `A..=Z` or `a..=z`",
        ),
        (
            "b\"a1\".is_ascii_alphanumeric",
            "fn is_ascii_alphanumeric(self) -> bool",
            "a letter or a decimal digit",
        ),
        (
            "c.is_ascii_hexdigit",
            "fn is_ascii_hexdigit(self) -> bool",
            "`0..=9`, `A..=F` or `a..=f`",
        ),
        (
            "by.is_ascii_uppercase",
            "fn is_ascii_uppercase(self) -> bool",
            "an uppercase letter `A..=Z`",
        ),
        (
            "b\"hi\".is_ascii_lowercase",
            "fn is_ascii_lowercase(self) -> bool",
            "a lowercase letter `a..=z`",
        ),
        (
            "c.is_ascii_whitespace",
            "fn is_ascii_whitespace(self) -> bool",
            "the vertical tab `0x0B` is not whitespace",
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
    for (marker, label, params) in [
        ("w.skip::<", "fn skip::<K: u32>(self) -> [T; N - K]", 1),
        ("by.skip::<", "fn skip::<K: u32>(self) -> [T; N - K]", 1),
        (
            "ps.split_at::<",
            "fn split_at::<K: u32>(self) -> ([T; K], [T; N - K])",
            1,
        ),
        (
            "b\"hello\".split_at::<",
            "fn split_at::<K: u32>(self) -> ([T; K], [T; N - K])",
            1,
        ),
        ("w.skip::<1>(", "fn skip::<K>() -> [T; N - K]", 0),
        (
            "ps.split_at::<2>(",
            "fn split_at::<K>() -> ([T; K], [T; N - K])",
            0,
        ),
        ("c.is_ascii_digit(", "fn is_ascii_digit() -> bool", 0),
        (
            "by.is_ascii_alphabetic(",
            "fn is_ascii_alphabetic() -> bool",
            0,
        ),
        (
            "b\"a1\".is_ascii_alphanumeric(",
            "fn is_ascii_alphanumeric() -> bool",
            0,
        ),
        ("c.is_ascii_hexdigit(", "fn is_ascii_hexdigit() -> bool", 0),
        (
            "by.is_ascii_uppercase(",
            "fn is_ascii_uppercase() -> bool",
            0,
        ),
        (
            "b\"hi\".is_ascii_lowercase(",
            "fn is_ascii_lowercase() -> bool",
            0,
        ),
        (
            "c.is_ascii_whitespace(",
            "fn is_ascii_whitespace() -> bool",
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
            Some(0),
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
            ("bits", ": u32"),
            ("low", ": u32"),
            ("rest", ": [u16; 3]"),
            ("all", ": [u8; 4]"),
            ("tail", ": [Point; 1]"),
            ("halves", ": ([u16; 1], [u16; 3])"),
            ("pair", ": ([Point; 2], [Point; 1])"),
            ("digit", ": bool"),
            ("alpha", ": bool"),
            ("alnum", ": bool"),
            ("hex", ": bool"),
            ("upper", ": bool"),
            ("lower", ": bool"),
            ("space", ": bool"),
            ("parts", ": ([u8; 2], [u8; 3])"),
            ("chain", ": [u8; 3]"),
            ("seed", ": [u32; 2]"),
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
fn hints_follow_the_compiler_on_every_split_point() {
    let mut c = Client::start();
    c.initialize();
    for (statement, hint) in [
        ("w.skip::<0>()", Some(": [u16; 4]")),
        ("w.skip::<3>()", Some(": [u16; 1]")),
        ("ps.skip::<1>()", Some(": [Point; 2]")),
        ("w.split_at::<1>()", Some(": ([u16; 1], [u16; 3])")),
        ("w.split_at::<3>()", Some(": ([u16; 3], [u16; 1])")),
        ("by.split_at::<2>()", Some(": ([u8; 2], [u8; 2])")),
        ("w.skip::<1>().skip::<1>()", Some(": [u16; 2]")),
        (
            "w.skip::<1>().split_at::<1>()",
            Some(": ([u16; 1], [u16; 2])"),
        ),
        ("by.skip::<1>().is_ascii_digit()", Some(": bool")),
        ("b\"hello\".skip::<2>().is_ascii_lowercase()", None),
        ("b\"hello\"[0].count_ones()", Some(": u32")),
        ("b\"hello\".skip::<2>()", None),
        ("b\"hello\".skip::<5>()", None),
        ("b\"hello\".split_at::<0>()", None),
        ("b\"hello\".split_at::<5>()", None),
    ] {
        assert!(accepted(&mut c, statement), "{statement}");
        assert_eq!(
            probe_hint(&mut c, statement).as_deref(),
            hint,
            "{statement}"
        );
        if let Some(hint) = hint {
            let text = probed(statement).replacen("let probe", &format!("let probe{hint}"), 1);
            recant_syntax::parse_checked(&text).unwrap_or_else(|e| panic!("{statement}: {e:?}"));
        }
    }
    for statement in [
        "w.skip::<4>()",
        "w.skip::<5>()",
        "ps.skip::<3>()",
        "w.split_at::<0>()",
        "w.split_at::<4>()",
        "w.split_at::<9>()",
        "ps.split_at::<3>()",
        "b\"hello\".skip::<6>()",
        "b\"hello\".split_at::<6>()",
        "u.skip::<1>()",
        "c.split_at::<1>()",
        "w.skip()",
        "w.split_at::<1, 2>()",
    ] {
        assert!(!accepted(&mut c, statement), "{statement}");
        assert_eq!(probe_hint(&mut c, statement), None, "{statement}");
    }
    c.close();
}

#[test]
fn invalid_receivers_get_no_inlay_hints() {
    let mut c = Client::start();
    c.initialize();
    for name in PREDICATES {
        for receiver in ["c", "C", "by", "BY", "b\"hi\"", "by.first()", "(u as u8)"] {
            let statement = call(receiver, name);
            assert!(accepted(&mut c, &statement), "{statement}");
            let hint = probe_hint(&mut c, &statement);
            assert_eq!(hint.as_deref(), Some(": bool"), "{statement}");
        }
        for receiver in [
            "u",
            "x",
            "s",
            "U16",
            "65",
            "b\"hi\"[0]",
            "w",
            "ps",
            "u64::BITS",
            "(c as i8)",
        ] {
            let statement = call(receiver, name);
            assert!(!accepted(&mut c, &statement), "{statement}");
            assert_eq!(probe_hint(&mut c, &statement), None, "{statement}");
        }
    }
    c.close();
}
