#![doc = "Unit-enum arrays inside constant tuples and unit-enum reads from constants: hover, completion and inlay hints that still compile, over stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///lsp-v28/main.rc";
const LIB: &str = "edition \"2027\"\nenum Mode { A, B }\ntype Kind = Mode\nconst M: (Mode, u8) = (Mode::B, 1)\nconst T: ([Mode; 2], bool) = ([Mode::A, Mode::B], true)\nconst K: ([Kind; 2], bool) = T\nstruct Cfg { mode: Mode, val: u8 }\nconst CS: ([Cfg; 1], bool) = ([Cfg { mode: Mode::B, val: 7 }], true)\n";
const HEAD: &str = "edition \"2027\"\nimport \"lib.rc\" as lib\nenum Mode { A, B }\ntype ModeAlias = Mode\nstruct Cfg { mode: Mode, val: u8 }\nconst M: (Mode, u8) = (Mode::B, 1)\nconst T: ([Mode; 2], bool) = ([Mode::A, Mode::B], true)\nconst F: ([ModeAlias; 2], bool) = T\nconst C: Cfg = Cfg { mode: Mode::B, val: 7 }\nconst ROW: [Mode; 2] = [Mode::A, Mode::B]\nconst LT = lib::T\n";
const TAIL: &str = "out: u32\ni: u32\nfn main() {\n  if M.0 == Mode::B { out += 1 }\n  if T.0[i] == Mode::B { out += 2 }\n  if lib::M.0 == lib::Mode::B { out += 4 }\n  if lib::T.0[i] == lib::Mode::B { out += 8 }\n}\n";

const CONSTANTS: [(&str, &str); 7] = [
    ("const M", "constant · (Mode, u8)"),
    ("const T", "constant · ([Mode; 2], bool)"),
    ("const F", "constant · ([ModeAlias; 2], bool)"),
    ("const LT", "constant · ([lib::Mode; 2], bool)"),
    ("lib::T\n", "constant · ([lib::Mode; 2], bool)"),
    ("if M.0", "constant · (Mode, u8)"),
    ("if T.0", "constant · ([Mode; 2], bool)"),
];

const LETS: [(&str, &str, &str); 15] = [
    ("let t = T", ": ([Mode; 2], bool)", " · ([Mode; 2], bool)"),
    (
        "let f = F",
        ": ([ModeAlias; 2], bool)",
        " · ([ModeAlias; 2], bool)",
    ),
    ("let m0 = M.0", ": Mode", " · Mode"),
    ("let t0 = T.0", ": [Mode; 2]", " · [Mode; 2]"),
    ("let m1 = T.0[1]", ": Mode", " · Mode"),
    ("let f1 = F.0[1]", ": Mode", " · Mode"),
    ("let cm = C.mode", ": Mode", " · Mode"),
    ("let r1 = ROW[1]", ": Mode", " · Mode"),
    ("let same = M.0 == Mode::B", ": bool", " · bool"),
    (
        "let lt = lib::T",
        ": ([lib::Mode; 2], bool)",
        " · ([lib::Mode; 2], bool)",
    ),
    ("let lm = lib::M.0", ": lib::Mode", " · lib::Mode"),
    (
        "let lt0 = lib::T.0",
        ": [lib::Mode; 2]",
        " · [lib::Mode; 2]",
    ),
    ("let l1 = lib::T.0[1]", ": lib::Mode", " · lib::Mode"),
    (
        "let lk = lib::K",
        ": ([lib::Kind; 2], bool)",
        " · ([lib::Kind; 2], bool)",
    ),
    (
        "let lc = lib::CS",
        ": ([lib::Cfg; 1], bool)",
        " · ([lib::Cfg; 1], bool)",
    ),
];

const MEMBERS: [(&str, &[&str]); 5] = [
    ("T", &["0", "1"]),
    ("M", &["0", "1"]),
    ("C", &["mode", "val"]),
    ("lib::T", &["0", "1"]),
    ("lib::M", &["0", "1"]),
];

fn probe(lets: &str) -> String {
    format!("{HEAD}const fn probe(v: u32) -> u32 {{\n{lets}  v\n}}\n{TAIL}")
}

fn source() -> String {
    let lets = LETS.iter().map(|(l, _, _)| *l);
    probe(&lets.map(|l| format!("  {l}\n")).collect::<String>())
}

fn compiles(text: &str) -> bool {
    recant_syntax::contracts::parse_file_with(
        std::path::Path::new("/lsp-v28/main.rc"),
        text,
        &|path| {
            assert_eq!(
                path.file_name().and_then(|name| name.to_str()),
                Some("lib.rc")
            );
            Ok(LIB.into())
        },
    )
    .is_ok()
}

fn client(text: &str) -> Client {
    let mut c = Client::start();
    c.initialize();
    for (name, text) in [("lib.rc", LIB), ("main.rc", text)] {
        c.open(&format!("file:///lsp-v28/{name}"), text);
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

#[test]
fn unit_enum_tuple_constants_hover_and_complete_as_declared() {
    let text = source();
    assert!(compiles(&text));
    let mut c = client(&text);
    for (needle, detail) in CONSTANTS {
        let offset = text.find(needle).unwrap() + needle.trim_end().len() - 1;
        let offset = if needle.starts_with("if ") {
            text.find(needle).unwrap() + 3
        } else {
            offset
        };
        let note = hover(&mut c, &text, offset).unwrap();
        assert_eq!(note, format!("**{detail}**"), "{needle}");
    }
    for (expr, members) in MEMBERS {
        assert_eq!(labels(&mut c, "", expr), members, "{expr}");
    }
    for (lets, expr) in [("  let t = T\n", "t"), ("  let lt = lib::T\n", "lt")] {
        assert_eq!(labels(&mut c, lets, expr), ["0", "1"], "{lets}{expr}");
    }
    c.close();
}

#[test]
fn unit_enum_bindings_hint_only_types_that_compile() {
    let text = source();
    let mut c = client(&text);
    let all = hints(&mut c, &text);
    let named: Vec<(&str, &str)> = all
        .iter()
        .map(|(at, label)| (text[..*at].rsplit(' ').next().unwrap(), label.as_str()))
        .collect();
    let expected: Vec<(&str, &str)> = LETS
        .iter()
        .map(|(statement, hint, _)| (statement.split(' ').nth(1).unwrap(), *hint))
        .collect();
    assert_eq!(named, expected);
    for (statement, _, detail) in LETS {
        let offset = text.find(&format!("  {statement}\n")).unwrap() + 6;
        let note = hover(&mut c, &text, offset).unwrap();
        assert_eq!(note, format!("**variable{detail}**"), "{statement}");
    }
    let mut annotated = text.clone();
    for (at, label) in all.iter().rev() {
        let mut single = text.clone();
        single.insert_str(*at, label);
        assert!(compiles(&single), "{label}\n{single}");
        annotated.insert_str(*at, label);
    }
    assert!(compiles(&annotated), "{annotated}");
    c.open(URI, &annotated);
    assert_eq!(hints(&mut c, &annotated), vec![]);
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    c.close();
}
