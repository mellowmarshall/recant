#![doc = "T::BYTES, overflowing and carry/borrow methods, multi-index and tuple-index receivers, bool sorts, and type-alias receivers over stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///lsp-v13/main.rc";

const SOURCE: &str = r#"edition "2027"
struct Holder { items: [[u8; 2]; 2], n: u32 }
type Row = [u8; 2]
type Grid = [[u8; 2]; 2]
type Rows = [Row; 2]
type Deep = Rows
type Pair = (Row, i16)
const GRID: [[u8; 2]; 2] = [[1, 2], [3, 4]]
const PAIR: ([u8; 3], u32) = ([1, 2, 3], 7)
const fn probe(grid: [[u8; 2]; 2], pair: ([u8; 3], i32), rows: [([u8; 2], i64); 2], p: Holder, a: u8, s: i16, flag: bool) -> u32 {
  a as u32
}
const fn aliased(gr: Grid, rs: Rows, dp: Deep, pa: Pair) -> u32 {
  7
}
const R: u32 = probe(GRID, ([1, 2, 3], 7), [([1, 2], 3), ([4, 5], 6)], Holder { items: GRID, n: 1 }, 1, 2, true) + aliased(GRID, GRID, GRID, ([1, 2], 3))
out: u32
fn main() { out += R }
"#;

const TAIL: &str = "  a as u32\n}";
const ALIASED: &str = "  7\n}";
const NONE: [&str; 0] = [];
const SEQUENCE: [&str; 5] = ["len", "set", "swap", "fill", "first"];
const ASCII: [&str; 2] = ["is_ascii", "to_ascii_uppercase"];
const OVERFLOWING: [&str; 4] = [
    "overflowing_add",
    "overflowing_sub",
    "overflowing_mul",
    "overflowing_neg",
];
const CARRYING: [&str; 2] = ["carrying_add", "borrowing_sub"];
const INTEGERS: [(&str, u32); 8] = [
    ("u8", 1),
    ("i8", 1),
    ("u16", 2),
    ("i16", 2),
    ("u32", 4),
    ("i32", 4),
    ("u64", 8),
    ("i64", 8),
];

