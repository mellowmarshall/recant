#![doc = "Hover types of commented, imported and aliased constants and of `const fn` bindings over stdio, in step with inlay hints that still compile."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///lsp-v25/main.rc";
const LIB_URI: &str = "file:///lsp-v25/lib.rc";
const LIB: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nenum Mode { A, B }\nconst REC = Point { x: 1, y: 2 }\nconst BYTES = b\"abc\"\nconst ENUM_VAL = Mode::A\nconst TUPLE = (Point { x: 1, y: 2 }, 1 as u8)\nconst PAIR = (b\"ab\", b\"cd\")\nconst TAGGED = (Mode::A, 3 as i16, 7)\nconst FLAG = true\nconst SMALL = 1 as u8\nconst CHAIN = REC\nconst ANN: [u8; 3] = b\"abc\"\nconst P: Point = Point { x: 1, y: 2 }\nconst TA: (Point, bool) = (Point { x: 1, y: 2 }, true)\n";
const HEAD: &str = "edition \"2027\"\nimport \"lib.rc\" as lib\nstruct Point { x: u32, y: u32 }\nstruct Small { x: u8, y: u8 }\nenum Mode { A, B }\n";
const TAIL: &str = "out: u32\nfn main() { out += N }\n";

const CONSTANTS: [(&str, &str); 31] = [
    ("const CP // note\n  = Point { x: 1, y: 2 }", "Point"),
    ("const CN\n  = Point { x: 3, y: 4 }", "Point"),
    ("const CT // note\n  = (Mode::A, 1 as u8)", "(Mode, u8)"),
    ("const AP: Point = Point { x: 1, y: 2 }", "Point"),
    ("const AN // note\n  : u8 = 1", "u8"),
    ("const P2 = Small { x: 1 as u8, y: 2 as u8 }", "Small"),
    ("const B = b\"a\\x00\\nb\"", "[u8; 4]"),
    (
        "const TA: (Point, bool, u8, [u8; 2]) = (Point { x: 1, y: 2 }, true, 1, b\"ab\")",
        "(Point, bool, u8, [u8; 2])",
    ),
    ("const N = 42", "word"),
    ("const LR = lib::REC", "lib::Point"),
    ("const LB = lib::BYTES", "[u8; 3]"),
    ("const LT = lib::TUPLE", "(lib::Point, u8)"),
    ("const LT0 = lib::TUPLE.0", "lib::Point"),
    ("const LT1 = lib::TUPLE.1", "u8"),
    ("const LEV = lib::ENUM_VAL", "lib::Mode"),
    ("const LF = lib::FLAG", "bool"),
    ("const LS = lib::SMALL", "u8"),
    ("const LC = lib::CHAIN", "lib::Point"),
    ("const LPR = lib::PAIR", "([u8; 2], [u8; 2])"),
    ("const LPR1 = lib::PAIR.1", "[u8; 2]"),
    ("const LTG = lib::TAGGED", "(lib::Mode, i16, u32)"),
    ("const LTG1 = lib::TAGGED.1", "i16"),
    ("const LA = lib::ANN", "[u8; 3]"),
    ("const LP = lib::P", "lib::Point"),
    ("const LTA = lib::TA", "(lib::Point, bool)"),
    ("const LTA0 = lib::TA.0", "lib::Point"),
    ("const LTA1 = lib::TA.1", "bool"),
    (
        "const LL = (lib::REC, lib::FLAG, lib::BYTES)",
        "(lib::Point, bool, [u8; 3])",
    ),
    ("const LRR = LR", "lib::Point"),
    ("const LTT = LT.1", "u8"),
    ("const Z0 = TA.0", "Point"),
];

const USES: [(&str, &str); 12] = [
    ("REC", "lib::Point"),
    ("BYTES", "[u8; 3]"),
    ("ENUM_VAL", "lib::Mode"),
    ("TUPLE", "(lib::Point, u8)"),
    ("PAIR", "([u8; 2], [u8; 2])"),
    ("TAGGED", "(lib::Mode, i16, u32)"),
    ("FLAG", "bool"),
    ("SMALL", "u8"),
    ("CHAIN", "lib::Point"),
    ("P", "lib::Point"),
    ("TA", "(lib::Point, bool)"),
    ("ANN", "[u8;3]"),
];

