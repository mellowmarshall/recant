#![doc = "Sound scalar, method, and index inlay hints, limit hovers, word and parenthesized receivers, and turbofish clamping over stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///lsp-v10/main.rc";

const HINTS: &str = r#"edition "2027"
struct Point { x: u32, y: u32 }
const fn k(x: u16) -> u16 { x }
const fn f(h: u16, y: i32, u: u32, a: [u8; 4], g: [[u8; 2]; 2], q: [u16; 4], ok: bool, p: Point) -> u32 {
  let s8: i8 = 1
  let s16: i16 = 1
  let s64: i64 = 1
  let neg = -1
  let negs = [-1, 2]
  let pair = (-1, 2)
  let grid = [[-1, 2], [3, 4]]
  let group = (-1)
  let wide = 0x1_0000_0000
  let pick = if ok { 1 } else { 2 }
  let diff = 5 - 3
  let peer = [-1, 2 as i32]
  let lead = [2 as i16, -1]
  let mix = (-1 as i8, 2)
  let sat = h.saturating_sub(1)
  let mid = y.midpoint(-1)
  let abs = y.abs()
  let wn = y.wrapping_neg()
  let lz = y.leading_zeros()
  let lo = u.leading_ones()
  let lg = u.ilog10()
  let n = a.len()
  let mo = u.is_multiple_of(4)
  let pw = u.is_power_of_two()
  let so = a.is_sorted()
  let has = a.contains(1)
  let d32 = y.abs_diff(0)
  let d16 = s16.abs_diff(0)
  let d8 = s8.abs_diff(0)
  let d64 = s64.abs_diff(0)
  let chain = h.wrapping_add(1).saturating_mul(2)
  let bytes = h.wrapping_add(1).to_le_bytes()
  let smin = y.min(0)
  let amin = a.min()
  let first = a.first()
  let total = a.sum()
  let prod = q.product()
  let item = a[0]
  let row = g[0]
  let cell = g[0][1]
  let pow = q[0].pow(2)
  let byte = b"hi"[0]
  let lit = 5.min(h)
  let plus = a[0] + 1
  let both = h.wrapping_add(1) + h
  let eq = u == 1
  let not = !ok
  let top = u8::MAX
  let low = [i8::MIN, 1]
  let made = u16::from_le_bytes(h.to_le_bytes())
  let called = k(h) + 1
  let field = p.x + 1
  u
}
out: u32
fn main() { out += 1 }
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
fn every_const_let_hint_is_exact_and_compiles_when_inserted() {
    recant_syntax::parse_checked(HINTS).unwrap();
    let mut c = Client::start();
    c.initialize();
    c.open(URI, HINTS);
    let got = hints(&mut c, HINTS);
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    let named: Vec<(&str, &str)> = got
        .iter()
        .map(|(at, label)| (HINTS[..*at].rsplit(' ').next().unwrap(), label.as_str()))
        .collect();
    let expected = [
        ("peer", ": [i32; 2]"),
        ("lead", ": [i16; 2]"),
        ("mix", ": (i8, u32)"),
        ("sat", ": u16"),
        ("mid", ": i32"),
        ("abs", ": i32"),
        ("wn", ": i32"),
        ("lz", ": u32"),
        ("lo", ": u32"),
        ("lg", ": u32"),
        ("n", ": u32"),
        ("mo", ": bool"),
        ("pw", ": bool"),
        ("so", ": bool"),
        ("has", ": bool"),
        ("d32", ": u32"),
        ("d16", ": u16"),
        ("d8", ": u8"),
        ("d64", ": u64"),
        ("chain", ": u16"),
        ("bytes", ": [u8; 2]"),
        ("smin", ": i32"),
        ("amin", ": u8"),
        ("first", ": u8"),
        ("total", ": u8"),
        ("prod", ": u16"),
        ("item", ": u8"),
        ("row", ": [u8; 2]"),
        ("cell", ": u8"),
        ("pow", ": u16"),
        ("byte", ": u8"),
        ("lit", ": u16"),
        ("plus", ": u8"),
        ("both", ": u16"),
        ("eq", ": bool"),
        ("not", ": bool"),
        ("top", ": u8"),
        ("low", ": [i8; 2]"),
        ("made", ": u16"),
        ("called", ": u16"),
        ("field", ": u32"),
    ];
    assert_eq!(named, expected.to_vec());
    for silent in [
        "neg", "negs", "pair", "grid", "group", "wide", "pick", "diff",
    ] {
        assert!(named.iter().all(|(name, _)| *name != silent), "{silent}");
    }
    let mut annotated = HINTS.to_owned();
    for (at, label) in got.iter().rev() {
        annotated.insert_str(*at, label);
    }
    recant_syntax::parse_checked(&annotated).unwrap_or_else(|e| panic!("{e:?}\n{annotated}"));
    c.open(URI, &annotated);
    assert!(hints(&mut c, &annotated).is_empty(), "{annotated}");
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{annotated}");
    for (at, label) in &got {
        let mut single = HINTS.to_owned();
        single.insert_str(*at, label);
        c.open(URI, &single);
        hints(&mut c, &single);
        assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{label}: {single}");
    }
    c.close();
}