fn probed(lets: &str) -> String {
    let tail = if lets.contains("let alias") {
        ALIASED
    } else {
        TAIL
    };
    SOURCE.replacen(tail, &format!("{lets}{tail}"), 1)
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

fn array(got: &[String]) -> bool {
    has(got, &SEQUENCE) && lacks(got, &["count_ones"]) && lacks(got, &OVERFLOWING)
}

fn unsigned(got: &[String]) -> bool {
    has(got, &["count_ones", "ilog2"])
        && has(got, &OVERFLOWING)
        && has(got, &CARRYING)
        && lacks(got, &["abs", "signum", "len"])
}

fn signed(got: &[String]) -> bool {
    has(got, &["count_ones", "abs", "signum"])
        && has(got, &OVERFLOWING)
        && lacks(got, &CARRYING)
        && lacks(got, &["ilog2", "len"])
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

#[test]
fn byte_widths_complete_hover_and_receive_u32_methods() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut c = Client::start();
    c.initialize();
    for (ty, bytes) in INTEGERS {
        let line = format!("  let probe = {ty}::");
        let text = probed(&format!("{line}\n"));
        c.open(URI, &text);
        let offset = text.find(&line).unwrap() + line.len();
        let items = c.result("textDocument/completion", at(URI, &text, offset));
        let found = items.array().unwrap().iter().any(|item| {
            field(item, "label").str() == Some("BYTES")
                && field(item, "detail").str() == Some("const BYTES: u32")
        });
        assert!(found, "{ty}: {items:?}");
        let text = probed(&format!("  let probe = {ty}::BYTES\n"));
        c.open(URI, &text);
        let note = hover(&mut c, &text, text.find("BYTES\n").unwrap()).unwrap();
        assert!(
            note.contains(&format!("const BYTES: u32 = {bytes}\n")),
            "{note}"
        );
        assert!(note.contains(&format!("Byte width of the integer type `{ty}`")));
        let got = labels(&mut c, &format!("{ty}::BYTES"));
        assert!(unsigned(&got), "{ty}::BYTES: {got:?}");
        assert_eq!(got, labels(&mut c, &format!("{ty}::BITS")), "{ty}");
        assert!(accepted(&mut c, &format!("{ty}::BYTES.count_ones()")));
    }
    let line = "  let probe = bool::";
    let text = probed(&format!("{line}\n"));
    c.open(URI, &text);
    let offset = text.find(line).unwrap() + line.len();
    let items = c.result("textDocument/completion", at(URI, &text, offset));
    assert_eq!(items, Json::Array(vec![]));
    assert_eq!(labels(&mut c, "bool::BYTES"), NONE);
    assert!(!accepted(&mut c, "bool::BYTES"));
    evaluated(
        &mut c,
        &[
            ("let wide = u64::BYTES", ": u32"),
            ("let narrow = i8::BYTES", ": u32"),
            ("let ones = u16::BYTES.count_ones()", ": u32"),
        ],
    );
    c.close();
}

#[test]
fn overflowing_methods_follow_the_receiver_signedness() {
    let mut c = Client::start();
    c.initialize();
    for (ty, _) in INTEGERS {
        let expr = format!("(3 as {ty})");
        let got = completions(&mut c, "probe", &expr);
        let names: Vec<String> = got.iter().map(|(label, _)| label.clone()).collect();
        assert!(has(&names, &OVERFLOWING), "{ty}: {names:?}");
        assert_eq!(has(&names, &CARRYING), ty.starts_with('u'), "{ty}");
        assert_eq!(lacks(&names, &CARRYING), ty.starts_with('i'), "{ty}");
        for (label, detail) in &got {
            let call = match label.as_str() {
                "overflowing_neg" => format!("{expr}.{label}()"),
                "overflowing_add" | "overflowing_sub" | "overflowing_mul" => {
                    format!("{expr}.{label}({expr})")
                }
                "carrying_add" | "borrowing_sub" => format!("{expr}.{label}({expr}, flag)"),
                _ => continue,
            };
            assert!(detail.ends_with("-> (Self, bool)"), "{detail}");
            assert!(accepted(&mut c, &call), "{call}");
            let low = labels(&mut c, &format!("{call}.0"));
            assert_eq!(low, labels(&mut c, &expr), "{call}.0");
            assert_eq!(labels(&mut c, &format!("{call}.1")), NONE, "{call}.1");
            assert!(accepted(&mut c, &format!("{call}.0.count_ones()")));
            assert!(!accepted(&mut c, &format!("{call}.1.count_ones()")));
            assert!(!accepted(&mut c, &format!("{call}.len()")));
            assert_eq!(labels(&mut c, &call), NONE, "{call}");
        }
        if ty.starts_with('i') {
            for name in CARRYING {
                let call = format!("{expr}.{name}({expr}, flag)");
                assert!(!accepted(&mut c, &call), "{call}");
                assert_eq!(labels(&mut c, &format!("{call}.0")), NONE, "{call}");
            }
        }
    }
    let got = labels(&mut c, "flag");
    assert!(
        lacks(&got, &OVERFLOWING) && lacks(&got, &CARRYING),
        "{got:?}"
    );
    for name in OVERFLOWING.iter().chain(&CARRYING) {
        let args = match *name {
            "overflowing_neg" => "",
            "carrying_add" | "borrowing_sub" => "flag, flag",
            _ => "flag",
        };
        assert!(!accepted(&mut c, &format!("flag.{name}({args})")), "{name}");
    }
    let untyped = labels(&mut c, "7");
    assert!(unsigned(&untyped), "{untyped:?}");
    assert!(unsigned(&labels(&mut c, "7.overflowing_add(1).0")));
    assert_eq!(labels(&mut c, "7.carrying_add(1, true).1"), NONE);
    assert!(accepted(&mut c, "7.carrying_add(1, true).0.count_ones()"));
    c.close();
}

#[test]
fn overflowing_methods_hover_and_show_signature_help() {
    let mut c = Client::start();
    c.initialize();
    for (name, label, params) in [
        ("overflowing_add", "(rhs: Self) -> (Self, bool)", 1),
        ("overflowing_sub", "(rhs: Self) -> (Self, bool)", 1),
        ("overflowing_mul", "(rhs: Self) -> (Self, bool)", 1),
        ("overflowing_neg", "() -> (Self, bool)", 0),
        (
            "carrying_add",
            "(rhs: Self, carry: bool) -> (Self, bool)",
            2,
        ),
        (
            "borrowing_sub",
            "(rhs: Self, borrow: bool) -> (Self, bool)",
            2,
        ),
    ] {
        let args = ["", "a", "a, flag"][params];
        let call = format!("a.{name}({args})");
        let text = probed(&format!("  let probe = {call}\n"));
        recant_syntax::parse_checked(&text).unwrap_or_else(|e| panic!("{call}: {e:?}"));
        c.open(URI, &text);
        let start = text.find(&call).unwrap();
        let note = hover(&mut c, &text, start + 2).unwrap();
        assert!(note.contains("built-in const method"), "{note}");
        assert!(note.contains(&format!("fn {name}(self")), "{note}");
        assert!(note.contains("-> (Self, bool)"), "{note}");
        let open = start + 2 + name.len() + 1;
        let (shown, active) = signature(&mut c, &text, open).unwrap();
        assert_eq!(shown, format!("fn {name}{label}"));
        assert_eq!(active, 0);
        if params == 2 {
            let (_, active) = signature(&mut c, &text, open + "a, ".len()).unwrap();
            assert_eq!(active, 1);
        }
    }
    c.close();
}

#[test]
fn overflowing_results_hint_sound_pairs() {
    let mut c = Client::start();
    c.initialize();
    evaluated(
        &mut c,
        &[
            ("let sum = a.overflowing_add(a)", ": (u8, bool)"),
            ("let diff = s.overflowing_sub(s)", ": (i16, bool)"),
            ("let product = a.overflowing_mul(3)", ": (u8, bool)"),
            ("let negated = s.overflowing_neg()", ": (i16, bool)"),
            ("let carried = a.carrying_add(a, flag)", ": (u8, bool)"),
            ("let borrowed = a.borrowing_sub(1, true)", ": (u8, bool)"),
            ("let low = a.overflowing_add(a).0", ": u8"),
            ("let high = a.overflowing_add(a).1", ": bool"),
            ("let wrapped = s.overflowing_neg().0", ": i16"),
            ("let ones = a.carrying_add(a, flag).0.count_ones()", ": u32"),
            ("let half = sum.0", ": u8"),
            ("let over = sum.1", ": bool"),
            ("let wide = (7 as u64).overflowing_mul(9)", ": (u64, bool)"),
            ("let loose = 7.overflowing_add(9)", ""),
        ],
    );
    for statement in [
        "let bad = s.carrying_add(s, flag)",
        "let bad = a.carrying_add(a, a)",
        "let bad = flag.overflowing_neg()",
        "let bad = a.overflowing_add(s)",
    ] {
        let text = probed(&format!("  {statement}\n"));
        assert!(recant_syntax::parse_checked(&text).is_err(), "{statement}");
        c.open(URI, &text);
        assert!(hints(&mut c, &text).is_empty(), "{statement}");
    }
    c.close();
}

#[test]
fn multi_index_and_tuple_index_receivers_complete_and_hover() {
    let mut c = Client::start();
    c.initialize();
    for expr in [
        "grid[0][1]",
        "GRID[1][0]",
        "p.items[0][1]",
        "pair.0[2]",
        "rows[1].0.first()",
        "PAIR.1",
        "p.n",
    ] {
        let got = labels(&mut c, expr);
        assert!(unsigned(&got), "{expr}: {got:?}");
        let call = format!("{expr}.count_ones()");
        assert!(accepted(&mut c, &call), "{call}");
        let text = probed(&format!("  let probe = {call}\n"));
        c.open(URI, &text);
        let method = text.find(&call).unwrap() + expr.len() + 1;
        let note = hover(&mut c, &text, method).unwrap();
        assert!(
            note.contains("fn count_ones(self) -> u32"),
            "{expr}: {note}"
        );
    }
    for expr in ["pair.1", "rows[0].1", "rows[1].1"] {
        let got = labels(&mut c, expr);
        assert!(signed(&got), "{expr}: {got:?}");
        assert!(accepted(&mut c, &format!("{expr}.abs()")), "{expr}");
        assert!(!accepted(&mut c, &format!("{expr}.len()")), "{expr}");
    }
    for expr in [
        "grid[0]",
        "p.items[0]",
        "p.items",
        "pair.0",
        "PAIR.0",
        "rows[0].0",
        "rows",
    ] {
        let got = labels(&mut c, expr);
        assert!(array(&got), "{expr}: {got:?}");
        let call = format!("{expr}.len()");
        assert!(accepted(&mut c, &call), "{call}");
        assert!(!accepted(&mut c, &format!("{expr}.count_ones()")), "{expr}");
        let text = probed(&format!("  let probe = {call}\n"));
        c.open(URI, &text);
        let method = text.find(&call).unwrap() + expr.len() + 1;
        let note = hover(&mut c, &text, method).unwrap();
        assert!(note.contains("fn len(self) -> u32"), "{expr}: {note}");
    }
    for expr in ["grid[0][1][0]", "pair.2", "pair.0.0", "rows[0]", "pair"] {
        let got = labels(&mut c, expr);
        assert!(lacks(&got, &["count_ones", "len"]), "{expr}: {got:?}");
    }
    assert!(has(&labels(&mut c, "pair.0"), &ASCII));
    evaluated(
        &mut c,
        &[
            ("let cell = grid[0][1].count_ones()", ": u32"),
            ("let size = pair.0.len()", ": u32"),
            ("let bits = pair.1.count_ones()", ": u32"),
            ("let width = rows[0].0.len()", ": u32"),
            ("let item = p.items[0][1].count_ones()", ": u32"),
            ("let mixed = rows[0].0[1].count_ones()", ": u32"),
            ("let head = grid[1].first()", ": u8"),
            ("let size2 = p.items[0].len()", ": u32"),
        ],
    );
    c.close();
}

#[test]
fn sorted_bool_arrays_offer_no_methods() {
    let mut c = Client::start();
    c.initialize();
    for expr in [
        "[true, false].sort()",
        "[false; 3].sort()",
        "[flag, true].sort()",
        "[true, false].reverse().sort()",
    ] {
        assert_eq!(labels(&mut c, expr), NONE, "{expr}");
        assert!(!accepted(&mut c, expr), "{expr}");
    }
    for expr in ["[true, false]", "[true, false].reverse()", "[3, 1].sort()"] {
        let got = labels(&mut c, expr);
        assert!(array(&got), "{expr}: {got:?}");
        assert!(accepted(&mut c, &format!("{expr}.len()")), "{expr}");
    }
    assert_eq!(labels(&mut c, "[true, false].first()"), NONE);
    assert_eq!(labels(&mut c, "true"), NONE);
    c.close();
}

#[test]
fn type_aliases_expand_for_array_and_tuple_receivers() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut c = Client::start();
    c.initialize();
    for expr in [
        "gr",
        "gr[0]",
        "rs",
        "rs[1]",
        "dp",
        "dp[0]",
        "pa.0",
        "gr.first()",
    ] {
        let got = named(&mut c, "alias", expr);
        assert!(array(&got), "{expr}: {got:?}");
        assert!(has(&got, &ASCII) == expr.contains(['[', '.']), "{expr}");
        assert!(bound(&mut c, "alias", &format!("{expr}.len()")), "{expr}");
    }
    for expr in [
        "gr[0][1]",
        "rs[0][1]",
        "dp[1][0]",
        "pa.0[1]",
        "gr.first().first()",
    ] {
        let got = named(&mut c, "alias", expr);
        assert!(unsigned(&got), "{expr}: {got:?}");
        let call = format!("{expr}.count_ones()");
        assert!(bound(&mut c, "alias", &call), "{call}");
    }
    for (call, label) in [
        ("gr.len()", "fn len(self) -> u32"),
        ("gr[0].first()", "fn first(self) -> T"),
        ("dp[1][0].count_ones()", "fn count_ones(self) -> u32"),
        ("pa.0.len()", "fn len(self) -> u32"),
    ] {
        let text = probed(&format!("  let alias = {call}\n"));
        recant_syntax::parse_checked(&text).unwrap_or_else(|e| panic!("{call}: {e:?}"));
        c.open(URI, &text);
        let method = text.find(call).unwrap() + call.rfind('.').unwrap() + 1;
        let note = hover(&mut c, &text, method).unwrap();
        assert!(note.contains(label), "{call}: {note}");
    }
    assert!(signed(&named(&mut c, "alias", "pa.1")));
    assert!(bound(&mut c, "alias", "pa.1.abs()"));
    for expr in ["gr[0][1][0]", "pa", "pa.2"] {
        let got = named(&mut c, "alias", expr);
        assert!(lacks(&got, &["count_ones", "len"]), "{expr}: {got:?}");
    }
    let cyclic = SOURCE
        .replacen("type Deep = Rows", "type Deep = Loop\ntype Loop = Deep", 1)
        .replacen(
            ALIASED,
            "  let probe = dp.\n  let other = dp[0].\n  7\n}",
            1,
        );
    assert!(recant_syntax::parse_checked(&cyclic).is_err());
    c.open(URI, &cyclic);
    for line in ["  let probe = dp.", "  let other = dp[0]."] {
        let offset = cyclic.find(line).unwrap() + line.len();
        let items = c.result("textDocument/completion", at(URI, &cyclic, offset));
        assert_eq!(items, Json::Array(vec![]), "{line}");
    }
    evaluated(
        &mut c,
        &[
            ("let alias = gr[0]", ": [u8; 2]"),
            ("let cell = gr[0][1]", ": u8"),
            ("let line = rs[1]", ": [u8; 2]"),
            ("let deep = dp[0][1]", ": u8"),
            ("let left = pa.0", ": [u8; 2]"),
            ("let right = pa.1", ": i16"),
            ("let size = gr[0].len()", ": u32"),
            ("let ones = dp[1][0].count_ones()", ": u32"),
            ("let head = rs.first()", ": [u8; 2]"),
        ],
    );
    c.close();
}
