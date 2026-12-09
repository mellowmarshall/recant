#![doc = "LSP precision v16 over stdio: transpose and flatten only on 2D+ arrays, tuple hints for arrays of nested scalar-only structs, chained index-after-field receivers, and byte strings in constant tuples."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///lsp-v16/main.rc";

const SOURCE: &str = r#"edition "2027"
struct Point { x: u32, y: u32 }
struct In { p: Point, z: u8 }
struct Deep { i: In, w: u16 }
struct Arr { arr: [u32; 2], n: u8 }
struct Tagged { p: Point, tag: [u8; 2] }
struct Holder { a: Arr, z: u8 }
enum Mode { Off, On }
struct Moded { p: Point, mode: Mode }
type Grid = [[u8; 2]; 2]
type Line = [u8; 2]
const TEXT = b"abc"
const ROWS: [([u32; 2], u8); 2] = [([1, 2], 3), ([4, 5], 6)]
const PS: [Arr; 2] = [Arr { arr: [1, 2], n: 3 }, Arr { arr: [4, 5], n: 6 }]
const DEEP: [([[u32; 3]; 2], u8); 1] = [([[1, 2, 3], [4, 5, 6]], 7)]
const PAIR = (b"hi", 42 as u32)
const P: Point = Point { x: 1, y: 2 }
const I: In = In { p: P, z: 3 }
const D: Deep = Deep { i: I, w: 4 }
const A: Arr = Arr { arr: [1, 2], n: 3 }
const T: Tagged = Tagged { p: P, tag: [1, 2] }
const H: Holder = Holder { a: A, z: 1 }
const M: Moded = Moded { p: P, mode: Mode::Off }
const DEEPS: [Deep; 3] = [D, D, D]
const TAGGED: [Tagged; 3] = [T, T, T]
const HOLDERS: [Holder; 3] = [H, H, H]
const MODED: [Moded; 3] = [M, M, M]
const LINE: Line = [1, 2]
const fn probe(one: [u32; 4], gg: [[u8; 2]; 3], pg: [[Point; 2]; 2], cube: [[[u16; 2]; 3]; 4], g: Grid, mg: [[Mode; 3]; 2], ps: [Point; 4], ins: [In; 3]) -> u32 {
  one[0]
}
const R: u32 = probe([1, 2, 3, 4], [[1, 2], [3, 4], [5, 6]], [[P, P], [P, P]], [[[1, 2]; 3]; 4], [[1, 2], [3, 4]], [[Mode::Off, Mode::On, Mode::Off], [Mode::On, Mode::On, Mode::Off]], [P, P, P, P], [I, I, I])
out: u32
fn main() { out += R }
"#;

const TAIL: &str = "  one[0]\n}";
const NONE: [&str; 0] = [];
const NESTED: [&str; 2] = ["transpose", "flatten"];
const PREDICATES: [&str; 3] = ["is_ascii", "is_ascii_lowercase", "is_ascii_digit"];

fn probed(lets: &str) -> String {
    SOURCE.replacen(TAIL, &format!("{lets}{TAIL}"), 1)
}

