#![doc = "Type aliases inside constant tuple types: hover, completion, destructuring and inlay hints that still compile, over stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///lsp-v27/main.rc";
const LIB: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nenum Mode { A, B }\nconst N = 2\ntype Pair = (Point, bool)\ntype Byte = u8\ntype Row = [u8; N]\ntype Kind = Mode\nconst LP: (Pair, u8) = ((Point { x: 1, y: 2 }, true), 5)\nconst TA: (Point, bool) = (Point { x: 1, y: 2 }, true)\nconst LQ: Pair = (Point { x: 1, y: 2 }, true)\nconst LB: (Byte, bool) = (3, true)\nconst LR: (Row, Byte) = ([1, 2], 3)\nconst LK: (Kind, Byte) = (Mode::B, 3)\nconst fn lmake(v: u8) -> (Pair, u8) { ((Point { x: 1, y: 2 }, true), v) }\n";
const LEAF: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\ntype Pair = (Point, bool)\nconst TP: (Pair, u8) = ((Point { x: 1, y: 2 }, true), 5)\n";
const MID: &str = "edition \"2027\"\nimport \"leaf.rc\" as leaf\ntype Far = (leaf::Pair, u8)\nconst FWD = leaf::TP\nconst FWD_T: (leaf::Pair, u8) = leaf::TP\nconst FAR: (Far, bool) = (leaf::TP, true)\n";
const HEAD: &str = "edition \"2027\"\nimport \"lib.rc\" as lib\nimport \"mid.rc\" as mid\nstruct Point { x: u32, y: u32 }\nenum Mode { A, B }\ntype Pair = (Point, bool)\ntype Byte = u8\ntype Row = [u8; 4]\ntype ModeAlias = Mode\nconst P: (Pair, u8) = ((Point { x: 1, y: 2 }, true), 5)\nconst R: (Row, bool) = ([1, 2, 3, 4], true)\nconst M: (ModeAlias, Byte) = (Mode::B, 3)\nconst G: [(Pair, Byte); 2] = [((Point { x: 1, y: 2 }, true), 9), ((Point { x: 3, y: 4 }, false), 6)]\nconst H: [(Point, u8); 1] = [(Point { x: 1, y: 2 }, 9)]\nconst LQ = lib::LQ\nconst LP2 = lib::LP\nconst LP0 = lib::LP.0\nconst fn make(v: u8) -> (Pair, u8) { ((Point { x: 1, y: 2 }, true), v) }\n";
const TAIL: &str = "out: u32\nfn main() { out += 1 }\n";

const CONSTANTS: [(&str, &str); 9] = [
    ("const P", "constant · (Pair, u8)"),
    ("const R", "constant · (Row, bool)"),
    ("const M", "constant · (ModeAlias, Byte)"),
    ("const LQ", "constant · lib::Pair"),
    ("const LP2", "constant · (lib::Pair, u8)"),
    ("const LP0", "constant · (lib::Point, bool)"),
    ("const fn make", "const fn · (Pair, u8)"),
    ("lib::LP\n", "constant · (lib::Pair, u8)"),
    ("lib::LK\n", "constant · (lib::Kind, lib::Byte)"),
];

