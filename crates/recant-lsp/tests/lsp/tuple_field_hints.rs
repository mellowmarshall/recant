#![doc = "Constant tuple field and destructured array inlay hints over LSP stdio."]

use crate::json::{Json, object};
use crate::protocol::*;

pub(crate) const URI: &str = "file:///lsp-v18/main.rc";

pub(crate) const SOURCE: &str = r#"edition "2027"
const N = 2
const P = (1 < 2, 3 as u8)
const Q = (N == 2, N)
const R = (u8::MAX, !(1 < 2), 5 as i16)
const NEST = ((1 < 2, 3 as u8), u16::MIN)
const LIM = (i8::MIN, u16::MAX, u64::BYTES)
const NOTX = !(1 < 2)
const NOTW = !0
const PAIR = (b"ab", b"cd")
const PN = ((b"a", b"bc"), 7 as u8)
const B = b"abc"
const ARRS = ([1 as u8, 2 as u8], 3 as u8)
const fn probe(one: u32, flag: bool, small: u8) -> u32 {
  one
}
out: u32
fn main() { out += probe(1, true, 2) }
"#;

pub(crate) const TAIL: &str = "  one\n}";

pub(crate) fn probed(lets: &str) -> String {
    SOURCE.replacen(TAIL, &format!("{lets}{TAIL}"), 1)
}

pub(crate) fn sound(lets: &str) -> bool {
    recant_syntax::parse_checked(&probed(lets)).is_ok()
}

pub(crate) fn hints(c: &mut Client, text: &str) -> Vec<(usize, String)> {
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

pub(crate) fn wrong(label: &str) -> &'static str {
    if label == ": u32" { ": bool" } else { ": u32" }
}

pub(crate) fn checked(c: &mut Client, rows: &[(&str, &[&str])]) {
    for (lets, expected) in rows {
        let body: String = lets.split("; ").map(|s| format!("  {s}\n")).collect();
        let text = probed(&body);
        recant_syntax::parse_checked(&text).unwrap_or_else(|e| panic!("{e:?}\n{text}"));
        c.open(URI, &text);
        let got = hints(c, &text);
        assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{lets}");
        let named: Vec<String> = got
            .iter()
            .map(|(at, label)| {
                let name = text[..*at].rsplit([' ', '(', '[']).next().unwrap();
                format!("{name}{label}")
            })
            .collect();
        assert_eq!(&named, expected, "{lets}");
        for hint in named {
            let (name, label) = hint.split_at(hint.find(':').unwrap());
            assert!(
                sound(&format!("{body}  let chk{label} = {name}\n")),
                "{hint}"
            );
            let other = wrong(label);
            assert!(
                !sound(&format!("{body}  let chk{other} = {name}\n")),
                "{lets}: {name}{other}"
            );
        }
    }
}

pub(crate) fn labels(c: &mut Client, lets: &str, expr: &str) -> Vec<String> {
    let line = format!("  let probe = {expr}.");
    let text = probed(&format!("{lets}{line}\n"));
    let offset = text.find(&line).unwrap() + line.len();
    c.open(URI, &text);
    c.result("textDocument/completion", at(URI, &text, offset))
        .array()
        .unwrap()
        .iter()
        .map(|item| field(item, "label").str().unwrap().to_owned())
        .collect()
}

pub(crate) fn has(list: &[String], names: &[&str]) -> bool {
    names.iter().all(|n| list.iter().any(|l| l == n))
}

pub(crate) fn lacks(list: &[String], names: &[&str]) -> bool {
    names.iter().all(|n| !list.iter().any(|l| l == n))
}

pub(crate) fn hover(c: &mut Client, lets: &str, name: &str) -> String {
    let text = probed(&format!("{lets}  let seen = {name}\n"));
    c.open(URI, &text);
    let offset = text.find(&format!("seen = {name}")).unwrap() + "seen = ".len();
    let note = c.result("textDocument/hover", at(URI, &text, offset));
    field(field(&note, "contents"), "value")
        .str()
        .unwrap()
        .to_owned()
}

