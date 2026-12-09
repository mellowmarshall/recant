#![doc = "LSP precision v17 over stdio: exact or absent hints on references to constants, cast target types through destructured const fn patterns, and split tuple hints for arrays of structs whose fields are type aliases."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///lsp-v17/main.rc";

const SOURCE: &str = r#"edition "2027"
const PAIR = (b"ab", b"cd")
const PN = ((b"a", b"bc"), 7 as u8)
const BS = b"abc"
const N = 42
const X: u8 = 5
const W = u32::BITS
const T = (1 as u8, 2 as u16)
const TT = ((1 as u8, 2 as u16), 3 as i8)
const U = (1, 2)
const NEG = -1
const C8 = 7 as u8
const FL = 1 < 2
const SUM = N + 1
const X2 = X
const fn probe(one: u32) -> u32 {
  one
}
const LATE = (b"ab", 3 as u8)
const R: u32 = probe(1)
out: u32
fn main() { out += R }
"#;

const TAIL: &str = "  one\n}";

const CASTS: &str = r#"  let ((x, y), n) = ((b"a", b"bc"), 7 as u8)
  let (a, b) = (1 as u16, -2 as i8)
  let (p, q) = (0xFF as u8, 100 as u64)
  let ((x2, y2), n2) = PN
  let (c, d) = (1, 2)
  let (e, f) = ((7 as u8), (one))
  let (g, h) = (one + 1, 3 as u8 + 4 as u8)
  let (i, j) = (true, 1 as u16 == 2 as u16)
  let (k, l) = (X + 1, C8 + 1)
  let (t0, t1) = T
"#;

fn probed(lets: &str) -> String {
    SOURCE.replacen(TAIL, &format!("{lets}{TAIL}"), 1)
}

fn sound(lets: &str) -> bool {
    recant_syntax::parse_checked(&probed(lets)).is_ok()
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

fn named<'a>(text: &'a str, got: &'a [(usize, String)]) -> Vec<(&'a str, &'a str)> {
    got.iter()
        .map(|(at, label)| {
            (
                text[..*at].rsplit([' ', '(']).next().unwrap(),
                label.as_str(),
            )
        })
        .collect()
}

fn hinted(c: &mut Client, source: &str, expected: &[(&str, &str)]) {
    recant_syntax::parse_checked(source).unwrap_or_else(|e| panic!("{e:?}\n{source}"));
    c.open(URI, source);
    let got = hints(c, source);
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{source}");
    assert_eq!(named(source, &got), expected, "{source}");
    let mut annotated = source.to_owned();
    for (at, label) in got.iter().rev() {
        annotated.insert_str(*at, label);
    }
    recant_syntax::parse_checked(&annotated).unwrap_or_else(|e| panic!("{e:?}\n{annotated}"));
    c.open(URI, &annotated);
    assert!(hints(c, &annotated).is_empty(), "{annotated}");
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{annotated}");
}

fn evaluated(c: &mut Client, lets: &[(&str, &str)]) {
    let body: String = lets
        .iter()
        .map(|(statement, _)| format!("  {statement}\n"))
        .collect();
    let expected: Vec<(&str, &str)> = lets
        .iter()
        .filter(|(_, hint)| !hint.is_empty())
        .map(|(statement, hint)| (statement.split(' ').nth(1).unwrap(), *hint))
        .collect();
    hinted(c, &probed(&body), &expected);
}