const LETS: [(&str, &str, &str); 27] = [
    ("let p = P", ": (Pair, u8)", " · (Pair, u8)"),
    ("let x = P.0.0.x", ": u32", " · u32"),
    ("let p0 = P.0", ": (Point, bool)", " · (Point, bool)"),
    ("let p00 = P.0.0", ": Point", " · Point"),
    ("let r = R", ": (Row, bool)", " · (Row, bool)"),
    ("let r0 = R.0", ": [u8; 4]", " · [u8; 4]"),
    ("let mo = M", ": (ModeAlias, Byte)", " · (ModeAlias, Byte)"),
    ("let m0 = M.0", ": Mode", " · Mode"),
    ("let g = G", ": [(Pair, Byte); 2]", " · [(Pair, Byte); 2]"),
    (
        "let g1 = G[1]",
        ": ((Point, bool), u8)",
        " · ((Point, bool), u8)",
    ),
    ("let mk = make(1)", ": (Pair, u8)", " · (Pair, u8)"),
    (
        "let lp = lib::LP",
        ": (lib::Pair, u8)",
        " · (lib::Pair, u8)",
    ),
    (
        "let lp0 = lib::LP.0",
        ": (lib::Point, bool)",
        " · (lib::Point, bool)",
    ),
    ("let lp00 = lib::LP.0.0", ": lib::Point", " · lib::Point"),
    (
        "let lbb = lib::LB",
        ": (lib::Byte, bool)",
        " · (lib::Byte, bool)",
    ),
    (
        "let lr = lib::LR",
        ": (lib::Row, lib::Byte)",
        " · (lib::Row, lib::Byte)",
    ),
    (
        "let lk = lib::LK",
        ": (lib::Kind, lib::Byte)",
        " · (lib::Kind, lib::Byte)",
    ),
    ("let lk0 = lib::LK.0", ": lib::Mode", " · lib::Mode"),
    (
        "let lm = lib::lmake(1)",
        ": (lib::Pair, u8)",
        " · (lib::Pair, u8)",
    ),
    (
        "let lm0 = lib::lmake(1).0",
        ": (lib::Point, bool)",
        " · (lib::Point, bool)",
    ),
    (
        "let far = mid::FAR",
        ": (mid::Far, bool)",
        " · (mid::Far, bool)",
    ),
    (
        "let w0 = (lib::LP, 1 as u8).0",
        ": ((lib::Point, bool), u8)",
        " · ((lib::Point, bool), u8)",
    ),
    ("let lr0 = lib::LR.0", ": lib::Row", " · lib::Row"),
    ("let far0 = mid::FAR.0", ": mid::Far", " · mid::Far"),
    ("let fw = mid::FWD", "", ""),
    ("let ft = mid::FWD_T", "", ""),
    ("let w1 = (mid::FAR, 1 as u8).1", ": u8", " · u8"),
];

const PATTERNS: [(&str, &[(&str, &str)]); 5] = [
    (
        "let (a, b) = P",
        &[("a", " · (Point, bool)"), ("b", " · u8")],
    ),
    (
        "let ((pt, flag), n) = P",
        &[("pt", " · Point"), ("flag", " · bool"), ("n", " · u8")],
    ),
    (
        "let (ma, mb) = make(2)",
        &[("ma", " · (Point, bool)"), ("mb", " · u8")],
    ),
    (
        "let (la, lb) = lib::LP",
        &[("la", " · (lib::Point, bool)"), ("lb", " · u8")],
    ),
    (
        "let (fa, fb) = mid::FAR",
        &[("fa", " · mid::Far"), ("fb", " · bool")],
    ),
];

const WRONG: [(&str, &str); 5] = [
    ("let lp0 = lib::LP.0", "let lp0: (Point, bool) = lib::LP.0"),
    ("let lp = lib::LP", "let lp: (Pair, u8) = lib::LP"),
    ("let lr0 = lib::LR.0", "let lr0: [u8; N] = lib::LR.0"),
    (
        "let far0 = mid::FAR.0",
        "let far0: ((Point, bool), u8) = mid::FAR.0",
    ),
    (
        "let ft = mid::FWD_T",
        "let ft: (leaf::Pair, u8) = mid::FWD_T",
    ),
];

const MEMBERS: [(&str, &[&str]); 14] = [
    ("P", &["0", "1"]),
    ("P.0", &["0", "1"]),
    ("P.0.0", &["x", "y"]),
    ("R", &["0", "1"]),
    ("M", &["0", "1"]),
    ("G[0]", &["0", "1"]),
    ("make(1)", &["0", "1"]),
    ("lib::LP", &["0", "1"]),
    ("lib::LP.0", &["0", "1"]),
    ("lib::LP.0.0", &["x", "y"]),
    ("lib::LK", &["0", "1"]),
    ("mid::FAR", &["0", "1"]),
    ("mid::FAR.0", &["0", "1"]),
    ("mid::FAR.0.0.0", &["x", "y"]),
];