const LIMITS: [(&str, &str, &str); 8] = [
    ("u8", "0", "255"),
    ("i8", "-128", "127"),
    ("u16", "0", "65535"),
    ("i16", "-32768", "32767"),
    ("u32", "0", "4294967295"),
    ("i32", "-2147483648", "2147483647"),
    ("u64", "0", "18446744073709551615"),
    ("i64", "-9223372036854775808", "9223372036854775807"),
];

fn hover(c: &mut Client, text: &str, marker: &str) -> Json {
    let offset = text.find(marker).unwrap_or_else(|| panic!("{marker}")) + marker.len() - 1;
    c.result("textDocument/hover", at(URI, text, offset))
}

#[test]
fn integer_limits_hover_with_exact_values() {
    let mut body = String::new();
    for (ty, _, _) in LIMITS {
        body.push_str(&format!(
            "  let lo_{ty} = {ty}::MIN\n  let hi_{ty} = {ty}::MAX\n"
        ));
    }
    let text = format!(
        "edition \"2027\"\nconst fn f(u: u32) -> u32 {{\n{body}  u\n}}\nout: u32\nfn main() {{ out += f(1) }}\n"
    );
    recant_syntax::parse_checked(&text).unwrap();
    let mut c = Client::start();
    c.initialize();
    c.open(URI, &text);
    for (ty, min, max) in LIMITS {
        for (name, value) in [("MIN", min), ("MAX", max)] {
            let got = hover(&mut c, &text, &format!("{ty}::{name}"));
            let contents = field(&got, "contents");
            assert_eq!(field(contents, "kind").str(), Some("markdown"));
            let note = field(contents, "value").str().unwrap();
            let code = format!("```recant\nconst {name}: {ty} = {value}\n```");
            assert!(note.contains(&code), "{ty}::{name}: {note}");
            assert!(note.starts_with("**built-in const limit**"), "{note}");
        }
    }
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    let bad = "edition \"2027\"\nconst fn f(u: u32) -> u32 {\n  let a = bool::MIN\n  let b = word::MIN\n  let c = u8::FOO\n  u\n}\nout: u32\nfn main() { out += f(1) }\n";
    c.open(URI, bad);
    for marker in ["bool::MIN", "word::MIN", "u8::FOO"] {
        assert_eq!(hover(&mut c, bad, marker), Json::Null, "{marker}");
    }
    c.close();
}

const RECEIVERS: &str = r#"edition "2027"
struct Point { x: u32, y: u32 }
const ORIGIN = Point { x: 0, y: 0 }
const fn f(x: word, u: u32, s: i32, p: Point, a: [u32; 4]) -> u32 {
  let q = Point { x: 1, y: 2 }
  u
}
out: u32
fn main() { out += f(1, 2, 3, Point { x: 4, y: 5 }, [1, 2, 3, 4]) }
"#;

const TAIL: &str = "  u\n}";

fn probed(statement: &str) -> String {
    RECEIVERS.replacen(TAIL, &format!("  let probe = {statement}\n{TAIL}"), 1)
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
    c.diagnostics[URI] == Json::Array(vec![])
}

const WORD_ONLY: [&str; 3] = ["div_ceil", "next_multiple_of", "is_multiple_of"];
const UNSIGNED_ONLY: [&str; 3] = ["is_power_of_two", "next_power_of_two", "ilog2"];
const SIGNED_ONLY: [&str; 2] = ["abs", "signum"];