const LETS: [(&str, &str, &str); 15] = [
    (
        "let grid = [[1 as u8, 2 as u8], [3 as u8, 4 as u8]]",
        ": [[u8; 2]; 2]",
        " · [[u8; 2]; 2]",
    ),
    ("let a = P2", ": Small", " · Small"),
    ("let c = AP", "", " · Point"),
    ("let f = TA.0", ": Point", " · Point"),
    ("let g = grid[0]", ": [u8; 2]", " · [u8; 2]"),
    ("let h = TA.1", ": bool", " · bool"),
    ("let i = TA.2", ": u8", " · u8"),
    ("let e = B", "", ""),
    ("let lr = LR", "", ""),
    ("let lb = lib::BYTES", "", ""),
    ("let lt = lib::TUPLE", "", ""),
    ("let lev = lib::ENUM_VAL", "", ""),
    ("let t = (b\"ab\", b\"cd\")", "", ""),
    ("let n = 1 + 2", ": u32", " · word"),
    ("let num = N", ": u32", " · word"),
];

fn declarations() -> String {
    CONSTANTS
        .iter()
        .map(|(decl, _)| format!("{decl}\n"))
        .collect()
}

fn source() -> String {
    let lets: String = LETS
        .iter()
        .map(|(statement, _, _)| format!("  {statement}\n"))
        .collect();
    format!(
        "{HEAD}{}const fn probe(v: u32) -> u32 {{\n{lets}  v\n}}\n{TAIL}",
        declarations()
    )
}

fn checks(text: &str) {
    recant_syntax::contracts::parse_file_with(
        std::path::Path::new("/lsp-v25/main.rc"),
        text,
        &|_| Ok(LIB.into()),
    )
    .map(|_| ())
    .unwrap_or_else(|e| panic!("{e:?}\n{text}"));
}

fn client(files: &[(&str, &str)]) -> Client {
    let mut c = Client::start();
    c.initialize();
    for (uri, text) in files {
        c.open(uri, text);
    }
    c
}

fn hover_at(c: &mut Client, uri: &str, text: &str, offset: usize) -> String {
    let result = c.result("textDocument/hover", at(uri, text, offset));
    let note = field(field(&result, "contents"), "value").str().unwrap();
    note.split('\n').next().unwrap().to_owned()
}