fn probe(lets: &str) -> String {
    format!("{HEAD}const fn probe(v: u32) -> u32 {{\n{lets}  v\n}}\n{TAIL}")
}

fn source() -> String {
    let lets = LETS.iter().map(|(l, _, _)| *l);
    let patterns = PATTERNS.iter().map(|(l, _)| *l);
    probe(
        &lets
            .chain(patterns)
            .chain(["let used = lib::LP", "let kind = lib::LK"])
            .map(|l| format!("  {l}\n"))
            .collect::<String>(),
    )
}

fn compiles(text: &str) -> bool {
    recant_syntax::contracts::parse_file_with(
        std::path::Path::new("/lsp-v27/main.rc"),
        text,
        &|path| {
            let name = path.file_name().and_then(|name| name.to_str());
            Ok(match name {
                Some("lib.rc") => LIB,
                Some("mid.rc") => MID,
                _ => LEAF,
            }
            .into())
        },
    )
    .is_ok()
}

fn client(text: &str) -> Client {
    let mut c = Client::start();
    c.initialize();
    for (name, text) in [
        ("leaf.rc", LEAF),
        ("mid.rc", MID),
        ("lib.rc", LIB),
        ("main.rc", text),
    ] {
        c.open(&format!("file:///lsp-v27/{name}"), text);
    }
    c
}