#[test]
fn constant_tuple_fields_hint_their_exact_type() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut c = Client::start();
    c.initialize();
    checked(
        &mut c,
        &[
            ("let p0 = P.0", &["p0: bool"]),
            ("let p1 = P.1", &["p1: u8"]),
            ("let q0 = Q.0", &["q0: bool"]),
            ("let q1 = Q.1", &["q1: u32"]),
            ("let r0 = R.0", &["r0: u8"]),
            ("let r1 = R.1", &["r1: bool"]),
            ("let r2 = R.2", &["r2: i16"]),
            ("let n00 = NEST.0.0", &["n00: bool"]),
            ("let n01 = NEST.0.1", &["n01: u8"]),
            ("let n0 = NEST.0", &["n0: (bool, u8)"]),
            ("let n1 = NEST.1", &["n1: u16"]),
            ("let l0 = LIM.0", &["l0: i8"]),
            ("let l1 = LIM.1", &["l1: u16"]),
            ("let l2 = LIM.2", &["l2: u32"]),
            ("let a0 = ARRS.0", &["a0: [u8; 2]"]),
            ("let a1 = ARRS.1", &["a1: u8"]),
            ("let p = P", &["p: (bool, u8)"]),
            ("let r = R", &["r: (u8, bool, i16)"]),
            ("let nest = NEST", &["nest: ((bool, u8), u16)"]),
            ("let lim = LIM", &["lim: (i8, u16, u32)"]),
            ("let (pa, pb) = P", &["pa: bool", "pb: u8"]),
            ("let (qa, qb) = Q", &["qa: bool", "qb: u32"]),
            ("let (ra, rb, rc) = R", &["ra: u8", "rb: bool", "rc: i16"]),
            (
                "let ((na, nb), nc) = NEST",
                &["na: bool", "nb: u8", "nc: u16"],
            ),
            ("let (a, b, c) = LIM", &["a: i8", "b: u16", "c: u32"]),
            (
                "let (x, (y, z)) = (R.1, NEST.0)",
                &["x: bool", "y: bool", "z: u8"],
            ),
            ("let (x, y) = (R.0, LIM.1)", &["x: u8", "y: u16"]),
            ("let q = PAIR", &[]),
            ("let qn = PN", &[]),
            ("let bs = B", &[]),
            ("let q0 = PAIR.0", &[]),
            ("let inner = PN.0", &[]),
            ("let pn1 = PN.1", &["pn1: u8"]),
            ("let (x, y) = ((1 as u8, 2 as u16))", &["x: u8", "y: u16"]),
            ("let ((x2, y2), n2) = PN", &["n2: u8"]),
            ("let (bs, n) = (b\"ab\", 1 as u8)", &["n: u8"]),
        ],
    );
    for value in ["P.0", "Q.0", "R.1", "NEST.0.0", "PAIR.0", "PN.0", "B"] {
        assert!(!sound(&format!("  let chk: u32 = {value}\n")), "{value}");
        let got = labels(&mut c, "", value);
        assert!(
            lacks(&got, &["count_ones", "swap_bytes"]),
            "{value}: {got:?}"
        );
        assert!(!sound(&format!("  let chk = {value}.count_ones()\n")));
    }
    for (value, present, absent) in [
        ("R.0", ["count_ones", "is_ascii_digit"], "unsigned_abs"),
        ("NEST.0.1", ["count_ones", "is_ascii_digit"], "unsigned_abs"),
        ("LIM.0", ["count_ones", "unsigned_abs"], "is_ascii_digit"),
        ("R.2", ["swap_bytes", "unsigned_abs"], "is_ascii_digit"),
        ("NEST.1", ["count_ones", "swap_bytes"], "unsigned_abs"),
    ] {
        let got = labels(&mut c, "", value);
        assert!(
            has(&got, &present) && lacks(&got, &[absent]),
            "{value}: {got:?}"
        );
        for method in present {
            assert!(
                sound(&format!("  let chk = {value}.{method}()\n")),
                "{value}"
            );
        }
        assert!(
            !sound(&format!("  let chk = {value}.{absent}()\n")),
            "{value}"
        );
    }
    c.close();
}

const ARRAYS: &str = r#"  let (ar, br) = ([1 as u8, 2 as u8], 3 as u8)
  let (ar2, br2) = ([1, 2], 3)
  let (c, dr) = (3 as u8, [1 as u16, 2 as u16])
  let (rep, n) = ([0 as u8; 4], 1 as u16)
  let (mat, w) = ([[1 as u8, 2 as u8], [3 as u8, 4 as u8]], 1 as u8)
  let (flags, k) = ([!flag, 1 < 2], small)
  let ((bx, by), bz) = ((1 as u8, [2 as u16, 3 as u16]), u8::MAX)
  let (ca, cb) = ARRS
  let [[x, y], z] = [[1 as u8, 2 as u8], [3 as u8, 4 as u8]]
  let ([s, t], u) = ([1 as i8, 2 as i8], 3 as u8)