fn completions(c: &mut Client, expr: &str) -> Vec<(String, String)> {
    let line = format!("  let probe = {expr}.");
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

fn labels(c: &mut Client, expr: &str) -> Vec<String> {
    completions(c, expr)
        .into_iter()
        .map(|(label, _)| label)
        .collect()
}

fn accepted(c: &mut Client, expr: &str) -> bool {
    let text = probed(&format!("  let probe = {expr}\n"));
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

fn hover(c: &mut Client, text: &str, offset: usize) -> Option<String> {
    let result = c.result("textDocument/hover", at(URI, text, offset));
    (result != Json::Null).then(|| {
        field(field(&result, "contents"), "value")
            .str()
            .unwrap()
            .to_owned()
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

fn hinted(c: &mut Client, source: &str, expected: &[(&str, &str)]) {
    recant_syntax::parse_checked(source).unwrap_or_else(|e| panic!("{e:?}\n{source}"));
    c.open(URI, source);
    let got = hints(c, source);
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{source}");
    let named: Vec<(&str, &str)> = got
        .iter()
        .map(|(at, label)| (source[..*at].rsplit(' ').next().unwrap(), label.as_str()))
        .collect();
    assert_eq!(named, expected, "{source}");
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

fn sequence(got: &[String]) -> bool {
    has(got, &["len", "first", "reverse"]) && lacks(got, &["count_ones"])
}

fn integer(got: &[String]) -> bool {
    has(got, &["count_ones", "widening_mul"])
        && lacks(got, &["len", "first"])
        && lacks(got, &NESTED)
}

#[test]
fn transpose_and_flatten_are_offered_only_on_arrays_of_two_or_more_dimensions() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut c = Client::start();
    c.initialize();
    for expr in [
        "gg",
        "pg",
        "cube",
        "cube[0]",
        "g",
        "mg",
        "gg.transpose()",
        "cube.transpose().first()",
        "cube.flatten()",
        "ps.chunks::<2>()",
        "ps.windows::<2>()",
        "gg.reverse()",
        "gg.split_at::<1>().0",
        "gg.split_first().1",
        "[[1, 2], [3, 4]]",
        "DEEP[0].0",
    ] {
        let got = completions(&mut c, expr);
        assert!(
            got.iter()
                .any(|(l, d)| l == "transpose" && d == "fn transpose(self) -> [[T; R]; C]"),
            "{expr}: {got:?}"
        );
        assert!(
            got.iter()
                .any(|(l, d)| l == "flatten" && d == "fn flatten(self) -> [T; N * M]"),
            "{expr}: {got:?}"
        );
        let got = labels(&mut c, expr);
        assert!(
            sequence(&got) && lacks(&got, &PREDICATES),
            "{expr}: {got:?}"
        );
        for method in NESTED {
            assert!(accepted(&mut c, &format!("{expr}.{method}()")), "{expr}");
        }
    }
    for expr in [
        "one",
        "ps",
        "ins",
        "LINE",
        "g[0]",
        "cube[0][0]",
        "gg.first()",
        "gg.flatten()",
        "gg.transpose().first()",
        "mg.transpose()[2]",
        "ps.chunks::<2>().first()",
        "gg.split_first().0",
        "[1, 2]",
        "ROWS",
        "ROWS[0].0",
        "PS[0].arr",
        "DEEP[0].0[1]",
    ] {
        let got = labels(&mut c, expr);
        assert!(sequence(&got) && lacks(&got, &NESTED), "{expr}: {got:?}");
        for method in NESTED {
            assert!(!accepted(&mut c, &format!("{expr}.{method}()")), "{expr}");
        }
    }
    for expr in ["TEXT", "b\"ab\"", "one[0]", "gg[0][1]", "P", "ROWS[0]"] {
        let got = labels(&mut c, expr);
        assert!(lacks(&got, &NESTED), "{expr}: {got:?}");
    }
    let text = probed("  let probe = one.transpose()\n");
    c.open(URI, &text);
    let note = hover(&mut c, &text, text.find("transpose").unwrap()).unwrap();
    assert!(note.contains("fn transpose(self) -> [[T; R]; C]"), "{note}");
    c.close();
}

#[test]
fn arrays_of_nested_scalar_only_structs_hint_their_split_tuples() {
    let mut c = Client::start();
    c.initialize();
    evaluated(
        &mut c,
        &[
            ("let head = ins.split_first()", ": (In, [In; 2])"),
            ("let tail = ins.split_last()", ": ([In; 2], In)"),
            ("let halves = ins.split_at::<1>()", ": ([In; 1], [In; 2])"),
            ("let wide = ins.split_at::<2>()", ": ([In; 2], [In; 1])"),
            ("let deep = DEEPS.split_first()", ": (Deep, [Deep; 2])"),
            ("let last = DEEPS.split_last()", ": ([Deep; 2], Deep)"),
            (
                "let cut = DEEPS.split_at::<1>()",
                ": ([Deep; 1], [Deep; 2])",
            ),
            ("let flat = ps.split_first()", ": (Point, [Point; 3])"),
            ("let rest = ins.split_first().1", ": [In; 2]"),
            ("let item = ins.split_last().1", ": In"),
            ("let pair = (ins, 1 as u8)", ": ([In; 3], u8)"),
            ("let rows = gg.split_first()", ": ([u8; 2], [[u8; 2]; 2])"),
            ("let tagged = TAGGED.split_first()", ""),
            ("let ends = TAGGED.split_last()", ""),
            ("let parts = TAGGED.split_at::<1>()", ""),
            ("let holders = HOLDERS.split_first()", ""),
            ("let held = HOLDERS.split_at::<2>()", ""),
            ("let moded = MODED.split_first()", ""),
            ("let modes = mg[0].split_first()", ""),
            ("let arrays = PS.split_first()", ""),
            ("let grids = pg.split_first()", ""),
            ("let cells = pg.split_at::<1>()", ""),
        ],
    );
    for (ty, value) in [
        ("(Tagged, [Tagged; 2])", "TAGGED.split_first()"),
        ("(Holder, [Holder; 2])", "HOLDERS.split_first()"),
        ("(Arr, [Arr; 1])", "PS.split_first()"),
        ("(Mode, [Mode; 2])", "mg[0].split_first()"),
        ("([Point; 2], [[Point; 2]; 1])", "pg.split_first()"),
    ] {
        let text = probed(&format!("  let probe: {ty} = {value}\n"));
        assert!(recant_syntax::parse_checked(&text).is_err(), "{ty}");
    }
    c.close();
}

#[test]
fn cyclic_structs_end_the_hint_search_without_a_hint() {
    let mut c = Client::start();
    c.initialize();
    for cycle in [
        "struct Node { next: Node, z: u8 }",
        "struct Node { other: Peer, z: u8 }\nstruct Peer { back: Node }",
        "struct Node { a: Peer, b: Peer }\nstruct Peer { a: Node, b: Node }",
    ] {
        let text = format!(
            "edition \"2027\"\n{cycle}\nconst fn probe(nodes: [Node; 3]) -> u32 {{\n  let head = nodes.split_first()\n  let tail = nodes.split_last()\n  let halves = nodes.split_at::<1>()\n  1\n}}\nout: u32\nfn main() {{ out += 1 }}\n"
        );
        assert!(recant_syntax::parse_checked(&text).is_err(), "{cycle}");
        c.open(URI, &text);
        assert!(hints(&mut c, &text).is_empty(), "{cycle}");
    }
    let mut chain = String::from("edition \"2027\"\nstruct L0 { z: u8 }\n");
    for level in 1..12 {
        chain += &format!("struct L{level} {{ inner: L{}, z: u8 }}\n", level - 1);
    }
    chain += "const fn probe(near: [L3; 3], far: [L11; 3]) -> u32 {\n  let head = near.split_first()\n  let tail = far.split_first()\n  1\n}\nout: u32\nfn main() { out += 1 }\n";
    hinted(&mut c, &chain, &[("head", ": (L3, [L3; 2])")]);
    c.close();
}

#[test]
fn chained_index_after_field_receivers_complete_hover_and_hint() {
    let mut c = Client::start();
    c.initialize();
    let word = labels(&mut c, "(7 as u32)");
    assert!(integer(&word) && lacks(&word, &PREDICATES), "{word:?}");
    for expr in [
        "ROWS[0].0[1]",
        "ROWS[1].0[0]",
        "PS[0].arr[1]",
        "DEEP[0].0[1][2]",
        "DEEP[0].0.first()[2]",
        "rows[0].0[1]",
        "arrs[0].arr[1]",
        "(ROWS[0].0)[1]",
    ] {
        let lets = "  let rows = ROWS\n  let arrs = PS\n";
        let line = format!("  let probe = {expr}.");
        let text = probed(&format!("{lets}{line}\n"));
        c.open(URI, &text);
        let offset = text.find(&line).unwrap() + line.len();
        let got: Vec<String> = c
            .result("textDocument/completion", at(URI, &text, offset))
            .array()
            .unwrap()
            .iter()
            .map(|item| field(item, "label").str().unwrap().to_owned())
            .collect();
        assert_eq!(got, word, "{expr}");
        let call = format!("{expr}.count_ones()");
        let text = probed(&format!("{lets}  let probe = {call}\n"));
        recant_syntax::parse_checked(&text).unwrap_or_else(|e| panic!("{call}: {e:?}"));
        c.open(URI, &text);
        let method = text.find(&call).unwrap() + expr.len() + 1;
        let note = hover(&mut c, &text, method).unwrap();
        assert!(note.contains("built-in const method"), "{note}");
        assert!(note.contains("fn count_ones(self) -> u32"), "{note}");
        assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{call}");
    }
    let byte = labels(&mut c, "ROWS[0].1");
    assert!(integer(&byte) && has(&byte, &PREDICATES), "{byte:?}");
    let row = labels(&mut c, "DEEP[0].0[1]");
    assert!(sequence(&row) && lacks(&row, &NESTED), "{row:?}");
    assert_eq!(labels(&mut c, "ROWS[0]"), ["0", "1"]);
    assert_eq!(labels(&mut c, "PS[0]"), ["arr", "n"]);
    for expr in [
        "ROWS[0].2[1]",
        "ROWS[0].1[1]",
        "PS[0].n[0]",
        "ROWS[0].0[1][0]",
    ] {
        assert!(!accepted(&mut c, expr), "{expr}");
        assert_eq!(labels(&mut c, expr), NONE, "{expr}");
    }
    evaluated(
        &mut c,
        &[
            ("let cell = ROWS[0].0[1]", ": u32"),
            ("let item = PS[0].arr[1]", ": u32"),
            ("let row = DEEP[0].0[1]", ": [u32; 3]"),
            ("let leaf = DEEP[0].0[1][2]", ": u32"),
            ("let bits = ROWS[1].0[0].count_ones()", ": u32"),
            ("let sum = ROWS[0].0[1] + PS[1].arr[0]", ": u32"),
            ("let rows = ROWS", ": [([u32; 2], u8); 2]"),
            ("let nearby = rows[1].0[1]", ": u32"),
            ("let tag = ROWS[0].1", ": u8"),
        ],
    );
    c.close();
}

#[test]
fn byte_strings_in_tuples_propagate_to_their_fields() {
    let mut c = Client::start();
    c.initialize();
    let bytes = labels(&mut c, "b\"hi\"");
    assert!(
        sequence(&bytes) && has(&bytes, &PREDICATES) && lacks(&bytes, &NESTED),
        "{bytes:?}"
    );
    assert!(lacks(&bytes, &["product"]), "{bytes:?}");
    let word = labels(&mut c, "(42 as u32)");
    assert!(integer(&word) && lacks(&word, &PREDICATES), "{word:?}");
    for expr in [
        "(b\"hi\", 42 as u32).0",
        "(b\"hi\", 1).0",
        "(1, b\"hi\",).1",
        "((b\"a\", b\"b\"), 2).0.1",
        "(b\"hi\", (true, b\"lo\")).1.1",
        "PAIR.0",
        "b\"abc\".split_first().1",
        "b\"abc\".split_at::<1>().0",
    ] {
        assert_eq!(labels(&mut c, expr), bytes, "{expr}");
        for call in ["len()", "is_ascii_lowercase()", "first()"] {
            assert!(accepted(&mut c, &format!("{expr}.{call}")), "{expr}.{call}");
        }
        assert!(!accepted(&mut c, &format!("{expr}.count_ones()")), "{expr}");
    }
    for expr in [
        "(b\"hi\", 42 as u32).1",
        "((b\"a\", b\"b\"), 2 as u32).1",
        "PAIR.1",
        "(b\"hi\", 42 as u32).0.len()",
    ] {
        assert_eq!(labels(&mut c, expr), word, "{expr}");
        assert!(accepted(&mut c, &format!("{expr}.count_ones()")), "{expr}");
        assert!(!accepted(&mut c, &format!("{expr}.len()")), "{expr}");
    }
    for expr in [
        "(b\"hi\", 42 as u32)",
        "(b\"hi\", 42 as u32).2",
        "(b\"hi\", true).1",
        "((b\"a\", b\"b\"), 2).0",
        "PAIR",
    ] {
        let got = labels(&mut c, expr);
        assert!(
            lacks(&got, &["len", "count_ones", "is_ascii"]),
            "{expr}: {got:?}"
        );
    }
    let call = "(b\"hi\", 42 as u32).0.is_ascii_lowercase()";
    let text = probed(&format!("  let probe = {call}\n"));
    c.open(URI, &text);
    let method = text.find("is_ascii_lowercase").unwrap();
    let note = hover(&mut c, &text, method).unwrap();
    assert!(
        note.contains("fn is_ascii_lowercase(self) -> bool"),
        "{note}"
    );
    evaluated(
        &mut c,
        &[
            ("let pair = (b\"hi\", 42 as u32)", ""),
            ("let text = (b\"hi\", 42 as u32).0", ""),
            ("let count = (b\"hi\", 42 as u32).1", ": u32"),
            ("let size = (b\"hi\", 1).0.len()", ": u32"),
            ("let lower = (b\"hi\", 1).0.is_ascii_lowercase()", ": bool"),
            ("let named = PAIR.1", ": u32"),
            ("let same = (b\"hi\", 1) == (b\"hi\", 1)", ": bool"),
            (
                "let split = b\"abc\".split_first() == ('a', b\"bc\")",
                ": bool",
            ),
        ],
    );
    let lets = "  let (a, b) = (b\"hi\", 1)\n  let ((x, y), n) = ((b\"a\", b\"b\"), 2)\n";
    let text = probed(lets);
    recant_syntax::parse_checked(&text).unwrap_or_else(|e| panic!("{e:?}"));
    c.open(URI, &text);
    let got = hints(&mut c, &text);
    let named: Vec<(&str, &str)> = got
        .iter()
        .map(|(at, label)| {
            (
                text[..*at].rsplit([' ', '(']).next().unwrap(),
                label.as_str(),
            )
        })
        .collect();
    assert_eq!(named, [("b", ": u32"), ("n", ": u32")]);
    for name in ["a", "b", "x", "y", "n"] {
        let typed = probed(&format!("{lets}  let typed: u32 = {name}\n"));
        let sound = recant_syntax::parse_checked(&typed).is_ok();
        assert_eq!(sound, named.iter().any(|(n, _)| *n == name), "{name}");
    }
    c.close();
}
