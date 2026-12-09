#![doc = "Nested struct array receivers, over-indexing, struct-returning const fn hints, scalar limit receivers, split halves, and unannotated sequences over stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///lsp-v12/main.rc";

const SOURCE: &str = r#"edition "2027"
struct Other { z: u32, w: u32 }
struct Point { x: u32, y: u32 }
struct Wrap { pts: [Point; 2] }
type Row = [Point; 2]
const K = 1
const fn make() -> Other { Other { z: 1, w: 2 } }
const fn make_pts() -> [Point; 2] { [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }] }
const fn count() -> u32 { 7 }
const fn pair() -> (u8, u16) { (1, 2) }
const fn bytes() -> [u8; 2] { [1, 2] }
const fn probe(p: Point, ps: [Point; 2], gg: [[Point; 2]; 2], ggg: [[[Point; 2]; 2]; 2], wr: Wrap, by: [u8; 4]) -> u32 {
  p.x
}
const P: Point = Point { x: 1, y: 2 }
const PS: [Point; 2] = [P, P]
const GS: [[Point; 2]; 2] = [[P, P], [P, P]]
const Q: u32 = PS.first().x + GS[0][1].y + GS.first().first().x
const R: u32 = probe(P, [P, P], [[P, P], [P, P]], [[[P, P], [P, P]], [[P, P], [P, P]]], Wrap { pts: [P, P] }, [1, 2, 3, 4])
pts: [Point; 2]
line: Row
i: u32
out: u32
impl Point {
  const fn first(self) -> Other { Other { z: self.x, w: self.y } }
  const fn mk(self) -> Other { Other { z: self.x, w: self.y } }
}
fn main() { out += R + Q; out += pts[i].x; out += line[i].y }
"#;

const TAIL: &str = "  p.x\n}";
const POINT: [&str; 4] = ["x", "y", "first", "mk"];
const OTHER: [&str; 2] = ["z", "w"];
const NONE: [&str; 0] = [];
const SEQUENCE: [&str; 5] = ["len", "set", "swap", "fill", "first"];
const ASCII: [&str; 4] = [
    "is_ascii",
    "to_ascii_uppercase",
    "to_ascii_lowercase",
    "eq_ignore_ascii_case",
];
const INTEGERS: [&str; 8] = ["u8", "i8", "u16", "i16", "u32", "i32", "u64", "i64"];

fn probed(lets: &str) -> String {
    SOURCE.replacen(TAIL, &format!("{lets}{TAIL}"), 1)
}