fn hover(c: &mut Client, text: &str, offset: usize) -> Option<String> {
    let result = c.result("textDocument/hover", at(URI, text, offset));
    let note = field(result.get("contents")?, "value").str().unwrap();
    Some(note.split('\n').next().unwrap().to_owned())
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

fn labels(c: &mut Client, lets: &str, expr: &str) -> Vec<String> {
    let line = format!("  let probe = {expr}.");
    let text = probe(&format!("{lets}{line}\n"));
    let offset = text.find(&line).unwrap() + line.len();
    c.open(URI, &text);
    c.result("textDocument/completion", at(URI, &text, offset))
        .array()
        .unwrap()
        .iter()
        .map(|item| {
            item.get("label")
                .and_then(Json::str)
                .unwrap_or("")
                .to_owned()
        })
        .collect()
}

fn pattern(text: &str, at: usize) -> bool {
    let line = &text[text[..at].rfind('\n').unwrap() + 1..at];
    line.trim_start().starts_with("let (")
}

#[test]
fn aliased_constant_tuples_hover_and_complete_as_declared() {
    let text = source();
    assert!(compiles(&text));
    let mut c = client(&text);
    for (needle, detail) in CONSTANTS {
        let offset = text.find(needle).unwrap() + needle.trim_end().len() - 1;
        let note = hover(&mut c, &text, offset).unwrap();
        assert_eq!(note, format!("**{detail}**"), "{needle}");
    }
    for (expr, members) in MEMBERS {
        assert_eq!(labels(&mut c, "", expr), members, "{expr}");
    }
    for (lets, expr) in [
        ("  let p = P\n", "p"),
        ("  let (a, b) = P\n", "a"),
        ("  let lp = lib::LP\n", "lp"),
        ("  let (la, lb) = lib::LP\n", "la"),
        ("  let lp = lib::LP\n", "lp.0"),
        ("  let u = lib::TA\n", "u"),
    ] {
        assert_eq!(labels(&mut c, lets, expr), ["0", "1"], "{lets}{expr}");
    }
    for (lets, expr) in [
        ("  let ((pt, flag), n) = P\n", "pt"),
        ("  let p = P\n", "p.0.0"),
        ("  let lp = lib::LP\n", "lp.0.0"),
        ("  let (la, lb) = lib::LP\n", "la.0"),
        ("  let u = lib::TA\n", "u.0"),
    ] {
        assert_eq!(labels(&mut c, lets, expr), ["x", "y"], "{lets}{expr}");
    }
    c.close();
}

#[test]
fn aliased_tuple_bindings_hint_only_types_that_compile() {
    let text = source();
    let mut c = client(&text);
    let all = hints(&mut c, &text);
    let (inner, outer): (Vec<_>, Vec<_>) = all.iter().partition(|(at, _)| pattern(&text, *at));
    let named: Vec<(&str, &str)> = outer
        .iter()
        .map(|(at, label)| (text[..*at].rsplit(' ').next().unwrap(), label.as_str()))
        .collect();
    let expected: Vec<(&str, &str)> = LETS
        .iter()
        .filter(|(_, hint, _)| !hint.is_empty())
        .map(|(statement, hint, _)| (statement.split(' ').nth(1).unwrap(), *hint))
        .chain([
            ("used", ": (lib::Pair, u8)"),
            ("kind", ": (lib::Kind, lib::Byte)"),
        ])
        .collect();
    assert_eq!(named, expected);
    for (_, label) in &inner {
        assert!(
            matches!(label.as_str(), ": u8" | ": bool" | ": Point"),
            "{label}"
        );
    }
    for (statement, _, detail) in LETS {
        let offset = text.find(&format!("  {statement}\n")).unwrap() + 6;
        let note = hover(&mut c, &text, offset).unwrap();
        assert_eq!(note, format!("**variable{detail}**"), "{statement}");
    }
    for (statement, names) in PATTERNS {
        let line = text.find(&format!("  {statement}\n")).unwrap();
        for (name, detail) in names {
            let close = [format!("{name},"), format!("{name})")];
            let found = close.iter().find_map(|n| text[line..].find(n.as_str()));
            let note = hover(&mut c, &text, line + found.unwrap()).unwrap();
            assert_eq!(note, format!("**variable{detail}**"), "{statement} {name}");
        }
    }
    let mut annotated = text.clone();
    for (at, label) in outer.iter().rev() {
        let mut single = text.clone();
        single.insert_str(*at, label);
        assert!(compiles(&single), "{label}\n{single}");
        annotated.insert_str(*at, label);
    }
    assert!(compiles(&annotated), "{annotated}");
    for (statement, wrong) in WRONG {
        assert!(!compiles(&text.replacen(statement, wrong, 1)), "{wrong}");
    }
    c.open(URI, &annotated);
    let left = hints(&mut c, &annotated);
    assert!(
        left.iter().all(|(at, _)| pattern(&annotated, *at)),
        "{left:?}"
    );
    assert_eq!(left.len(), inner.len());
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    c.close();
}

#[test]
fn aliased_and_expanded_tuple_annotations_are_one_type() {
    let lets = "  let a: ((Point, bool), u8) = P\n  let b: (Pair, u8) = a\n  let c: ((lib::Point, bool), u8) = lib::LP\n  let d: (lib::Pair, u8) = c\n  let e: (Mode, u8) = M\n  let f: ([u8; 4], bool) = R\n";
    let text = probe(lets);
    assert!(compiles(&text));
    let mut c = client(&text);
    assert_eq!(hints(&mut c, &text), vec![]);
    for (name, detail) in [
        ("a", "((Point, bool), u8)"),
        ("b", "(Pair, u8)"),
        ("c", "((lib::Point, bool), u8)"),
        ("d", "(lib::Pair, u8)"),
        ("e", "(Mode, u8)"),
        ("f", "([u8; 4], bool)"),
    ] {
        let offset = text.find(&format!("  let {name}:")).unwrap() + 6;
        let note = hover(&mut c, &text, offset).unwrap();
        assert_eq!(note, format!("**variable · {detail}**"), "{name}");
    }
    c.open(URI, &text);
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    c.close();
}