#[test]
fn references_to_constants_hint_their_exact_type_or_nothing() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut c = Client::start();
    c.initialize();
    evaluated(
        &mut c,
        &[
            ("let q = PAIR", ""),
            ("let qn = PN", ""),
            ("let bs = BS", ""),
            ("let late = LATE", ""),
            ("let q0 = PAIR.0", ""),
            ("let inner = PN.0", ""),
            ("let n = N", ": u32"),
            ("let x = X", ": u8"),
            ("let w = W", ": u32"),
            ("let t = T", ": (u8, u16)"),
            ("let tt = TT", ": ((u8, u16), i8)"),
            ("let u = U", ": (u32, u32)"),
            ("let neg = NEG", ": u32"),
            ("let c8 = C8", ": u8"),
            ("let fl = FL", ": bool"),
            ("let sum = SUM", ": u32"),
            ("let x2 = X2", ": u8"),
            ("let xs = X + 1", ": u8"),
            ("let pn1 = PN.1", ": u8"),
            ("let late1 = LATE.1", ": u8"),
            ("let t0 = T.0", ": u8"),
            ("let t1 = T.1", ": u16"),
            ("let tt0 = TT.0", ": (u8, u16)"),
            ("let tt1 = TT.1", ": i8"),
            ("let size = BS.len()", ": u32"),
            ("let ascii = BS.is_ascii()", ": bool"),
        ],
    );
    for value in [
        "PAIR", "PN", "BS", "LATE", "PAIR.0", "PN.0", "X", "T", "TT", "C8", "PN.1", "T.0",
    ] {
        assert!(!sound(&format!("  let probe: u32 = {value}\n")), "{value}");
    }
    for (ty, value) in [
        ("u32", "N"),
        ("u8", "X"),
        ("(u8, u16)", "T"),
        ("((u8, u16), i8)", "TT"),
        ("(u32, u32)", "U"),
        ("u8", "PN.1"),
        ("bool", "FL"),
    ] {
        assert!(sound(&format!("  let probe: {ty} = {value}\n")), "{value}");
    }
    for tuple in ["PAIR", "PN", "LATE", "T"] {
        let got = labels(&mut c, "", tuple);
        assert!(
            lacks(&got, &["len", "count_ones", "is_ascii", "swap_bytes"]),
            "{tuple}: {got:?}"
        );
        assert!(!sound(&format!("  let probe = {tuple}.count_ones()\n")));
    }
    for (expr, method) in [
        ("LATE.1", "count_ones"),
        ("LATE.0", "len"),
        ("PN.1", "count_ones"),
        ("N", "pow"),
    ] {
        let got = labels(&mut c, "", expr);
        assert!(has(&got, &[method]), "{expr}: {got:?}");
    }
    c.close();
}