#[test]
fn word_receiver_completions_match_compiler_acceptance() {
    let mut c = Client::start();
    c.initialize();
    assert!(accepted(&mut c, "u"));
    let word = labels(&mut c, "x");
    let unsigned = labels(&mut c, "u");
    let signed = labels(&mut c, "s");
    for name in WORD_ONLY {
        let call = format!("{name}(2)");
        assert!(word.iter().any(|l| l == name), "{name}: {word:?}");
        assert!(unsigned.iter().any(|l| l == name), "{name}: {unsigned:?}");
        assert!(signed.iter().all(|l| l != name), "{name}: {signed:?}");
        assert!(accepted(&mut c, &format!("x.{call}")), "{name}");
        assert!(accepted(&mut c, &format!("u.{call}")), "{name}");
        assert!(!accepted(&mut c, &format!("s.{call}")), "{name}");
    }
    for name in UNSIGNED_ONLY {
        assert!(word.iter().all(|l| l != name), "{name}: {word:?}");
        assert!(unsigned.iter().any(|l| l == name), "{name}: {unsigned:?}");
        assert!(!accepted(&mut c, &format!("x.{name}()")), "{name}");
        assert!(accepted(&mut c, &format!("u.{name}()")), "{name}");
    }
    for name in SIGNED_ONLY {
        assert!(word.iter().all(|l| l != name), "{name}: {word:?}");
        assert!(signed.iter().any(|l| l == name), "{name}: {signed:?}");
        assert!(!accepted(&mut c, &format!("x.{name}()")), "{name}");
        assert!(accepted(&mut c, &format!("s.{name}()")), "{name}");
    }
    for name in ["count_ones", "wrapping_add", "midpoint", "to_le_bytes"] {
        assert!(word.iter().any(|l| l == name), "{name}: {word:?}");
    }
    assert!(word.iter().all(|l| l != "len" && l != "sort"), "{word:?}");
    c.close();
}

#[test]
fn parenthesized_struct_receivers_complete_fields() {
    let mut c = Client::start();
    c.initialize();
    for expr in [
        "p",
        "(p)",
        "((p))",
        "(q)",
        "((q))",
        "(ORIGIN)",
        "((ORIGIN))",
    ] {
        assert_eq!(labels(&mut c, expr), ["x", "y"], "{expr}");
    }
    assert!(accepted(&mut c, "(p).x + ((q)).y + (ORIGIN).x"));
    let scalar = labels(&mut c, "(u)");
    assert!(scalar.iter().any(|l| l == "count_ones"), "{scalar:?}");
    assert!(scalar.iter().all(|l| l != "x" && l != "y"), "{scalar:?}");
    let array = labels(&mut c, "((a))");
    assert!(array.iter().any(|l| l == "len"), "{array:?}");
    assert!(array.iter().all(|l| l != "x"), "{array:?}");
    for expr in ["(u + p)", "(p, u)", "(p))"] {
        let got = labels(&mut c, expr);
        assert!(got.iter().all(|l| l != "x" && l != "y"), "{expr}: {got:?}");
    }
    c.close();
}

