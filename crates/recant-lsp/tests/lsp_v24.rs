#![doc = "Hover types of unannotated record, byte-string, tuple-field and enum-tuple constants over stdio, with inlay hints that still compile."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///lsp-v24/main.rc";
const LIB_URI: &str = "file:///lsp-v24/lib.rc";
const LIB: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nenum Mode { A, B }\nenum Opt { None, Some(u32) }\nconst ORIGIN = Point { x: 0, y: 0 }\nconst TEXT = b\"abc\"\n";
const HEAD: &str = "edition \"2027\"\nimport \"lib.rc\" as alias\nstruct Point { x: u32, y: u32 }\nstruct Small { x: u8, y: u8 }\nenum Mode { A, B }\nenum Opt { None, Some(u32) }\n";
const TAIL: &str = "out: u32\nfn main() { out += N }\n";

const CONSTANTS: [(&str, &str, Option<&str>); 44] = [
    ("const P = Point { x: 1, y: 2 }", "Point", None),
    ("const P2 = Small { x: 1 as u8, y: 2 as u8 }", "Small", None),
    (
        "const Q = alias::Point { x: 1, y: 2 }",
        "alias::Point",
        None,
    ),
    ("const ALP = P", "Point", None),
    ("const PF = P2.x", "u8", Some("1")),
    ("const S = b\"abc\"", "[u8; 3]", None),
    (
        "const TF = (Point { x: 1, y: 2 }, true, 1 as u8, b\"ab\", (3 as i16, 4 as u32))",
        "(Point, bool, u8, [u8; 2], (i16, u32))",
        None,
    ),
    ("const X0 = TF.0", "Point", Some("Point { x: 1, y: 2 }")),
    ("const X1 = TF.1", "bool", Some("true")),
    ("const X2 = TF.2", "u8", Some("1")),
    ("const X3 = TF.3", "[u8; 2]", Some("[97, 98]")),
    ("const X4 = TF.4", "(i16, u32)", Some("(3, 4)")),
    ("const Y = TF.4.0", "i16", Some("3")),
    (
        "const TA: (Point, bool, u8, [u8; 2]) = (Point { x: 1, y: 2 }, true, 1, b\"ab\")",
        "(Point, bool, u8, [u8; 2])",
        None,
    ),
    ("const Z0 = TA.0", "Point", Some("Point { x: 1, y: 2 }")),
    ("const Z1 = TA.1", "bool", Some("true")),
    ("const Z2 = TA.2", "u8", Some("1")),
    ("const Z3 = TA.3", "[u8; 2]", Some("[97, 98]")),
    ("const T = (1, 2)", "(u32, u32)", Some("(1, 2)")),
    ("const A = T.0", "word", Some("1")),
    ("const U = T", "(u32, u32)", None),
    ("const U1 = U.1", "word", Some("2")),
    ("const TU = (1 as u8, 2)", "(u8, u32)", None),
    ("const TU0 = TU.0", "u8", Some("1")),
    ("const TU1 = TU.1", "word", Some("2")),
    ("const B = true", "bool", None),
    ("const NB = !B", "bool", None),
    ("const N = 42", "word", Some("42")),
    ("const M = N + 1", "word", Some("43")),
    ("const CMP = N < 3", "bool", None),
    ("const ME = (Mode::A, 1 as u8)", "(Mode, u8)", None),
    ("const ME0 = ME.0", "Mode", None),
    ("const MO = (Opt::Some(3), 1 as u8)", "(Opt, u8)", None),
    ("const MO0 = MO.0", "Opt", Some("Opt::Some(3)")),
    ("const MN = (Opt::None, Mode::B)", "(Opt, Mode)", None),
    ("const EV = Mode::A", "Mode", None),
    (
        "const PAIR = (b\"ab\", b\"cd\")",
        "([u8; 2], [u8; 2])",
        None,
    ),
    (
        "const NEST = (Point { x: 1, y: 2 }, b\"xyz\")",
        "(Point, [u8; 3])",
        None,
    ),
    (
        "const ESC = (b\"a\\n\\x00\", 1 as u8)",
        "([u8; 3], u8)",
        None,
    ),
    ("const EMPTY = (b\"\", 1 as u8)", "([u8; 0], u8)", None),
    (
        "const IMP = (alias::Mode::A, alias::Point { x: 1, y: 2 })",
        "(alias::Mode, alias::Point)",
        None,
    ),
    (
        "const IME = (alias::Mode::A, 1 as u8)",
        "(alias::Mode, u8)",
        None,
    ),
    (
        "const IMO = (alias::Opt::Some(1), S)",
        "(alias::Opt, [u8; 3])",
        None,
    ),
    ("const LATE = AFTER.1", "[u8; 1]", None),
];

const LETS: [(&str, &str); 19] = [
    ("let va = (Mode::A, 1 as u8)", ""),
    ("let vb = (b\"ab\", b\"cd\")", ""),
    ("let vc: (Mode, u8) = (Mode::A, 1 as u8)", ""),
    ("let vd: ([u8; 2], [u8; 2]) = (b\"ab\", b\"cd\")", ""),
    (
        "let ve: (alias::Mode, alias::Point) = (alias::Mode::A, alias::Point { x: 1, y: 2 })",
        "",
    ),
    ("let vf = (1, 2)", ": (u32, u32)"),
    ("let vg = (1, -2)", ""),
    ("let vh = P", ": Point"),
    ("let vi = P2", ": Small"),
    ("let vj = TF.0", ": Point"),
    ("let vk = X1", ": bool"),
    ("let vl = TF.2", ": u8"),
    ("let vm = X4", ": (i16, u32)"),
    ("let vn = B", ": bool"),
    ("let vo = ME", ""),
    ("let vp = ME.0", ""),
    ("let vq = PAIR", ""),
    ("let vr = X3", ""),
    ("let vs = NEST", ""),
];

