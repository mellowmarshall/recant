#![doc = "Indexed element and first/last receiver completions over LSP stdio."]

use crate::protocol::*;

pub(crate) const URI: &str = "file:///lsp-v11/main.rc";

const RECEIVERS: &str = r#"edition "2027"
struct Point { x: u32, y: u32 }
struct Boxed { bytes: [u8; 2], words: [u16; 2], grid: [[u8; 2]; 2] }
struct Plain { first: u32 }
const PS: [Point; 2] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]
pts: [Point; 2]
i: u32
out: u32
const fn f(PARAMS) -> u32 {
  u
}
fn main() {
  out += pts[i].x
}
"#;

const TAIL: &str = "  u\n}";
const PARAMS: [(&str, &str); 15] = [
    ("by", "[u8; 4]"),
    ("w16", "[u16; 4]"),
    ("w32", "[u32; 4]"),
    ("w64", "[u64; 4]"),
    ("s8", "[i8; 4]"),
    ("s16", "[i16; 4]"),
    ("s32", "[i32; 4]"),
    ("s64", "[i64; 4]"),
    ("grid", "[[u8; 2]; 2]"),
    ("mat", "[[u16; 2]; 2]"),
    ("ps", "[Point; 2]"),
    ("p", "Boxed"),
    ("bs", "[Boxed; 2]"),
    ("pt", "Point"),
    ("pl", "Plain"),
];
const ASCII: [&str; 4] = [
    "is_ascii",
    "to_ascii_uppercase",
    "to_ascii_lowercase",
    "eq_ignore_ascii_case",
];
const SEQUENCE: [&str; 5] = ["len", "set", "swap", "fill", "first"];

pub(crate) fn completions(c: &mut Client, text: &str, needle: &str) -> Vec<String> {
    let offset = text.find(needle).unwrap_or_else(|| panic!("{needle}")) + needle.len();
    c.open(URI, text);
    c.result("textDocument/completion", at(URI, text, offset))
        .array()
        .unwrap()
        .iter()
        .map(|item| field(item, "label").str().unwrap().to_owned())
        .collect()
}

fn source(expr: &str) -> String {
    let mut params = String::from("u: u32");
    for (name, ty) in PARAMS {
        let used = expr
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| word == name);
        if used {
            params.push_str(&format!(", {name}: {ty}"));
        }
    }
    RECEIVERS.replacen("PARAMS", &params, 1)
}

pub(crate) fn labels(c: &mut Client, expr: &str) -> Vec<String> {
    let line = format!("  let probe = {expr}.\n");
    let text = source(expr).replacen(TAIL, &format!("{line}{TAIL}"), 1);
    completions(c, &text, line.trim_end_matches('\n'))
}

fn has(labels: &[String], names: &[&str]) -> bool {
    names.iter().all(|name| labels.iter().any(|l| l == name))
}

fn lacks(labels: &[String], names: &[&str]) -> bool {
    names.iter().all(|name| labels.iter().all(|l| l != name))
}

pub(crate) fn byte_like(got: &[String]) -> bool {
    has(got, &ASCII) && has(got, &["count_ones", "ilog2"]) && lacks(got, &["abs", "len", "x"])
}

pub(crate) fn unsigned(got: &[String]) -> bool {
    has(got, &["count_ones", "ilog2", "is_power_of_two"])
        && lacks(got, &ASCII)
        && lacks(got, &["abs", "signum", "len", "x"])
}

fn signed(got: &[String]) -> bool {
    has(got, &["count_ones", "abs", "signum"])
        && lacks(got, &ASCII)
        && lacks(got, &["ilog2", "len", "x"])
}

fn word(got: &[String]) -> bool {
    has(got, &["count_ones", "div_ceil"])
        && lacks(got, &ASCII)
        && lacks(got, &["ilog2", "abs", "len", "x"])
}

pub(crate) fn byte_array(got: &[String]) -> bool {
    has(got, &SEQUENCE) && has(got, &ASCII) && lacks(got, &["count_ones", "x"])
}

pub(crate) fn array(got: &[String]) -> bool {
    has(got, &SEQUENCE) && lacks(got, &ASCII) && lacks(got, &["count_ones", "x"])
}

