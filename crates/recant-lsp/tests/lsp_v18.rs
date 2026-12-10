#![doc = "LSP precision v18 over stdio: exact types for fields of constant tuples, array shapes kept through destructured tuples, scalar limits, and logical negation."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///lsp-v18/main.rc";

const SOURCE: &str = r#"edition "2027"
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

const TAIL: &str = "  one\n}";

fn probed(lets: &str) -> String {
    SOURCE.replacen(TAIL, &format!("{lets}{TAIL}"), 1)
}

fn sound(lets: &str) -> bool {
    recant_syntax::parse_checked(&probed(lets)).is_ok()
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

fn wrong(label: &str) -> &'static str {
    if label == ": u32" { ": bool" } else { ": u32" }
}

fn checked(c: &mut Client, rows: &[(&str, &[&str])]) {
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

fn labels(c: &mut Client, lets: &str, expr: &str) -> Vec<String> {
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

fn has(list: &[String], names: &[&str]) -> bool {
    names.iter().all(|n| list.iter().any(|l| l == n))
}

fn lacks(list: &[String], names: &[&str]) -> bool {
    names.iter().all(|n| !list.iter().any(|l| l == n))
}

fn hover(c: &mut Client, lets: &str, name: &str) -> String {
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

#[test]
fn scalar_limits_keep_their_owner_type() {
    let mut c = Client::start();
    c.initialize();
    checked(
        &mut c,
        &[
            ("let (aa, bb) = (u8::MAX, 1 as u16)", &["aa: u8", "bb: u16"]),
            ("let (aa, bb) = (i8::MIN, u64::MAX)", &["aa: i8", "bb: u64"]),
            (
                "let (aa, bb) = (i16::BITS, u64::BYTES)",
                &["aa: u32", "bb: u32"],
            ),
            (
                "let (aa, bb) = ((u8::MAX), (i64::MIN))",
                &["aa: u8", "bb: i64"],
            ),
            (
                "let (aa, bb) = (u8::MAX - 1, u8::MAX as u16)",
                &["aa: u8", "bb: u16"],
            ),
            (
                "let (aa, bb) = (u8::MAX.count_ones(), i8::MIN.unsigned_abs())",
                &["aa: u32", "bb: u8"],
            ),
            (
                "let (aa, bb) = (u8::MAX == 3, [u16::MAX, 1])",
                &["aa: bool"],
            ),
            (
                "let am = u8::MAX; let ab = i16::BITS",
                &["am: u8", "ab: u32"],
            ),
            ("let lim = (i8::MIN, u16::MAX)", &["lim: (i8, u16)"]),
            (
                "let (aa, bb) = (u8::MAX, 1 as u16); let bits = aa.count_ones()",
                &["aa: u8", "bb: u16", "bits: u32"],
            ),
            (
                "let (sl, bb) = (i8::MIN, 1 as u16); let size = sl.unsigned_abs()",
                &["sl: i8", "bb: u16", "size: u8"],
            ),
        ],
    );
    let lets = "  let (aa, sl, wide) = (u8::MAX, i8::MIN, u64::BITS)\n";
    for (name, ty, present, absent) in [
        ("aa", "u8", "is_ascii_digit", "unsigned_abs"),
        ("sl", "i8", "unsigned_abs", "is_ascii_digit"),
        ("wide", "u32", "count_ones", "unsigned_abs"),
    ] {
        let got = labels(&mut c, lets, name);
        assert!(has(&got, &[present, "count_ones"]), "{name}: {got:?}");
        assert!(lacks(&got, &[absent]), "{name}: {got:?}");
        assert!(
            sound(&format!("{lets}  let chk = {name}.{present}()\n")),
            "{name}"
        );
        assert!(
            !sound(&format!("{lets}  let chk = {name}.{absent}()\n")),
            "{name}"
        );
        let note = hover(&mut c, lets, name);
        assert!(note.contains(&format!("· {ty}")), "{name}: {note}");
    }
    assert!(!sound("  let neg = -u8::MAX\n"));
    c.close();
}

#[test]
fn logical_negation_is_bool_and_complement_keeps_its_integer() {
    let mut c = Client::start();
    c.initialize();
    checked(
        &mut c,
        &[
            ("let s2 = !(1 < 2)", &["s2: bool"]),
            ("let (r, s) = (1 < 2, !(1 < 2))", &["r: bool", "s: bool"]),
            ("let b = !flag", &["b: bool"]),
            ("let b2 = !(one == one && one < one)", &["b2: bool"]),
            ("let b3 = !!flag", &["b3: bool"]),
            ("let b4 = !0", &["b4: bool"]),
            ("let s3 = !flag && flag", &["s3: bool"]),
            ("let s4 = !(1 < 2) == flag", &["s4: bool"]),
            ("let s5 = (!flag)", &["s5: bool"]),
            ("let x = one < one; let y = !x", &["x: bool", "y: bool"]),
            ("let (r, s) = ((!flag), !!flag)", &["r: bool", "s: bool"]),
            ("let (r, s) = (!NOTX, N)", &["r: bool", "s: u32"]),
            ("let (r, s) = (!flag as u8, flag)", &["r: u8", "s: bool"]),
            ("let t = (1 < 2, !flag)", &["t: (bool, bool)"]),
            ("let arr = [!flag, flag]", &["arr: [bool; 2]"]),
            ("let b7 = ~one", &["b7: u32"]),
            ("let (r, s) = (~one, !flag)", &["r: u32", "s: bool"]),
            (
                "let (tt, tu) = (~one, ~(1 as i16))",
                &["tt: u32", "tu: i16"],
            ),
            (
                "let (tw, tz) = (~~one, ~(1 as u64))",
                &["tw: u32", "tz: u64"],
            ),
            ("let (r, s) = (-1, !(flag))", &["s: bool"]),
            ("let (r, s) = (1 << 2, small << 1)", &["r: u32", "s: u8"]),
        ],
    );
    let cast_lets = concat!(
        "  let c1 = !flag as u8\n",
        "  let c2 = !flag as u8 as u16\n",
        "  let c3 = !(one == one) as u32\n",
        "  let (tt, tu) = (~one, ~(1 as i16))\n",
    );
    for name in ["c1", "c2", "c3", "tt"] {
        let got = labels(&mut c, cast_lets, name);
        assert!(
            got.iter().any(|l| l == "count_ones") && got.iter().any(|l| l == "wrapping_add"),
            "{name}: {got:?}"
        );
        assert!(sound(&format!(
            "{cast_lets}  let chk = {name}.count_ones()\n"
        )));
    }
    let tu_got = labels(&mut c, cast_lets, "tu");
    assert!(tu_got.iter().any(|l| l == "unsigned_abs"), "tu: {tu_got:?}");
    assert!(hover(&mut c, cast_lets, "tu").contains("· i16"));
    assert!(sound(&format!(
        "{cast_lets}  let chk = tu.unsigned_abs()\n"
    )));
    for (name, value) in [("nx", "NOTX"), ("nw", "NOTW")] {
        let text = probed(&format!("  let {name} = {value}\n"));
        c.open(URI, &text);
        let got = hints(&mut c, &text);
        assert_eq!(got.len(), 1, "{value}");
        assert_eq!(got[0].1, ": bool", "{value}");
        assert!(sound(&format!("  let {name}: bool = {value}\n")), "{value}");
    }
    for invalid in ["!one", "!small", "!(one)", "~small", "~flag"] {
        assert!(!sound(&format!("  let chk = {invalid}\n")), "{invalid}");
    }
    let lets = "  let (r, s) = (1 < 2, !(1 < 2))\n  let b = !flag\n";
    for name in ["r", "s"] {
        let note = hover(&mut c, lets, name);
        assert!(note.contains("· bool"), "{name}: {note}");
    }
    for name in ["r", "s", "b"] {
        let got = labels(&mut c, lets, name);
        assert!(
            lacks(&got, &["count_ones", "swap_bytes"]),
            "{name}: {got:?}"
        );
        assert!(!sound(&format!("{lets}  let chk = {name}.count_ones()\n")));
    }
    c.close();
}

#[test]
fn loop_patterns_follow_the_same_element_types() {
    let mut c = Client::start();
    c.initialize();
    for (head, name, label) in [
        ("for (fa, fb) in [(u8::MAX, !flag)]", "fa", Some(": u8")),
        ("for (fa, fb) in [(u8::MAX, !flag)]", "fb", Some(": bool")),
        ("for (fa, fb) in [(i8::MIN, 1 < 2)]", "fa", Some(": i8")),
        (
            "for (fa, fb) in [([1 as u8, 2 as u8], 3 as u8)]",
            "fb",
            Some(": u8"),
        ),
        (
            "for (fa, fb) in [([1 as u8, 2 as u8], 3 as u8)]",
            "fa",
            None,
        ),
        (
            "for fa in [[1 as u8, 2 as u8], [3 as u8, 4 as u8]]",
            "fa",
            None,
        ),
        (
            "for [fa, fb] in [[1 as u8, 2 as u8], [3 as u8, 4 as u8]]",
            "fa",
            Some(": u8"),
        ),
        ("for fa in [u8::MAX, 1]", "fa", Some(": u8")),
        ("for fa in [!flag, flag]", "fa", Some(": bool")),
    ] {
        let body = |inner: &str| format!("  {head} {{\n{inner}  }}\n");
        let text = probed(&body(&format!("    let seen = {name}\n")));
        recant_syntax::parse_checked(&text).unwrap_or_else(|e| panic!("{e:?}\n{head}"));
        c.open(URI, &text);
        let got = hints(&mut c, &text);
        assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{head}");
        let seen = got
            .iter()
            .find(|(at, _)| text[..*at].ends_with("seen"))
            .map(|(_, label)| label.as_str());
        assert_eq!(seen, label, "{head}: {name}");
        let bound = got
            .iter()
            .find(|(at, _)| !text[..*at].ends_with("seen") && text[..*at].ends_with(name))
            .map(|(_, label)| label.as_str());
        assert_eq!(bound, label, "{head}: {name}: {got:?}");
        assert!(
            got.iter().all(|(at, hint)| {
                let prefix = &text[..*at];
                if prefix.ends_with("seen") || prefix.ends_with(name) {
                    Some(hint.as_str()) == label
                } else {
                    matches!(hint.as_str(), ": u8" | ": i8" | ": bool")
                }
            }),
            "{head}: {got:?}"
        );
        match label {
            Some(label) => {
                assert!(
                    sound(&body(&format!("    let chk{label} = {name}\n"))),
                    "{head}"
                );
                let other = wrong(label);
                assert!(
                    !sound(&body(&format!("    let chk{other} = {name}\n"))),
                    "{head}"
                );
            }
            None => assert!(
                !sound(&body(&format!("    let chk: u8 = {name}\n"))),
                "{head}"
            ),
        }
    }
    c.close();
}

#[test]
fn cyclic_constants_and_incomplete_edits_never_hint_a_guess() {
    let mut c = Client::start();
    c.initialize();
    let cyclic = SOURCE.replacen(
        "const N = 2\n",
        "const N = 2\nconst CA = (CB.0, !CB.1)\nconst CB = (CA.0, !CA.1)\nconst CC = !CC\n",
        1,
    );
    let lets = "  let a = CA.0\n  let b = CB.1\n  let (x, y) = CA\n  let w = CC\n  let (p, q) = (CC, CA.1)\n";
    let text = cyclic.replacen(TAIL, &format!("{lets}{TAIL}"), 1);
    assert!(recant_syntax::parse_checked(&text).is_err());
    c.open(URI, &text);
    let got = hints(&mut c, &text);
    let named: Vec<String> = got
        .iter()
        .map(|(at, label)| format!("{}{label}", text[..*at].rsplit([' ', '(']).next().unwrap()))
        .collect();
    assert_eq!(named, ["w: bool", "p: bool"]);
    for cut in [
        "  let (ar, br) = ([1 as u8, 2 as u8], 3 as u8",
        "  let (ar, br) = ([1 as u8, 2 as u8",
        "  let (ar, br) = (",
        "  let (ar, br) = ([",
        "  let (aa, bb) = (u8::, 1)",
        "  let (aa, bb) = (u8::MAX,",
        "  let (r, s) = (1 < 2, !(",
        "  let p0 = P.",
        "  let n = NEST.0.",
        "  let [a, b] = (1 as u8, 2 as u8)",
        "  let (a, b) = [1 as u8, 2 as u8]",
    ] {
        let text = probed(&format!("{cut}\n"));
        assert!(recant_syntax::parse_checked(&text).is_err(), "{cut}");
        c.open(URI, &text);
        let got = hints(&mut c, &text);
        assert!(got.is_empty(), "{cut}: {got:?}");
        let offset = text.find(cut).unwrap() + cut.len();
        c.result("textDocument/completion", at(URI, &text, offset));
        c.result("textDocument/hover", at(URI, &text, offset - 1));
    }
    c.close();
}