fn completions(c: &mut Client, lets: &str, expr: &str) -> Vec<(String, String)> {
    let line = format!("  let probe = {expr}.");
    let text = probed(&format!("{lets}{line}\n"));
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

fn labels(c: &mut Client, lets: &str, expr: &str) -> Vec<String> {
    completions(c, lets, expr)
        .into_iter()
        .map(|(label, _)| label)
        .collect()
}

fn checked(c: &mut Client, lets: &str) -> Result<(), String> {
    let text = probed(lets);
    c.open(URI, &text);
    c.result("textDocument/documentSymbol", doc(URI));
    let clean = c.diagnostics[URI] == Json::Array(vec![]);
    let compiled = recant_syntax::parse_checked(&text);
    assert_eq!(clean, compiled.is_ok(), "{lets}: {:?}", c.diagnostics[URI]);
    compiled.map(|_| ()).map_err(|e| format!("{e:?}"))
}

fn accepted(c: &mut Client, lets: &str, expr: &str) -> bool {
    checked(c, &format!("{lets}  let probe = {expr}\n")).is_ok()
}

fn has(list: &[String], names: &[&str]) -> bool {
    names.iter().all(|n| list.iter().any(|l| l == n))
}

fn lacks(list: &[String], names: &[&str]) -> bool {
    names.iter().all(|n| !list.iter().any(|l| l == n))
}

fn array(got: &[String]) -> bool {
    has(got, &SEQUENCE) && lacks(got, &ASCII) && lacks(got, &["count_ones", "x", "z"])
}

fn byte_array(got: &[String]) -> bool {
    has(got, &SEQUENCE) && has(got, &ASCII) && lacks(got, &["count_ones", "x", "z"])
}

fn byte_like(got: &[String]) -> bool {
    has(got, &ASCII) && has(got, &["count_ones", "ilog2"]) && lacks(got, &["abs", "signum", "len"])
}

fn unsigned(got: &[String]) -> bool {
    has(got, &["count_ones", "ilog2", "is_power_of_two"])
        && lacks(got, &ASCII)
        && lacks(got, &["abs", "signum", "len"])
}

fn signed(got: &[String]) -> bool {
    has(got, &["count_ones", "abs", "signum"])
        && lacks(got, &ASCII)
        && lacks(got, &["ilog2", "len"])
}

fn twice_indexed(expr: &str) -> bool {
    expr.ends_with(']') && expr[..expr.rfind('[').unwrap()].ends_with(']')
}

fn members(c: &mut Client, lets: &str, expr: &str, expected: &[&str], foreign: &str) {
    assert_eq!(labels(c, lets, expr), expected, "{lets}{expr}");
    for name in expected {
        if matches!(*name, "first" | "mk") {
            let call = format!("{expr}.{name}()");
            if twice_indexed(expr) {
                if let Err(error) = checked(c, &format!("{lets}  let probe = {call}\n")) {
                    assert!(error.contains("Syntax"), "{call}: {error}");
                }
            } else {
                assert!(accepted(c, lets, &call), "{lets}{call}");
            }
        } else {
            assert!(
                accepted(c, lets, &format!("{expr}.{name}")),
                "{lets}{expr}.{name}"
            );
        }
    }
    assert!(
        !accepted(c, lets, &format!("{expr}.{foreign}")),
        "{lets}{expr}.{foreign}"
    );
}

fn sequence(c: &mut Client, lets: &str, expr: &str) {
    let got = labels(c, lets, expr);
    assert!(array(&got), "{lets}{expr}: {got:?}");
    for call in ["len()", "first()", "last()", "reverse()"] {
        let call = format!("{expr}.{call}");
        if twice_indexed(expr) {
            if let Err(error) = checked(c, &format!("{lets}  let probe = {call}\n")) {
                assert!(error.contains("Syntax"), "{call}: {error}");
            }
        } else {
            assert!(accepted(c, lets, &call), "{lets}{call}");
        }
    }
    assert!(!accepted(c, lets, &format!("{expr}.x")), "{lets}{expr}.x");
}

fn runtime(c: &mut Client, expr: &str) -> Vec<String> {
    let line = format!("out += {expr}.");
    let text = SOURCE.replacen("out += pts[i].x", &line, 1);
    let offset = text.find(&line).unwrap() + line.len();
    c.open(URI, &text);
    c.result("textDocument/completion", at(URI, &text, offset))
        .array()
        .unwrap()
        .iter()
        .map(|item| field(item, "label").str().unwrap().to_owned())
        .collect()
}

#[test]
fn nested_struct_arrays_peel_one_layer_per_step() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut c = Client::start();
    c.initialize();
    for expr in [
        "gg",
        "gg[0]",
        "gg.first()",
        "gg.reverse().last()",
        "ggg",
        "ggg[0]",
        "ggg[0][1]",
        "ggg.first()",
        "ggg.first().last()",
        "ggg[1].first()",
        "GS",
        "GS[0]",
        "GS.first()",
        "PS",
        "gg.flatten()",
        "ps.chunks::<1>().first()",
    ] {
        sequence(&mut c, "", expr);
    }
    for expr in [
        "gg[0][1]",
        "gg[0].first()",
        "gg.first()[0]",
        "gg.first().first()",
        "gg.reverse().last().last()",
        "ggg[0][1][0]",
        "ggg.first().first().first()",
        "ggg[1].last()[0]",
        "ggg.first()[1].last()",
        "GS[0][1]",
        "GS.first().first()",
        "PS.first()",
        "PS[0]",
        "gg.flatten().first()",
        "ps.chunks::<1>().first().first()",
        "ps.windows::<1>()[0][0]",
    ] {
        members(&mut c, "", expr, &POINT, "z");
    }
    for expr in [
        "gg.first().first().first()",
        "gg[0].first().first()",
        "gg.first()[0].first()",
        "ggg.first().first().first().first()",
        "ggg.first()[1].last().first()",
        "GS.first().first().first()",
        "p.first()",
        "ps.first().first()",
        "ps[0].first()",
    ] {
        members(&mut c, "", expr, &OTHER, "x");
    }
    assert_eq!(runtime(&mut c, "pts[i]"), POINT);
    assert_eq!(runtime(&mut c, "line[i]"), POINT);
    for expr in ["pts", "line", "pts[i][i]", "line[i][i]"] {
        assert_eq!(runtime(&mut c, expr), NONE, "{expr}");
    }
    c.close();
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

fn definition(c: &mut Client, text: &str, offset: usize) -> Option<usize> {
    let result = c.result("textDocument/definition", at(URI, text, offset));
    (result != Json::Null).then(|| byte(text, field(field(&result, "range"), "start")))
}

#[test]
fn nested_chains_hover_and_define_the_peeled_member() {
    let lets = "  let a = gg.first().first().x\n  let b = gg.first().first().first().z\n";
    let text = probed(lets);
    recant_syntax::parse_checked(&text).unwrap();
    let mut c = Client::start();
    c.initialize();
    c.open(URI, &text);
    let a = text.find("gg.first().first().x").unwrap();
    let x = a + "gg.first().first().".len();
    assert!(hover(&mut c, &text, x).unwrap().contains("field · u32"));
    assert_eq!(definition(&mut c, &text, x), text.find("x: u32"));
    for built_in in [a + "gg.".len(), a + "gg.first().".len()] {
        let note = hover(&mut c, &text, built_in).unwrap();
        assert!(note.contains("built-in const method"), "{note}");
        assert!(note.contains("fn first(self) -> T"), "{note}");
        assert_eq!(definition(&mut c, &text, built_in), None);
    }
    let b = text.find("gg.first().first().first().z").unwrap();
    let method = b + "gg.first().first().".len();
    let note = hover(&mut c, &text, method).unwrap();
    assert!(note.contains("const fn first(self) -> Other"), "{note}");
    assert_eq!(
        definition(&mut c, &text, method),
        text.find("first(self) -> Other")
    );
    let z = b + "gg.first().first().first().".len();
    assert!(hover(&mut c, &text, z).unwrap().contains("field · u32"));
    assert_eq!(definition(&mut c, &text, z), text.find("z: u32"));
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    let invalid = text.replacen("gg.first().first().x", "gg.first().first().q", 1);
    assert!(recant_syntax::parse_checked(&invalid).is_err());
    c.open(URI, &invalid);
    assert_eq!(hover(&mut c, &invalid, x), None);
    assert_eq!(definition(&mut c, &invalid, x), None);
    let foreign = text.replacen("gg.first().first().x", "gg.first().first().z", 1);
    assert!(recant_syntax::parse_checked(&foreign).is_err());
    c.open(URI, &foreign);
    assert_eq!(hover(&mut c, &foreign, x), None);
    assert_eq!(definition(&mut c, &foreign, x), None);
    c.close();
}

#[test]
fn over_indexed_struct_receivers_offer_nothing() {
    let mut c = Client::start();
    c.initialize();
    for expr in [
        "ps[0][0]",
        "ps.first()[0]",
        "p[0]",
        "gg[0][1][0]",
        "gg.first().first()[0]",
        "ggg[0][0][0][0]",
        "PS[0][0]",
        "wr.pts[0][0]",
        "ps.split_at::<1>().0[0][0]",
    ] {
        assert_eq!(labels(&mut c, "", expr), NONE, "{expr}");
        let line = format!("  let probe = {expr}.x\n");
        let text = probed(&line);
        assert!(recant_syntax::parse_checked(&text).is_err(), "{expr}");
        c.open(URI, &text);
        let x = text.find(&line).unwrap() + line.len() - 2;
        assert_eq!(hover(&mut c, &text, x), None, "{expr}");
        assert_eq!(definition(&mut c, &text, x), None, "{expr}");
    }
    c.close();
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
    for (at, label) in &got {
        let mut single = source.clone();
        single.insert_str(*at, label);
        recant_syntax::parse_checked(&single).unwrap_or_else(|e| panic!("{e:?}\n{single}"));
        c.open(URI, &single);
        hints(c, &single);
        assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{label}: {single}");
    }
}

fn silent(c: &mut Client, statement: &str) -> bool {
    let text = probed(&format!("  {statement}\n"));
    c.open(URI, &text);
    hints(c, &text).is_empty()
}

#[test]
fn struct_returning_const_fns_hint_their_exact_type() {
    let mut c = Client::start();
    c.initialize();
    evaluated(
        &mut c,
        &[
            ("let direct = p.first()", ": Other"),
            ("let element = ps.first()", ": Point"),
            ("let chained = ps.first().first()", ": Other"),
            ("let indexed = ps[0].first()", ": Other"),
            ("let row = gg.first()", ": [Point; 2]"),
            ("let cell = gg.first().first()", ": Point"),
            ("let mixed = gg[0].first()", ": Point"),
            ("let deep = gg.first().first().first()", ": Other"),
            ("let plane = ggg.first()", ": [[Point; 2]; 2]"),
            ("let corner = ggg.first().first().first()", ": Point"),
            ("let far = ggg.first().first().first().first()", ": Other"),
            ("let free = make()", ": Other"),
            ("let method = p.mk()", ": Other"),
            ("let field = make().z", ": u32"),
            ("let list = make_pts()", ": [Point; 2]"),
            ("let scalar = count()", ": u32"),
            ("let tuple = pair()", ": (u8, u16)"),
            ("let raw = bytes()", ": [u8; 2]"),
            ("let fixed = PS.first().first()", ": Other"),
        ],
    );
    c.close();
}

fn invoke(expr: &str, label: &str, detail: &str) -> String {
    let (head, rest) = detail.split_once('(').unwrap();
    let args: Vec<&str> = rest
        .split_once(')')
        .unwrap()
        .0
        .split(", ")
        .skip(1)
        .map(|param| match param.split_once(": ").unwrap().1 {
            "u32" => "1",
            "bool" => "true",
            _ => expr,
        })
        .collect();
    let generics = if head.contains("::<") { "::<1>" } else { "" };
    format!("{expr}.{label}{generics}({})", args.join(", "))
}

#[test]
fn scalar_limits_are_receivers_of_their_owner_type() {
    let mut c = Client::start();
    c.initialize();
    for ty in INTEGERS {
        let typed = labels(&mut c, "", &format!("(3 as {ty})"));
        for limit in ["MIN", "MAX"] {
            let got = labels(&mut c, "", &format!("{ty}::{limit}"));
            assert_eq!(got, typed, "{ty}::{limit}");
            let kind = match ty {
                "u8" => byte_like(&got),
                _ if ty.starts_with('u') => unsigned(&got),
                _ => signed(&got),
            };
            assert!(kind, "{ty}::{limit}: {got:?}");
        }
        let bits = labels(&mut c, "", &format!("{ty}::BITS"));
        assert!(unsigned(&bits), "{ty}::BITS: {bits:?}");
    }
    for expr in [
        "bool::MIN",
        "bool::MAX",
        "bool::BITS",
        "Point::MAX",
        "p.MAX",
    ] {
        assert_eq!(labels(&mut c, "", expr), NONE, "{expr}");
    }
    let mut compiled = 0;
    for expr in ["u8::MAX", "i8::MAX", "u32::MAX", "u64::BITS", "i64::MAX"] {
        let offered = completions(&mut c, "", expr);
        assert!(offered.len() > 20, "{expr}: {offered:?}");
        for (label, detail) in offered {
            let call = invoke(expr, &label, &detail);
            match checked(&mut c, &format!("  let probe = {call}\n")) {
                Ok(()) => compiled += 1,
                Err(error) => assert!(error.contains("overflow"), "{call}: {error}"),
            }
        }
    }
    assert!(compiled > 150, "{compiled}");
    for call in [
        "u8::MAX.is_ascii()",
        "u8::MIN.is_ascii_digit()",
        "i8::MAX.count_ones()",
        "i64::MAX.signum()",
        "u32::MAX.ilog2()",
        "u16::MAX.ilog10()",
    ] {
        assert!(accepted(&mut c, "", call), "{call}");
    }
    assert!(!accepted(&mut c, "", "bool::MAX.count_ones()"));
    evaluated(
        &mut c,
        &[
            ("let ones = u8::MAX.count_ones()", ": u32"),
            ("let size = i8::MAX.abs()", ": i8"),
            ("let low = u16::MIN.max(3)", ": u16"),
        ],
    );
    c.close();
}

#[test]
fn split_halves_chain_into_struct_members() {
    let mut c = Client::start();
    c.initialize();
    for expr in ["ps.split_at::<1>().0", "ps.split_at::<1>().1"] {
        sequence(&mut c, "", expr);
    }
    for expr in ["by.split_at::<2>().0", "by.split_at::<1>().1"] {
        let got = labels(&mut c, "", expr);
        assert!(byte_array(&got), "{expr}: {got:?}");
        assert!(
            accepted(&mut c, "", &format!("{expr}.is_ascii()")),
            "{expr}"
        );
    }
    for expr in [
        "ps.split_at::<1>().0.first()",
        "ps.split_at::<1>().1.last()",
        "ps.split_at::<1>().0[0]",
        "ps.reverse().split_at::<1>().1[0]",
        "gg.split_at::<1>().0.first().last()",
    ] {
        members(&mut c, "", expr, &POINT, "z");
    }
    members(
        &mut c,
        "",
        "ps.split_at::<1>().0.first().first()",
        &OTHER,
        "x",
    );
    for expr in [
        "ps.split_at::<1>().first()",
        "ps.split_at::<1>().2.first()",
        "ps.split_at::<1>().0.first()[0]",
    ] {
        assert_eq!(labels(&mut c, "", expr), NONE, "{expr}");
        assert!(!accepted(&mut c, "", &format!("{expr}.x")), "{expr}");
    }
    evaluated(
        &mut c,
        &[
            ("let a = ps.split_at::<1>().0", ": [Point; 1]"),
            ("let b = by.split_at::<2>().1", ": [u8; 2]"),
            ("let c = ps.split_at::<1>().1", ": [Point; 1]"),
            ("let d = by.split_at::<1>().1", ": [u8; 3]"),
            ("let e = by.split_at::<3>().0", ": [u8; 3]"),
            ("let f = ps.split_at::<1>().0.first()", ": Point"),
            ("let g = ps.split_at::<1>().1.last().first()", ": Other"),
            ("let h = gg.split_at::<1>().0", ": [[Point; 2]; 1]"),
            ("let named = ps.split_at::<K>().0", ""),
        ],
    );
    for statement in [
        "let probe = ps.split_at::<0>().0",
        "let probe = ps.split_at::<2>().0",
        "let probe = ps.split_at::<2>().1",
        "let probe = by.split_at::<4>().0",
        "let probe = ps.split_at::<1>().2",
    ] {
        assert!(silent(&mut c, statement), "{statement}");
        assert!(
            checked(&mut c, &format!("  {statement}\n")).is_err(),
            "{statement}"
        );
    }
    c.close();
}

#[test]
fn unannotated_sequences_and_sort_follow_the_compiler() {
    let mut c = Client::start();
    c.initialize();
    for lets in [
        "  let v = ps\n",
        "  let v = wr.pts\n",
        "  let v = make_pts()\n",
        "  let v = [p, p]\n",
        "  let v = gg[0]\n",
        "  let v = gg.first()\n",
        "  let v = ps.reverse()\n",
        "  let v = ps.split_at::<1>().0\n",
        "  let u = ps\n  let v = u\n",
    ] {
        sequence(&mut c, lets, "v");
        members(&mut c, lets, "v.first()", &POINT, "z");
        members(&mut c, lets, "v[0]", &POINT, "z");
        members(&mut c, lets, "v.first().first()", &OTHER, "x");
        assert_eq!(labels(&mut c, lets, "v[0][0]"), NONE, "{lets}");
    }
    let nested = "  let v = [[p, p], [p, p]]\n";
    sequence(&mut c, nested, "v");
    sequence(&mut c, nested, "v.first()");
    members(&mut c, nested, "v[1].last()", &POINT, "z");
    let plain = "  let v = p\n";
    members(&mut c, plain, "v", &POINT, "z");
    assert_eq!(labels(&mut c, plain, "v[0]"), NONE);
    let length = "  let v = ps.len()\n";
    let got = labels(&mut c, length, "v");
    assert!(unsigned(&got), "{got:?}");
    evaluated(
        &mut c,
        &[
            ("let v = ps", ": [Point; 2]"),
            ("let head = v.first()", ": Point"),
            ("let other = v.first().first()", ": Other"),
            ("let w = wr.pts", ": [Point; 2]"),
            ("let tail = w.last()", ": Point"),
            ("let made = make_pts()", ": [Point; 2]"),
            ("let item = made[1]", ": Point"),
            ("let lit = [p, p]", ": [Point; 2]"),
            ("let twin = lit.first().first()", ": Other"),
            ("let row = gg.first()", ": [Point; 2]"),
            ("let cell = row.last()", ": Point"),
        ],
    );
    for expr in [
        "ps.sort()",
        "gg.sort()",
        "ps.sort().first()",
        "ps.reverse().sort()",
    ] {
        assert_eq!(labels(&mut c, "", expr), NONE, "{expr}");
        assert!(!accepted(&mut c, "", expr), "{expr}");
        assert!(silent(&mut c, &format!("let probe = {expr}")), "{expr}");
    }
    assert!(!accepted(&mut c, "", "[true, false].sort()"));
    assert!(silent(&mut c, "let probe = [true, false].sort()"));
    for expr in ["b\"cab\".sort()", "by.sort()", "by.reverse().sort()"] {
        let got = labels(&mut c, "", expr);
        assert!(has(&got, &SEQUENCE) && has(&got, &ASCII), "{expr}: {got:?}");
        assert!(accepted(&mut c, "", expr), "{expr}");
        assert!(accepted(&mut c, "", &format!("{expr}.first()")), "{expr}");
    }
    let got = labels(&mut c, "", "[3, 1, 2].sort()");
    assert!(has(&got, &SEQUENCE), "{got:?}");
    assert!(accepted(&mut c, "", "[3, 1, 2].sort()"));
    evaluated(&mut c, &[("let sorted = by.sort()", ": [u8; 4]")]);
    c.close();
}
