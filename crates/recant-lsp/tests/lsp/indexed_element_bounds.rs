#![doc = "Struct array fields, wide literal hint bounds, and array-builtin shadowing over stdio."]

use crate::indexed_element_receivers::{
    URI, array, byte_array, byte_like, completions, labels, unsigned,
};
use crate::json::{Json, object};
use crate::protocol::*;

const EVALUATED: &str = r#"edition "2027"
struct Point { x: u32, y: u32 }
struct Boxed { bytes: [u8; 2], words: [u16; 2], grid: [[u8; 2]; 2] }
const fn check(p: Boxed, bs: [Boxed; 2], ps: [Point; 2]) -> u32 {
  let b = p.bytes
  let b2 = bs[0].bytes
  let n = p.bytes.len()
  let n2 = bs[0].bytes.len()
  let c = p.bytes[0]
  let r = p.grid[0]
  let cell = p.grid[1][0]
  let w = p.words
  let w0 = p.words[1]
  let v = ps.first()
  let x = ps.first().x
  let y = ps.reverse().last().y
  n + n2 + x + y + v.y + (b[0] as u32) + (b2[1] as u32) + (c as u32) + (r[1] as u32) + (cell as u32) + (w[0] as u32) + (w0 as u32)
}
const BOX = Boxed { bytes: [1 as u8, 2 as u8], words: [3 as u16, 4 as u16], grid: [[5 as u8, 6 as u8], [7 as u8, 8 as u8]] }
const CHECK: u32 = check(BOX, [BOX, BOX], [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }])
out: u32
fn main() { out += CHECK }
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

fn evaluated(c: &mut Client, source: &str, expected: &[(&str, &str)]) {
    recant_syntax::parse_checked(source).unwrap_or_else(|e| panic!("{e:?}\n{source}"));
    c.open(URI, source);
    let got = hints(c, source);
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{source}");
    let named: Vec<(&str, &str)> = got
        .iter()
        .map(|(at, label)| (source[..*at].rsplit(' ').next().unwrap(), label.as_str()))
        .collect();
    assert_eq!(named, expected, "{source}");
    sound(c, source, &got);
}

fn sound(c: &mut Client, source: &str, got: &[(usize, String)]) {
    let mut annotated = source.to_owned();
    for (at, label) in got.iter().rev() {
        annotated.insert_str(*at, label);
    }
    recant_syntax::parse_checked(&annotated).unwrap_or_else(|e| panic!("{e:?}\n{annotated}"));
    c.open(URI, &annotated);
    assert!(hints(c, &annotated).is_empty(), "{annotated}");
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{annotated}");
    for (at, label) in got {
        let mut single = source.to_owned();
        single.insert_str(*at, label);
        recant_syntax::parse_checked(&single).unwrap_or_else(|e| panic!("{e:?}\n{single}"));
        c.open(URI, &single);
        hints(c, &single);
        assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{label}: {single}");
    }
}

#[test]
fn struct_array_fields_complete_and_hint_soundly() {
    let mut c = Client::start();
    c.initialize();
    for expr in [
        "p.bytes",
        "bs[0].bytes",
        "(p).bytes",
        "bs.first().bytes",
        "p.grid[0]",
    ] {
        let got = labels(&mut c, expr);
        assert!(byte_array(&got), "{expr}: {got:?}");
    }
    for expr in ["p.words", "bs[1].words", "p.grid", "p.words.reverse()"] {
        let got = labels(&mut c, expr);
        assert!(array(&got), "{expr}: {got:?}");
    }
    for expr in [
        "p.bytes[0]",
        "(bs[0].bytes)[1]",
        "p.grid[0][1]",
        "p.bytes.first()",
    ] {
        let got = labels(&mut c, expr);
        assert!(byte_like(&got), "{expr}: {got:?}");
    }
    for expr in ["p.words[0]", "bs[0].words.last()", "p.bytes.len()"] {
        let got = labels(&mut c, expr);
        assert!(unsigned(&got), "{expr}: {got:?}");
    }
    assert_eq!(labels(&mut c, "bs[0]"), ["bytes", "words", "grid"]);
    assert_eq!(labels(&mut c, "bs.last()"), ["bytes", "words", "grid"]);
    evaluated(
        &mut c,
        EVALUATED,
        &[
            ("b", ": [u8; 2]"),
            ("b2", ": [u8; 2]"),
            ("n", ": u32"),
            ("n2", ": u32"),
            ("c", ": u8"),
            ("r", ": [u8; 2]"),
            ("cell", ": u8"),
            ("w", ": [u16; 2]"),
            ("w0", ": u16"),
            ("v", ": Point"),
            ("x", ": u32"),
            ("y", ": u32"),
        ],
    );
    c.close();
}