#[test]
fn mixed_array_and_indexed_field_hints_compile_when_evaluated() {
    let source = r#"edition "2027"
struct Inner { a: u16, b: u8 }
struct Boxed { x: u32, inner: Inner, bytes: [u8; 2] }
const C300 = 300
const fn check(b8: u8, ps: [Boxed; 2]) -> u32 {
  let bad_u8_neg = [-1, 2 as u8]
  let bad_u16_neg = [-1, 2 as u16, 3]
  let bad_u32_neg = [-2, 2 as u32]
  let bad_u8_hi = [2 as u8, 300]
  let bad_i8_hi = [2 as i8, 200]
  let bad_i8_lo = [-129, 1 as i8]
  let bad_max_neg = [u8::MAX, -1]
  let bad_neg_max = [-1, u8::MAX]
  let bad_max_hi = [u8::MAX, 256]
  let bad_arith = [0 - 1, 2 as u8]
  let bad_const = [2 as u8, C300]
  let bad_param_neg = [-1, b8]
  let bad_param_hi = [b8, 256]
  let bad_paren = [(-1), 2 as u8]
  let ok_u8 = [1, 2 as u8]
  let ok_i8 = [-128, 127 as i8]
  let ok_paren = [(-1), 2 as i8]
  let idx_field = ps[0].x
  let idx_nested = ps[0].inner
  let idx_deep = ps[0].inner.a
  let idx_arr = ps[0].bytes
  idx_field + (idx_deep as u32) + (idx_arr[0] as u32) + (idx_nested.b as u32)
}
const CHECK: u32 = check(
  1 as u8,
  [
    Boxed { x: 1, inner: Inner { a: 2 as u16, b: 3 as u8 }, bytes: [4 as u8, 5 as u8] },
    Boxed { x: 6, inner: Inner { a: 7 as u16, b: 8 as u8 }, bytes: [9 as u8, 10 as u8] },
  ],
)
out: u32
fn main() { out += CHECK }
"#;
    recant_syntax::parse_checked(source).unwrap();
    let mut c = Client::start();
    c.initialize();
    c.open(URI, source);
    let got = hints(&mut c, source);
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    let named: Vec<(&str, &str)> = got
        .iter()
        .map(|(at, label)| (source[..*at].rsplit(' ').next().unwrap(), label.as_str()))
        .collect();
    assert_eq!(
        named,
        vec![
            ("ok_u8", ": [u8; 2]"),
            ("ok_i8", ": [i8; 2]"),
            ("ok_paren", ": [i8; 2]"),
            ("idx_field", ": u32"),
            ("idx_nested", ": Inner"),
            ("idx_deep", ": u16"),
            ("idx_arr", ": [u8; 2]"),
        ]
    );
    let mut annotated = source.to_owned();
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
fn parenthesized_nested_field_chains_complete_fields() {
    let mut c = Client::start();
    c.initialize();
    for expr in [
        "p.inner",
        "(p.inner)",
        "((p.inner))",
        "((p).inner)",
        "((p)).inner",
        "(((p).inner))",
        "(ps[0]).inner",
        "((ps[0]).inner)",
    ] {
        let text = format!(
            "edition \"2027\"\nstruct Inner {{ a: u32, b: u32 }}\nstruct Outer {{ inner: Inner }}\nconst fn probe(p: Outer, ps: [Outer; 2]) -> u32 {{\n  let z = {expr}.\n  0\n}}\nout: u32\nfn main() {{ out += 1 }}\n"
        );
        let needle = format!("{expr}.");
        let offset = text.find(&needle).unwrap() + needle.len();
        c.open(URI, &text);
        let got: Vec<String> = c
            .result("textDocument/completion", at(URI, &text, offset))
            .array()
            .unwrap()
            .iter()
            .map(|item| field(item, "label").str().unwrap().to_owned())
            .collect();
        assert_eq!(got, ["a", "b"], "{expr}");
    }
    for bad in ["((p)", "(p))", "((p + p)).inner"] {
        let text = format!(
            "edition \"2027\"\nstruct Inner {{ a: u32, b: u32 }}\nstruct Outer {{ inner: Inner }}\nconst fn probe(p: Outer) -> u32 {{\n  let z = {bad}.\n  0\n}}\nout: u32\nfn main() {{ out += 1 }}\n"
        );
        let needle = format!("{bad}.");
        let offset = text.find(&needle).unwrap() + needle.len();
        c.open(URI, &text);
        let got: Vec<String> = c
            .result("textDocument/completion", at(URI, &text, offset))
            .array()
            .unwrap()
            .iter()
            .map(|item| field(item, "label").str().unwrap().to_owned())
            .collect();
        assert!(
            got.iter().all(|l| l != "a" && l != "b" && l != "inner"),
            "{bad}: {got:?}"
        );
    }
    c.close();
}

#[test]
fn turbofish_active_parameter_stays_in_bounds() {
    let mut c = Client::start();
    c.initialize();
    for (typed, active, count) in [
        ("a.slice::<", 0, 2),
        ("a.slice::<1, ", 1, 2),
        ("a.slice::<1, 2, ", 1, 2),
        ("a.slice::<1, 2, 3, 4, ", 1, 2),
        ("a.take::<1, 2, ", 0, 1),
        ("a.chunks::<1, 2, 3, ", 0, 1),
    ] {
        let text = probed(typed);
        let offset = text.find(typed).unwrap() + typed.len();
        c.open(URI, &text);
        let help = c.result("textDocument/signatureHelp", at(URI, &text, offset));
        let signature = &field(&help, "signatures").array().unwrap()[0];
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
    c.close();
}