#[test]
fn destructured_casts_keep_their_target_scalar_type() {
    let mut c = Client::start();
    c.initialize();
    let text = probed(CASTS);
    recant_syntax::parse_checked(&text).unwrap_or_else(|e| panic!("{e:?}"));
    c.open(URI, &text);
    let got = hints(&mut c, &text);
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    let expected = [
        ("n", ": u8"),
        ("a", ": u16"),
        ("b", ": i8"),
        ("p", ": u8"),
        ("q", ": u64"),
        ("n2", ": u8"),
        ("c", ": u32"),
        ("d", ": u32"),
        ("e", ": u8"),
        ("f", ": u32"),
        ("g", ": u32"),
        ("h", ": u8"),
        ("i", ": bool"),
        ("j", ": bool"),
        ("k", ": u8"),
        ("l", ": u8"),
        ("t0", ": u8"),
        ("t1", ": u16"),
    ];
    assert_eq!(named(&text, &got), expected);
    for (name, label) in expected {
        assert!(
            sound(&format!("{CASTS}  let typed{label} = {name}\n")),
            "{name}{label}"
        );
        assert_eq!(
            sound(&format!("{CASTS}  let typed: u32 = {name}\n")),
            label == ": u32",
            "{name}"
        );
        let hover = format!("{CASTS}  let typed = {name}\n");
        let text = probed(&hover);
        c.open(URI, &text);
        let offset = text.find(&format!("typed = {name}")).unwrap() + "typed = ".len();
        let note = c.result("textDocument/hover", at(URI, &text, offset));
        let note = field(field(&note, "contents"), "value").str().unwrap();
        assert!(
            note.contains(&format!("· {}", &label[2..])),
            "{name}: {note}"
        );
    }
    for name in ["x", "y", "x2", "y2"] {
        assert!(
            !sound(&format!("{CASTS}  let typed: u32 = {name}\n")),
            "{name}"
        );
        let got = labels(&mut c, CASTS, name);
        assert!(lacks(&got, &["count_ones"]), "{name}: {got:?}");
    }
    const SIGNED: [&str; 2] = ["unsigned_abs", "is_negative"];
    const BYTE: [&str; 1] = ["is_ascii_digit"];
    for name in ["n", "p", "n2", "e", "h", "k", "l", "t0"] {
        let got = labels(&mut c, CASTS, name);
        assert!(has(&got, &["count_ones", "swap_bytes"]), "{name}: {got:?}");
        assert!(has(&got, &BYTE) && lacks(&got, &SIGNED), "{name}: {got:?}");
    }
    for name in ["a", "q", "c", "d", "f", "g", "t1"] {
        let got = labels(&mut c, CASTS, name);
        assert!(has(&got, &["count_ones", "swap_bytes"]), "{name}: {got:?}");
        assert!(
            lacks(&got, &BYTE) && lacks(&got, &SIGNED),
            "{name}: {got:?}"
        );
    }
    let got = labels(&mut c, CASTS, "b");
    assert!(has(&got, &SIGNED) && has(&got, &["swap_bytes"]), "{got:?}");
    for (call, fine) in [
        ("n.count_ones()", true),
        ("a.swap_bytes()", true),
        ("b.unsigned_abs()", true),
        ("b.is_negative()", true),
        ("n.is_ascii_digit()", true),
        ("n.unsigned_abs()", false),
        ("a.is_negative()", false),
        ("a.is_ascii_digit()", false),
        ("x.count_ones()", false),
    ] {
        let lets = format!("{CASTS}  let probe = {call}\n");
        assert_eq!(sound(&lets), fine, "{call}");
        c.open(URI, &probed(&lets));
        c.result("textDocument/documentSymbol", doc(URI));
        assert_eq!(c.diagnostics[URI] == Json::Array(vec![]), fine, "{call}");
    }
    let methods = [
        ("bits", "a.count_ones()", ": u32"),
        ("turned", "a.swap_bytes()", ": u16"),
        ("size", "b.unsigned_abs()", ": u8"),
        ("below", "b.is_negative()", ": bool"),
    ];
    let lets: String = methods
        .iter()
        .map(|(name, call, _)| format!("  let {name} = {call}\n"))
        .collect();
    let text = probed(&format!("{CASTS}{lets}"));
    c.open(URI, &text);
    let got = hints(&mut c, &text);
    let got = named(&text, &got);
    for (name, call, label) in methods {
        assert!(got.contains(&(name, label)), "{name}: {got:?}");
        assert!(sound(&format!("{CASTS}  let {name}{label} = {call}\n")));
    }
    c.close();
}

const ALIASED: &str = r#"edition "2027"
struct Point { x: u32, y: u32 }
type Pt = Point
type P1 = Point
type P2 = P1
type Byte = u8
struct Al { p: Pt, z: u8 }
struct Ch { p: P2, z: Byte }
struct Out { a: Al, c: Ch }
type AlAlias = Al
type Als = [Al; 3]
enum Mode { A, B }
type E = Mode
type E2 = E
struct Bad { md: E }
struct Worse { md: E2, z: u8 }
type Row = [u8; 2]
type Row2 = Row
struct Arr { r: Row }
struct Arr2 { r: Row2, z: u8 }
struct Holder { b: Arr2, z: u8 }
type BadAlias = Bad
const fn probe(als: [Al; 3], chs: [Ch; 3], outs: [Out; 3], aas: [AlAlias; 3], named: Als) -> u32 {
  let head = als.split_first()
  let tail = als.split_last()
  let halves = als.split_at::<1>()
  let chained = chs.split_first()
  let nested = outs.split_last()
  let aliased = aas.split_first()
  let whole = named.split_last()
  let (first, rest) = als.split_first()
  let r = als.split_last()
  1
}
const fn refused(bads: [Bad; 3], worse: [Worse; 3], arrs: [Arr; 3], arrs2: [Arr2; 3], holders: [Holder; 3], bas: [BadAlias; 3]) -> u32 {
  let enums = bads.split_first()
  let deeper = worse.split_last()
  let rows = arrs.split_first()
  let rows2 = arrs2.split_last()
  let held = holders.split_first()
  let renamed = bas.split_first()
  2
}
out: u32
fn main() { out += 1 }
"#;