"#;

#[test]
fn arrays_inside_destructured_tuples_keep_their_shape() {
    let mut c = Client::start();
    c.initialize();
    let text = probed(ARRAYS);
    recant_syntax::parse_checked(&text).unwrap_or_else(|e| panic!("{e:?}"));
    c.open(URI, &text);
    let got = hints(&mut c, &text);
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    let named: Vec<(&str, &str)> = got
        .iter()
        .map(|(at, label)| {
            (
                text[..*at].rsplit([' ', '(', '[']).next().unwrap(),
                label.as_str(),
            )
        })
        .collect();
    let scalars = [
        ("br", ": u8"),
        ("br2", ": u32"),
        ("c", ": u8"),
        ("n", ": u16"),
        ("w", ": u8"),
        ("k", ": u8"),
        ("bx", ": u8"),
        ("bz", ": u8"),
        ("cb", ": u8"),
        ("x", ": u8"),
        ("y", ": u8"),
        ("s", ": i8"),
        ("t", ": i8"),
        ("u", ": u8"),
    ];
    assert_eq!(named, scalars);
    for (name, label) in scalars {
        assert!(
            sound(&format!("{ARRAYS}  let chk{label} = {name}\n")),
            "{name}"
        );
        let other = wrong(label);
        assert!(
            !sound(&format!("{ARRAYS}  let chk{other} = {name}\n")),
            "{name}"
        );
        let note = hover(&mut c, ARRAYS, name);
        assert!(
            note.contains(&format!("· {}", &label[2..])),
            "{name}: {note}"
        );
    }
    let arrays = [
        ("ar", "[u8; 2]", "u8"),
        ("ar2", "[u32; 2]", "u32"),
        ("dr", "[u16; 2]", "u16"),
        ("rep", "[u8; 4]", "u8"),
        ("mat", "[[u8; 2]; 2]", "[u8; 2]"),
        ("flags", "[bool; 2]", "bool"),
        ("by", "[u16; 2]", "u16"),
        ("ca", "[u8; 2]", "u8"),
        ("z", "[u8; 2]", "u8"),
    ];
    let rows: Vec<(String, [String; 1])> = arrays
        .iter()
        .flat_map(|(name, ty, item)| {
            [
                (format!("let whole = {name}"), [format!("whole: {ty}")]),
                (format!("let size = {name}.len()"), ["size: u32".to_owned()]),
                (format!("let head = {name}[0]"), [format!("head: {item}")]),
                (
                    format!("let head = {name}.first()"),
                    [format!("head: {item}")],
                ),
            ]
        })
        .collect();
    for (statement, expected) in &rows {
        let lets = format!("{ARRAYS}  {statement}\n");
        let text = probed(&lets);
        recant_syntax::parse_checked(&text).unwrap_or_else(|e| panic!("{e:?}\n{statement}"));
        c.open(URI, &text);
        let got = hints(&mut c, &text);
        let (at, label) = got.last().unwrap();
        let name = text[..*at].rsplit(' ').next().unwrap();
        assert_eq!(format!("{name}{label}"), expected[0], "{statement}");
        let typed = statement.replacen(name, &format!("{name}{label}"), 1);
        assert!(sound(&format!("{ARRAYS}  {typed}\n")), "{typed}");
        let other = statement.replacen(name, &format!("{name}{}", wrong(label)), 1);
        assert!(
            *label == ": u32" || !sound(&format!("{ARRAYS}  {other}\n")),
            "{other}"
        );
    }
    for (name, ty, item) in arrays {
        assert!(
            sound(&format!("{ARRAYS}  let chk: {ty} = {name}\n")),
            "{name}"
        );
        assert!(
            !sound(&format!("{ARRAYS}  let chk: {item} = {name}\n")),
            "{name}"
        );
        let note = hover(&mut c, ARRAYS, name);
        assert!(note.contains(&format!("· {ty}")), "{name}: {note}");
        let got = labels(&mut c, ARRAYS, name);
        assert!(has(&got, &["len", "first", "reverse"]), "{name}: {got:?}");
        assert!(
            lacks(&got, &["count_ones", "swap_bytes"]),
            "{name}: {got:?}"
        );
        assert!(!sound(&format!(
            "{ARRAYS}  let chk = {name}.count_ones()\n"
        )));
    }
    c.close();
}