#[test]
fn first_and_last_fields_hover_and_define() {
    let mut c = Client::start();
    c.initialize();
    c.open(URI, EVALUATED);
    for (marker, name, kind) in [
        ("ps.first().x", "x", "field · u32"),
        ("ps.reverse().last().y", "y", "field · u32"),
        ("bs[0].bytes.len", "bytes", "bytes: [u8; 2]"),
    ] {
        let end = EVALUATED.find(marker).unwrap() + marker.len();
        let offset = EVALUATED[..end].rfind(name).unwrap();
        let hover = c.result("textDocument/hover", at(URI, EVALUATED, offset));
        let note = field(field(&hover, "contents"), "value").str().unwrap();
        assert!(note.contains(kind), "{marker}: {note}");
        let definition = c.result("textDocument/definition", at(URI, EVALUATED, offset));
        let range = field(&definition, "range");
        let start = byte(EVALUATED, field(range, "start"));
        let declared = EVALUATED.find(&format!("{name}: ")).unwrap();
        assert_eq!(start, declared, "{marker}");
        assert_eq!(field(&definition, "uri").str(), Some(URI), "{marker}");
    }
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    c.close();
}

fn wide(lets: &str) -> String {
    format!(
        "edition \"2027\"\nconst fn check(u: u32) -> u32 {{\n{lets}  u\n}}\nconst CHECK: u32 = check(1)\nout: u32\nfn main() {{ out += CHECK }}\n"
    )
}

#[test]
fn wide_literals_hint_only_inside_their_64_bit_bounds() {
    let mut c = Client::start();
    c.initialize();
    let valid = wide(
        "  let hi = [1 as u64, 18446744073709551615]\n  let lead = [0x1_0000_0000, 2 as u64]\n  let lo = [1 as i64, -9223372036854775807]\n  let mid = [-4294967296, 1 as i64, 4294967296]\n  let floor = [1 as i64, -9223372036854775808]\n  let pair = (1 as u64, [2 as u64, 0x1_0000_0000])\n",
    );
    evaluated(
        &mut c,
        &valid,
        &[
            ("hi", ": [u64; 2]"),
            ("lead", ": [u64; 2]"),
            ("lo", ": [i64; 2]"),
            ("mid", ": [i64; 3]"),
            ("floor", ": [i64; 2]"),
            ("pair", ": (u64, [u64; 2])"),
        ],
    );
    for silent in [
        "let a = 0x1_0000_0000",
        "let a = [0x1_0000_0000, 1]",
        "let a = (0x1_0000_0000, 1)",
        "let a = [1 as u32, 0x1_0000_0000]",
        "let a = [1 as u8, 0x1_0000_0000]",
        "let a = [1 as i32, -4294967296]",
        "let a = [1 as i64, 9223372036854775808]",
        "let a = [1 as u64, -1]",
        "let a = [1 as u64, -4294967296]",
    ] {
        let text = wide(&format!("  {silent}\n"));
        c.open(URI, &text);
        assert_eq!(hints(&mut c, &text), [], "{silent}");
    }
    let mut hinted = 0;
    for statement in [
        "let a = (u as u64).min(0x1_0000_0000)",
        "let a = (u as u64) + 0x1_0000_0000",
        "let a = (u as u64).wrapping_add(0x1_0000_0000)",
        "let a = [u as u64, 2].set(1, 0x1_0000_0000)",
        "let a = [0x1_0000_0000 as u64; 2]",
        "let a = (u as u16).min(0x1_0000_0000)",
        "let a = u + 0x1_0000_0000",
        "let a = 0x1_0000_0000 + 1",
        "let a = [0x1_0000_0000; 2]",
        "let a = [u, 0x1_0000_0000]",
        "let a = -0x1_0000_0000",
    ] {
        let text = wide(&format!("  {statement}\n"));
        c.open(URI, &text);
        let got = hints(&mut c, &text);
        eprintln!(
            "{statement}: {got:?} {}",
            c.diagnostics[URI] == Json::Array(vec![])
        );
        if c.diagnostics[URI] == Json::Array(vec![]) {
            hinted += got.len();
            sound(&mut c, &text, &got);
        }
    }
    assert!(hinted >= 3, "{hinted}");
    c.close();
}