fn hover(c: &mut Client, text: &str, offset: usize) -> String {
    hover_at(c, URI, text, offset)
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

#[test]
fn commented_imported_and_aliased_constants_hover_as_their_real_type() {
    let text = source();
    checks(&text);
    let mut c = client(&[(LIB_URI, LIB), (URI, &text)]);
    for (decl, ty) in CONSTANTS {
        let offset = text.find(&format!("\n{decl}\n")).unwrap() + 7;
        let note = hover(&mut c, &text, offset);
        assert_eq!(note, format!("**constant · {ty}**"), "{decl}");
    }
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    c.close();
}

#[test]
fn imported_constants_hover_as_their_real_type_where_they_are_used() {
    let lets: String = USES
        .iter()
        .map(|(name, _)| format!("  let _ = lib::{name}\n"))
        .collect();
    let text =
        format!("{HEAD}const N = 42\nconst fn probe(v: u32) -> u32 {{\n{lets}  v\n}}\n{TAIL}");
    checks(&text);
    let mut c = client(&[(LIB_URI, LIB), (URI, &text)]);
    for (name, ty) in USES {
        let offset = text.find(&format!("lib::{name}\n")).unwrap() + 5;
        let note = hover(&mut c, &text, offset);
        assert_eq!(note, format!("**constant · {ty}**"), "{name}");
    }
    assert_eq!(hints(&mut c, &text), vec![]);
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    c.close();
}

#[test]
fn const_fn_bindings_hover_in_step_with_inlay_hints_that_compile() {
    let text = source();
    checks(&text);
    let mut c = client(&[(LIB_URI, LIB), (URI, &text)]);
    let all = hints(&mut c, &text);
    let named: Vec<(&str, &str)> = all
        .iter()
        .map(|(at, label)| (text[..*at].rsplit(' ').next().unwrap(), label.as_str()))
        .collect();
    let expected: Vec<(&str, &str)> = LETS
        .iter()
        .filter(|(_, hint, _)| !hint.is_empty())
        .map(|(statement, hint, _)| (statement.split(' ').nth(1).unwrap(), *hint))
        .collect();
    assert_eq!(named, expected);
    for (statement, hint, detail) in LETS {
        let offset = text.find(&format!("  {statement}\n")).unwrap() + 6;
        let note = hover(&mut c, &text, offset);
        assert_eq!(note, format!("**variable{detail}**"), "{statement}");
        let agrees = match hint.strip_prefix(": ") {
            Some("u32") => detail == " · word",
            Some(ty) => detail == format!(" · {ty}"),
            None => !detail.contains("word"),
        };
        assert!(agrees, "{statement}: {hint} against {detail}");
    }
    let mut annotated = text.clone();
    for (at, label) in all.iter().rev() {
        let mut single = text.clone();
        single.insert_str(*at, label);
        checks(&single);
        annotated.insert_str(*at, label);
    }
    checks(&annotated);
    c.open(URI, &annotated);
    assert_eq!(hints(&mut c, &annotated), vec![]);
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    c.close();
}

#[test]
fn cyclic_and_unknown_constants_end_cleanly_with_no_invented_type() {
    const A_URI: &str = "file:///lsp-v25/a.rc";
    const B_URI: &str = "file:///lsp-v25/b.rc";
    let wide = |name: &str| format!("({})", [name; 6].join(", "));
    let a = format!(
        "edition \"2027\"\nimport \"b.rc\" as b\nstruct Point {{ x: u32, y: u32 }}\nconst X = b::Y\nconst W = {}\nconst A = A\nconst T = (T, 1)\nconst WIDE = {}\nconst D = T.0.0.0\nconst UR = b::UR\nconst UV = b::UV\nconst UT = b::UT\nconst UT0 = b::UT.0\nconst GONE = b::NOPE\nconst GONE0 = b::NOPE.0\nconst BAD = Unknown {{ x: 1 }}\nconst OK = b::GOOD\nconst fn probe(v: u32) -> u32 {{\n  let x = X\n  let w = WIDE\n  let u = b::UR\n  let s = b::UT\n  v\n}}\nout: u32\nfn main() {{ out += 1 }}\n",
        wide("b::W"),
        wide("WIDE")
    );
    let b = format!(
        "edition \"2027\"\nimport \"a.rc\" as a\nstruct Point {{ x: u32, y: u32 }}\nconst Y = a::X\nconst W = {}\nconst UR = Unknown {{ x: 1 }}\nconst UV = Nope::A\nconst UT = (Unknown {{ x: 1 }}, 1 as u8)\nconst GOOD = (Point {{ x: 1, y: 2 }}, true)\n",
        wide("a::W")
    );
    let mut c = client(&[(B_URI, &b), (A_URI, &a)]);
    for name in [
        "X", "W", "A", "T", "WIDE", "D", "UR", "UV", "UT", "UT0", "GONE", "GONE0", "BAD",
    ] {
        let offset = a.find(&format!("\nconst {name} ")).unwrap() + 7;
        let note = hover_at(&mut c, A_URI, &a, offset);
        assert!(
            note == "**constant**" || note == "**constant · word**",
            "{name}: {note}"
        );
    }
    for name in ["x", "w", "u", "s"] {
        let offset = a.find(&format!("  let {name} ")).unwrap() + 6;
        let note = hover_at(&mut c, A_URI, &a, offset);
        assert!(
            note == "**variable**" || note == "**variable · word**",
            "{name}: {note}"
        );
    }
    for name in ["Y", "W", "UR", "UV", "UT", "NOPE"] {
        let offset = a.find(&format!("b::{name}")).unwrap() + 3;
        let result = c.result("textDocument/hover", at(A_URI, &a, offset));
        let note = result
            .get("contents")
            .map(|contents| field(contents, "value").str().unwrap())
            .and_then(|note| note.split('\n').next());
        assert!(
            matches!(note, None | Some("**constant**" | "**constant · word**")),
            "{name}: {note:?}"
        );
    }
    let offset = a.find("\nconst OK ").unwrap() + 7;
    assert_eq!(
        hover_at(&mut c, A_URI, &a, offset),
        "**constant · (b::Point, bool)**"
    );
    let mut params = doc(A_URI);
    put(
        &mut params,
        "range",
        object([("start", position(&a, 0)), ("end", position(&a, a.len()))]),
    );
    let labels = c.result("textDocument/inlayHint", params).encode();
    assert!(!labels.contains("\": "), "{labels}");
    c.close();
}