#[test]
fn indexed_elements_complete_their_element_methods() {
    recant_syntax::parse_checked(&source("by w16 s32 grid ps p bs")).unwrap();
    let mut c = Client::start();
    c.initialize();
    for expr in [
        "by[0]",
        "u.to_le_bytes()[0]",
        "by.set(0, 1)[0]",
        "by.reverse()[0]",
        "grid[0][1]",
        "b\"hi\".chunks::<1>()[0][0]",
        "[1 as u8, 2][0]",
        "(by)[0]",
        "by[u as u32]",
    ] {
        let got = labels(&mut c, expr);
        assert!(byte_like(&got), "{expr}: {got:?}");
    }
    for expr in [
        "b\"hi\"[0]",
        "b\"hi\".reverse()[0]",
        "b\"hi\".to_ascii_uppercase()[0]",
        "w16[0]",
        "w32[0]",
        "w64[0]",
        "mat[0][1]",
        "w16.sort()[1]",
    ] {
        let got = labels(&mut c, expr);
        assert!(unsigned(&got), "{expr}: {got:?}");
    }
    for expr in ["s8[0]", "s16[0]", "s32[0]", "s64[0]", "[1 as i32, 2][1]"] {
        let got = labels(&mut c, expr);
        assert!(signed(&got), "{expr}: {got:?}");
    }
    for expr in [
        "grid[0]",
        "grid.reverse()[1]",
        "[by, by][0]",
        "b\"hi\".chunks::<1>()[0]",
    ] {
        let got = labels(&mut c, expr);
        assert!(byte_array(&got), "{expr}: {got:?}");
    }
    for expr in ["mat[0]", "[[1, 2], [3, 4]][0]"] {
        let got = labels(&mut c, expr);
        assert!(array(&got), "{expr}: {got:?}");
    }
    for expr in ["[1, 2][0]", "[[1, 2], [3, 4]][0][1]"] {
        let got = labels(&mut c, expr);
        assert!(word(&got), "{expr}: {got:?}");
    }
    for expr in ["ps[0]", "PS[0]", "(ps[0])", "ps.reverse()[0]"] {
        assert_eq!(labels(&mut c, expr), ["x", "y"], "{expr}");
    }
    for expr in ["by[0, 1]", "by[0..2]", "by[]", "by]", "u[0]", "pt[0][1]"] {
        let got = labels(&mut c, expr);
        assert!(
            lacks(&got, &["count_ones", "is_ascii", "len"]),
            "{expr}: {got:?}"
        );
    }
    let runtime = source("").replacen("out += pts[i].x", "out += pts[i].", 1);
    assert_eq!(completions(&mut c, &runtime, "out += pts[i]."), ["x", "y"]);
    c.close();
}

#[test]
fn first_and_last_propagate_the_element_receiver() {
    let mut c = Client::start();
    c.initialize();
    for expr in [
        "ps.first()",
        "ps.last()",
        "PS.first()",
        "ps.reverse().first()",
        "ps.set(0, pt).last()",
        "ps.swap(0, 1).first()",
        "ps.rotate_left(1).last()",
        "(ps.first())",
        "(ps).last()",
    ] {
        assert_eq!(labels(&mut c, expr), ["x", "y"], "{expr}");
    }
    for expr in [
        "ps.min()",
        "ps.max()",
        "ps.sum()",
        "ps.product()",
        "ps.first().first()",
        "pt.first()",
        "pt.last()",
        "pl.first()",
        "grid.sum()",
        "mat.min()",
        "b\"hi\".sum()",
        "b\"hi\".product()",
    ] {
        assert_eq!(labels(&mut c, expr), [""; 0], "{expr}");
    }
    let field = labels(&mut c, "pl.first");
    assert!(unsigned(&field), "{field:?}");
    for method in ["first", "last", "min", "max", "sum", "product"] {
        let got = labels(&mut c, &format!("s32.{method}()"));
        assert!(signed(&got), "s32.{method}: {got:?}");
        let got = labels(&mut c, &format!("w16.{method}()"));
        assert!(unsigned(&got), "w16.{method}: {got:?}");
        let got = labels(&mut c, &format!("by.{method}()"));
        assert!(byte_like(&got), "by.{method}: {got:?}");
        let got = labels(&mut c, &format!("[1, 2].{method}()"));
        assert!(word(&got), "word.{method}: {got:?}");
    }
    for method in ["first", "last", "min", "max"] {
        let got = labels(&mut c, &format!("b\"hi\".{method}()"));
        assert!(byte_like(&got), "bytes.{method}: {got:?}");
    }
    for method in ["first", "last"] {
        let got = labels(&mut c, &format!("grid.{method}()"));
        assert!(byte_array(&got), "grid.{method}: {got:?}");
        let got = labels(&mut c, &format!("mat.{method}()"));
        assert!(array(&got), "mat.{method}: {got:?}");
        let got = labels(&mut c, &format!("grid.{method}().{method}()"));
        assert!(byte_like(&got), "grid.{method} twice: {got:?}");
    }
    c.close();
}