const SHADOWED: &str = r#"edition "2027"
struct Other { z: u32, w: u32 }
struct Point { x: u32, y: u32 }
struct Wrap { pts: [Point; 2] }
struct Plain { first: u32, other: u32 }
const fn probe(p: Point, ps: [Point; 2], wr: Wrap, pls: [Plain; 2]) -> u32 {
  let a = ps.first().x
  let b = ps.first().first().z
  let c = wr.pts.first().x
  let d = p.first().z
  let e = pls.first().other
  a + b + c + d + e
}
const P: Point = Point { x: 1, y: 2 }
const PL: Plain = Plain { first: 3, other: 4 }
const R: u32 = probe(P, [P, P], Wrap { pts: [P, P] }, [PL, PL])
out: u32
impl Point {
  const fn first(self) -> Other { Other { z: self.x, w: self.y } }
}
fn main() { out += R }
"#;

#[test]
fn array_builtins_beat_element_members_of_the_same_name() {
    recant_syntax::parse_checked(SHADOWED).unwrap();
    let mut c = Client::start();
    c.initialize();
    for expr in [
        "ps.first()",
        "(ps.first())",
        "wr.pts.first()",
        "ps.reverse().first()",
        "ps.take::<1>().first()",
        "ps.slice::<0, 1>().first()",
        "ps.concat(ps).first()",
        "ps.repeat::<2>().first()",
    ] {
        let line = format!("  let q = {expr}.\n");
        let text = SHADOWED.replacen("  a + b", &format!("{line}  a + b"), 1);
        assert_eq!(
            completions(&mut c, &text, line.trim_end_matches('\n')),
            ["x", "y", "first"],
            "{expr}"
        );
    }
    for expr in ["p.first()", "ps.first().first()"] {
        let line = format!("  let q = {expr}.\n");
        let text = SHADOWED.replacen("  a + b", &format!("{line}  a + b"), 1);
        assert_eq!(
            completions(&mut c, &text, line.trim_end_matches('\n')),
            ["z", "w"],
            "{expr}"
        );
    }
    let line = "  let q = pls.first().\n";
    let text = SHADOWED.replacen("  a + b", &format!("{line}  a + b"), 1);
    assert_eq!(
        completions(&mut c, &text, line.trim_end_matches('\n')),
        ["first", "other"]
    );
    let line = "  let q = p.last().\n";
    let text = SHADOWED.replacen("  a + b", &format!("{line}  a + b"), 1);
    assert_eq!(
        completions(&mut c, &text, line.trim_end_matches('\n')),
        [""; 0]
    );
    c.open(URI, SHADOWED);
    let x_pos = SHADOWED.find("ps.first().x").unwrap() + "ps.first().".len();
    let x_hover = c.result("textDocument/hover", at(URI, SHADOWED, x_pos));
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    assert!(
        field(field(&x_hover, "contents"), "value")
            .str()
            .unwrap()
            .contains("field · u32")
    );
    let x_def = c.result("textDocument/definition", at(URI, SHADOWED, x_pos));
    assert_eq!(
        byte(SHADOWED, field(field(&x_def, "range"), "start")),
        SHADOWED.find("x: u32").unwrap()
    );
    let arr_first_pos = SHADOWED.find("ps.first().x").unwrap() + "ps.".len();
    let arr_first_hover = c.result("textDocument/hover", at(URI, SHADOWED, arr_first_pos));
    assert!(
        field(field(&arr_first_hover, "contents"), "value")
            .str()
            .unwrap()
            .contains("built-in const method")
    );
    let invalid = SHADOWED.replacen("ps.first().x", "ps.first().z", 1);
    c.open(URI, &invalid);
    let bad_pos = invalid.find("ps.first().z").unwrap() + "ps.first().".len();
    assert_eq!(
        c.result("textDocument/hover", at(URI, &invalid, bad_pos)),
        Json::Null
    );
    c.close();
}