fn source() -> String {
    let constants: String = CONSTANTS
        .iter()
        .map(|(decl, _, _)| format!("{decl}\n"))
        .collect();
    let lets: String = LETS
        .iter()
        .map(|(statement, _)| format!("  {statement}\n"))
        .collect();
    format!(
        "{HEAD}{constants}const AFTER = (1 as u8, b\"z\")\nconst fn probe(v: u32) -> u32 {{\n{lets}  v\n}}\n{TAIL}"
    )
}

fn checks(text: &str) {
    recant_syntax::contracts::parse_file_with(
        std::path::Path::new("/lsp-v24/main.rc"),
        text,
        &|_| Ok(LIB.into()),
    )
    .map(|_| ())
    .unwrap_or_else(|e| panic!("{e:?}\n{text}"));
}

fn client(text: &str) -> Client {
    let mut c = Client::start();
    c.initialize();
    c.open(LIB_URI, LIB);
    c.open(URI, text);
    c
}

fn hover(c: &mut Client, text: &str, offset: usize) -> String {
    let result = c.result("textDocument/hover", at(URI, text, offset));
    field(field(&result, "contents"), "value")
        .str()
        .unwrap()
        .to_owned()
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
        .collect()
}

#[test]
fn unannotated_constants_hover_as_their_real_type() {
    let text = source();
    checks(&text);
    let mut c = client(&text);
    for (decl, ty, value) in CONSTANTS {
        let name = decl.split([' ', ':']).nth(1).unwrap();
        let offset = text.find(&format!("\n{decl}\n")).unwrap() + 7;
        assert!(text[offset..].starts_with(name), "{decl}");
        let note = hover(&mut c, &text, offset);
        assert!(
            note.starts_with(&format!("**constant · {ty}**\n")),
            "{decl}: {note}"
        );
        if let Some(value) = value {
            assert!(
                note.ends_with(&format!("Value: `{value}`")),
                "{decl}: {note}"
            );
        }
        assert!(!note.contains("$tuple"), "{decl}: {note}");
    }
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    c.close();
}

#[test]
fn constant_uses_and_imported_constants_keep_the_declared_hover() {
    let body = "const fn probe(v: u32) -> u32 {\n  let p = alias::ORIGIN\n  let t = alias::TEXT\n  let q = P2\n  v + ME.1 as u32\n}\n";
    let text = format!(
        "{HEAD}const P2 = Small {{ x: 1 as u8, y: 2 as u8 }}\nconst ME = (Mode::A, 1 as u8)\nconst N = 42\n{body}{TAIL}"
    );
    checks(&text);
    let mut c = client(&text);
    for (needle, detail) in [
        ("ORIGIN\n", "**constant · alias::Point**\n"),
        ("TEXT\n", "**constant · [u8; 3]**\n"),
        ("ME.1", "**constant · (Mode, u8)**\n"),
        ("N }", "**constant · word**\n"),
    ] {
        let note = hover(&mut c, &text, text.find(needle).unwrap());
        assert!(note.starts_with(detail), "{needle}: {note}");
    }
    let local = hover(&mut c, &text, text.find("q = P2").unwrap());
    assert!(local.starts_with("**variable"), "{local}");
    assert!(!local.contains("· u8"), "{local}");
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    c.close();
}

#[test]
fn inlay_hints_beside_typed_constants_still_compile() {
    let text = source();
    checks(&text);
    let mut c = client(&text);
    let all = hints(&mut c, &text);
    assert!(
        all.iter().all(|(_, label)| !label.contains("$tuple")),
        "{all:?}"
    );
    let typed: Vec<(usize, String)> = all
        .into_iter()
        .filter(|(_, label)| label.starts_with(": "))
        .collect();
    let named: Vec<(&str, &str)> = typed
        .iter()
        .map(|(at, label)| (text[..*at].rsplit(' ').next().unwrap(), label.as_str()))
        .collect();
    let expected: Vec<(&str, &str)> = LETS
        .iter()
        .filter(|(_, hint)| !hint.is_empty())
        .map(|(statement, hint)| (statement.split(' ').nth(1).unwrap(), *hint))
        .collect();
    assert_eq!(named, expected);
    let mut annotated = text.clone();
    for (at, label) in typed.iter().rev() {
        let mut single = text.clone();
        single.insert_str(*at, label);
        checks(&single);
        annotated.insert_str(*at, label);
    }
    checks(&annotated);
    c.open(URI, &annotated);
    let left: Vec<_> = hints(&mut c, &annotated)
        .into_iter()
        .filter(|(_, label)| label.starts_with(": "))
        .collect();
    assert!(left.is_empty(), "{left:?}");
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    c.close();
}

#[test]
fn rejected_tuple_constants_never_name_a_synthetic_tuple() {
    let text =
        format!("{HEAD}const N = 42\nconst ME = (Mode::A, 1 as u8)\nconst BAD: u8 = ME\n{TAIL}");
    let mut c = client(&text);
    let note = hover(&mut c, &text, text.find("ME =").unwrap());
    assert!(note.starts_with("**constant · (Mode, u8)**\n"), "{note}");
    let diagnostics = c.diagnostics[URI].encode();
    assert_ne!(diagnostics, "[]");
    assert!(!diagnostics.contains("$tuple"), "{diagnostics}");
    c.close();
}