#[test]
fn structs_with_aliased_fields_hint_their_split_tuples() {
    let mut c = Client::start();
    c.initialize();
    hinted(
        &mut c,
        ALIASED,
        &[
            ("head", ": (Al, [Al; 2])"),
            ("tail", ": ([Al; 2], Al)"),
            ("halves", ": ([Al; 1], [Al; 2])"),
            ("chained", ": (Ch, [Ch; 2])"),
            ("nested", ": ([Out; 2], Out)"),
            ("aliased", ": (Al, [Al; 2])"),
            ("whole", ": ([Al; 2], Al)"),
            ("r", ": ([Al; 2], Al)"),
            ("enums", ": (Bad, [Bad; 2])"),
            ("deeper", ": ([Worse; 2], Worse)"),
            ("renamed", ": (Bad, [Bad; 2])"),
        ],
    );
    for (ty, value) in [
        ("(Arr, [Arr; 2])", "arrs.split_first()"),
        ("([Arr2; 2], Arr2)", "arrs2.split_last()"),
        ("(Holder, [Holder; 2])", "holders.split_first()"),
    ] {
        let text = ALIASED.replacen("  2\n", &format!("  let probe: {ty} = {value}\n  2\n"), 1);
        assert!(recant_syntax::parse_checked(&text).is_err(), "{ty}");
    }
    for cycle in [
        "type Loop = Loop\nstruct Node { p: Loop, z: u8 }",
        "type A = B\ntype B = A\nstruct Node { p: A, z: u8 }",
        "type Back = Node\nstruct Node { p: Back, z: u8 }",
        "type Node = Node",
    ] {
        let text = format!(
            "edition \"2027\"\n{cycle}\nconst fn probe(nodes: [Node; 3]) -> u32 {{\n  let head = nodes.split_first()\n  let tail = nodes.split_last()\n  1\n}}\nout: u32\nfn main() {{ out += 1 }}\n"
        );
        assert!(recant_syntax::parse_checked(&text).is_err(), "{cycle}");
        c.open(URI, &text);
        assert!(hints(&mut c, &text).is_empty(), "{cycle}");
    }
    let mut chain =
        String::from("edition \"2027\"\nstruct Point { x: u32, y: u32 }\ntype T0 = Point\n");
    for level in 1..12 {
        chain += &format!("type T{level} = T{}\n", level - 1);
    }
    chain += "struct Near { p: T3, z: u8 }\nstruct Far { p: T11, z: u8 }\nconst fn probe(near: [Near; 3], far: [Far; 3]) -> u32 {\n  let head = near.split_first()\n  let tail = far.split_first()\n  1\n}\nout: u32\nfn main() { out += 1 }\n";
    hinted(&mut c, &chain, &[("head", ": (Near, [Near; 2])")]);
    c.close();
}

#[test]
fn imported_constants_never_hint_a_guessed_type() {
    let lib = "edition \"2027\"\nconst PAIR = (b\"ab\", b\"cd\")\nconst T = (1 as u8, 2 as u16)\nconst BS = b\"abc\"\nconst C8 = 7 as u8\nconst N = 42\nconst X: u8 = 5\n";
    let source = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst fn probe(one: u32) -> u32 {\n  let q = lib::PAIR\n  let t = lib::T\n  let bs = lib::BS\n  let c8 = lib::C8\n  let n = lib::N\n  let x = lib::X\n  one\n}\nout: u32\nfn main() { out += probe(1) }\n";
    let mut c = Client::start();
    c.initialize();
    c.open("file:///lsp-v17/lib.rc", lib);
    c.open(URI, source);
    let got = hints(&mut c, source);
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    assert_eq!(
        named(source, &got),
        [("c8", ": u8"), ("n", ": u32"), ("x", ": u8")]
    );
    for tuple in ["lib::PAIR", "lib::T"] {
        let line = format!("  let probe = {tuple}.");
        let text = source.replacen("  one\n", &format!("{line}\n  one\n"), 1);
        c.open(URI, &text);
        let offset = text.find(&line).unwrap() + line.len();
        let got = c.result("textDocument/completion", at(URI, &text, offset));
        let got = got.encode();
        assert!(
            !got.contains("count_ones") && !got.contains("swap_bytes"),
            "{tuple}: {got}"
        );
    }
    c.close();
}
