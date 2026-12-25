#![doc = "Nested struct array peeling, hover, definition, and over-indexed receiver checks."]

use crate::json::Json;
use crate::protocol::*;

pub(crate) const URI: &str = "file:///lsp-v12/main.rc";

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
pub(crate) const POINT: [&str; 4] = ["x", "y", "first", "mk"];
pub(crate) const OTHER: [&str; 2] = ["z", "w"];
pub(crate) const NONE: [&str; 0] = [];
pub(crate) const SEQUENCE: [&str; 5] = ["len", "set", "swap", "fill", "first"];
pub(crate) const ASCII: [&str; 4] = [
    "is_ascii",
    "to_ascii_uppercase",
    "to_ascii_lowercase",
    "eq_ignore_ascii_case",
];
pub(crate) const INTEGERS: [&str; 8] = ["u8", "i8", "u16", "i16", "u32", "i32", "u64", "i64"];

pub(crate) fn probed(lets: &str) -> String {
    SOURCE.replacen(TAIL, &format!("{lets}{TAIL}"), 1)
}

pub(crate) fn completions(c: &mut Client, lets: &str, expr: &str) -> Vec<(String, String)> {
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

pub(crate) fn labels(c: &mut Client, lets: &str, expr: &str) -> Vec<String> {
    completions(c, lets, expr)
        .into_iter()
        .map(|(label, _)| label)
        .collect()
}

pub(crate) fn checked(c: &mut Client, lets: &str) -> Result<(), String> {
    let text = probed(lets);
    c.open(URI, &text);
    c.result("textDocument/documentSymbol", doc(URI));
    let clean = c.diagnostics[URI] == Json::Array(vec![]);
    let compiled = recant_syntax::parse_checked(&text);
    assert_eq!(clean, compiled.is_ok(), "{lets}: {:?}", c.diagnostics[URI]);
    compiled.map(|_| ()).map_err(|e| format!("{e:?}"))
}

pub(crate) fn accepted(c: &mut Client, lets: &str, expr: &str) -> bool {
    checked(c, &format!("{lets}  let probe = {expr}\n")).is_ok()
}

pub(crate) fn has(list: &[String], names: &[&str]) -> bool {
    names.iter().all(|n| list.iter().any(|l| l == n))
}

fn lacks(list: &[String], names: &[&str]) -> bool {
    names.iter().all(|n| !list.iter().any(|l| l == n))
}

pub(crate) fn array(got: &[String]) -> bool {
    has(got, &SEQUENCE) && lacks(got, &ASCII) && lacks(got, &["count_ones", "x", "z"])
}

pub(crate) fn byte_array(got: &[String]) -> bool {
    has(got, &SEQUENCE) && has(got, &ASCII) && lacks(got, &["count_ones", "x", "z"])
}

pub(crate) fn byte_like(got: &[String]) -> bool {
    has(got, &ASCII) && has(got, &["count_ones", "ilog2"]) && lacks(got, &["abs", "signum", "len"])
}

pub(crate) fn unsigned(got: &[String]) -> bool {
    has(got, &["count_ones", "ilog2", "is_power_of_two"])
        && lacks(got, &ASCII)
        && lacks(got, &["abs", "signum", "len"])
}

pub(crate) fn signed(got: &[String]) -> bool {
    has(got, &["count_ones", "abs", "signum"])
        && lacks(got, &ASCII)
        && lacks(got, &["ilog2", "len"])
}

fn twice_indexed(expr: &str) -> bool {
    expr.ends_with(']') && expr[..expr.rfind('[').unwrap()].ends_with(']')
}

pub(crate) fn members(c: &mut Client, lets: &str, expr: &str, expected: &[&str], foreign: &str) {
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

pub(crate) fn sequence(c: &mut Client, lets: &str, expr: &str) {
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
