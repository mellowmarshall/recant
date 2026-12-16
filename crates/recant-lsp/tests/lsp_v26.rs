#![doc = "Self-referential constants that end cleanly, imported nominal types spelled as the open file can write them, and imported scalar `const fn` bindings over stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///lsp-v26/main.rc";
const HEAD: &str = "edition \"2027\"\n";
const TAIL: &str = "out: u32\nfn main() { out += 1 }\n";
const LIB: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nenum Mode { A, B }\nconst N = 2\nconst REC = Point { x: 1, y: 2 }\nconst TA: (Point, bool) = (Point { x: 1, y: 2 }, true)\nconst ROW: [Point; 1] = [Point { x: 1, y: 2 }]\nconst AN: [Point; N] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]\nconst EV = Mode::A\nconst SCALAR = 1 as u8\nconst TYPED: u8 = 1\nconst FLAG = true\nconst TFLAG: bool = true\nconst UNTYPED = 7\nconst fn make(v: u32) -> Point { Point { x: v, y: v } }\n";
const LEAF: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nconst TA: (Point, bool) = (Point { x: 1, y: 2 }, true)\n";
const MID: &str = "edition \"2027\"\nimport \"leaf.rc\" as leaf\nconst FWD_TA = leaf::TA\nconst FWD_T: (leaf::Point, bool) = leaf::TA\n";
const IMPORTS: &str = "import \"lib.rc\" as lib\nimport \"mid.rc\" as mid\n";

const CONSTANTS: [(&str, &str); 9] = [
    ("const LR = lib::REC", "lib::Point"),
    ("const LTA = lib::TA", "(lib::Point, bool)"),
    ("const LTA0 = lib::TA.0", "lib::Point"),
    ("const LEV = lib::EV", "lib::Mode"),
    ("const LS = lib::SCALAR", "u8"),
    ("const LF = lib::FLAG", "bool"),
    ("const LU = lib::UNTYPED", "word"),
    ("const MF = mid::FWD_TA", "(Point, bool)"),
    ("const MT = mid::FWD_T", "(Point, bool)"),
];

const USES: [(&str, &str); 4] = [
    ("lib::REC", "lib::Point"),
    ("lib::TA", "(lib::Point, bool)"),
    ("lib::EV", "lib::Mode"),
    ("mid::FWD_TA", "(Point, bool)"),
];

const LETS: [(&str, &str, &str); 17] = [
    (
        "let u8v = lib::TA",
        ": (lib::Point, bool)",
        " · (lib::Point, bool)",
    ),
    (
        "let row = lib::ROW",
        ": [lib::Point; 1]",
        " · [lib::Point; 1]",
    ),
    ("let an = lib::AN", "", ""),
    ("let t0 = lib::TA.0", ": lib::Point", " · lib::Point"),
    ("let t1 = lib::TA.1", ": bool", " · bool"),
    ("let mk = lib::make(1)", ": lib::Point", " · lib::Point"),
    ("let s = lib::SCALAR", ": u8", " · u8"),
    ("let ty = lib::TYPED", ": u8", " · u8"),
    ("let fl = lib::FLAG", ": bool", " · bool"),
    ("let tf = lib::TFLAG", ": bool", " · bool"),
    ("let u = lib::UNTYPED", ": u32", " · word"),
    ("let s2 = LS", ": u8", " · u8"),
    ("let fl2 = LF", ": bool", " · bool"),
    ("let u2 = LU", ": u32", " · word"),
    ("let sum = lib::SCALAR + 1", ": u8", " · u8"),
    ("let fw = mid::FWD_TA", "", ""),
    ("let ft = mid::FWD_T", "", ""),
];

fn source() -> String {
    let constants: String = CONSTANTS.iter().map(|(c, _)| format!("{c}\n")).collect();
    let lets: String = LETS.iter().map(|(l, _, _)| format!("  {l}\n")).collect();
    format!("{HEAD}{IMPORTS}{constants}const fn probe(v: u32) -> u32 {{\n{lets}  v\n}}\n{TAIL}")
}

fn compiles(text: &str) -> bool {
    recant_syntax::contracts::parse_file_with(
        std::path::Path::new("/lsp-v26/main.rc"),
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

fn client(files: &[(&str, &str)]) -> Client {
    let mut c = Client::start();
    c.initialize();
    for (name, text) in files {
        c.open(&format!("file:///lsp-v26/{name}"), text);
    }
    c
}

fn imported(text: &str) -> Client {
    client(&[
        ("leaf.rc", LEAF),
        ("mid.rc", MID),
        ("lib.rc", LIB),
        ("main.rc", text),
    ])
}

fn hover(c: &mut Client, uri: &str, text: &str, offset: usize) -> Option<String> {
    let result = c.result("textDocument/hover", at(uri, text, offset));
    let note = field(result.get("contents")?, "value").str().unwrap();
    Some(note.split('\n').next().unwrap().to_owned())
}

fn hints(c: &mut Client, uri: &str, text: &str) -> Vec<(usize, String)> {
    let mut params = doc(uri);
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

fn survives(files: &[(&str, &str)], root: &str, needles: &[&str]) {
    let mut c = client(files);
    let uri = format!("file:///lsp-v26/{root}");
    let text = files.iter().find(|(name, _)| *name == root).unwrap().1;
    hints(&mut c, &uri, text);
    for needle in needles {
        let offset = text
            .find(needle)
            .unwrap_or_else(|| panic!("{needle} in {text}"))
            + needle.len()
            - 1;
        let note = hover(&mut c, &uri, text, offset);
        assert!(
            matches!(
                note.as_deref(),
                None | Some(
                    "**constant**" | "**constant · word**" | "**variable**" | "**variable · word**"
                )
            ),
            "{needle}: {note:?}\n{text}"
        );
        for method in ["completion", "definition"] {
            let method = format!("textDocument/{method}");
            c.result(&method, at(&uri, text, offset));
        }
        let mut params = at(&uri, text, offset);
        put(
            &mut params,
            "context",
            object([("includeDeclaration", Json::Bool(true))]),
        );
        c.result("textDocument/references", params);
    }
    c.close();
}

#[test]
fn self_referential_constants_end_cleanly_in_every_request() {
    let probe = |lets: &str| format!("const fn probe(v: u32) -> u32 {{\n{lets}  v\n}}\n{TAIL}");
    let with = |value: &str| {
        format!("out: u32\nfn main() {{ with {{ let r = {value} }} do {{ out += 1 }} }}\n")
    };
    let cases = [
        (
            format!("{HEAD}const R = R.0\n{}", probe("  let r = R\n")),
            vec!["let r", "= R", "const R"],
        ),
        (
            format!("{HEAD}const R = R.0\n{}", probe("  let r = R.0\n")),
            vec!["let r", "= R", "= R.0"],
        ),
        (
            format!("{HEAD}const R = R.0\n{}", with("R")),
            vec!["let r", "= R"],
        ),
        (
            format!("{HEAD}const R = R.0\n{}", with("R.0")),
            vec!["let r", "= R", "= R.0"],
        ),
        (
            format!(
                "{HEAD}const A = B.0\nconst B = A.0\n{}",
                probe("  let a = A\n")
            ),
            vec!["let a", "= A", "const A", "const B", "B.0"],
        ),
        (
            format!("{HEAD}const R = R.0.1\n{}", probe("  let r = R\n")),
            vec!["let r", "= R", "R.0", "R.0.1"],
        ),
        (
            format!("{HEAD}const S = S[0]\n{}", probe("  let s = S\n")),
            vec!["let s", "= S", "const S"],
        ),
        (
            format!(
                "{HEAD}struct Point {{ x: u32, y: u32 }}\nconst P = P.x\n{}",
                probe("  let p = P\n")
            ),
            vec!["let p", "= P", "P.x"],
        ),
        (
            format!(
                "{HEAD}const W = (W.0, W.0, W.0, W.0, W.0, W.0)\nconst V = (W.0.0, V.1.1, W.2)\n{}",
                probe("  let w = W\n  let x = W.0\n  let y = V.1\n")
            ),
            vec!["let w", "let x", "let y", "const W", "const V", "V.1.1"],
        ),
    ];
    for (text, needles) in &cases {
        survives(&[("main.rc", text)], "main.rc", needles);
    }
    let a = format!(
        "{HEAD}import \"b.rc\" as b\nconst R = b::R.0\n{}",
        probe("  let r = R\n")
    );
    let b = format!("{HEAD}import \"a.rc\" as a\nconst R = a::R.0\n");
    let main = format!(
        "{HEAD}import \"a.rc\" as a\n{}",
        probe("  let r = a::R\n  let q = a::R.0\n")
    );
    let files = [
        ("b.rc", b.as_str()),
        ("a.rc", a.as_str()),
        ("main.rc", main.as_str()),
    ];
    survives(&files, "a.rc", &["let r", "= R", "b::R", "b::R.0"]);
    survives(&files, "b.rc", &["const R", "a::R", "a::R.0"]);
    survives(&files, "main.rc", &["let r", "a::R", "let q", "a::R.0"]);
}

#[test]
fn imported_nominal_types_hover_as_the_open_file_spells_them() {
    let text = source();
    assert!(compiles(&text));
    let mut c = imported(&text);
    for (decl, ty) in CONSTANTS {
        let offset = text.find(&format!("\n{decl}\n")).unwrap() + 7;
        let note = hover(&mut c, URI, &text, offset).unwrap();
        assert_eq!(note, format!("**constant · {ty}**"), "{decl}");
    }
    let lets: String = USES
        .iter()
        .map(|(path, _)| format!("  let _ = {path}\n"))
        .collect();
    let used = format!("{HEAD}{IMPORTS}const fn probe(v: u32) -> u32 {{\n{lets}  v\n}}\n{TAIL}");
    assert!(compiles(&used));
    c.open(URI, &used);
    for (path, ty) in USES {
        let offset = used.find(&format!("{path}\n")).unwrap() + path.len() - 1;
        let note = hover(&mut c, URI, &used, offset).unwrap();
        assert_eq!(note, format!("**constant · {ty}**"), "{path}");
    }
    assert_eq!(hints(&mut c, URI, &used), vec![]);
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    c.close();
}

#[test]
fn imported_bindings_hint_only_types_that_compile() {
    let text = source();
    let mut c = imported(&text);
    let all = hints(&mut c, URI, &text);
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
    for (statement, _, detail) in LETS {
        let offset = text.find(&format!("  {statement}\n")).unwrap() + 6;
        let note = hover(&mut c, URI, &text, offset).unwrap();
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
    for (statement, wrong) in [
        ("let u8v = lib::TA", "let u8v: (Point, bool) = lib::TA"),
        (
            "let fw = mid::FWD_TA",
            "let fw: (Point, bool) = mid::FWD_TA",
        ),
        (
            "let fw = mid::FWD_TA",
            "let fw: (leaf::Point, bool) = mid::FWD_TA",
        ),
        (
            "let ft = mid::FWD_T",
            "let ft: (leaf::Point, bool) = mid::FWD_T",
        ),
        ("let an = lib::AN", "let an: [lib::Point; N] = lib::AN"),
    ] {
        assert!(!compiles(&text.replacen(statement, wrong, 1)), "{wrong}");
    }
    c.open(URI, &annotated);
    assert_eq!(hints(&mut c, URI, &annotated), vec![]);
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    c.close();
}

#[test]
fn transitive_alias_and_foreign_length_do_not_hint_invalid_types() {
    let text = format!(
        "{HEAD}import \"mid.rc\" as mid\nimport \"leaf.rc\" as lf\nconst MT = mid::FWD_T\nconst fn probe(v: u32) -> u32 {{\n  let ft = mid::FWD_T\n  let direct = lf::TA\n  v\n}}\n{TAIL}"
    );
    assert!(compiles(&text));
    assert!(compiles(&text.replacen(
        "let ft = mid::FWD_T",
        "let ft: (lf::Point, bool) = mid::FWD_T",
        1,
    )));
    assert!(!compiles(&text.replacen(
        "let ft = mid::FWD_T",
        "let ft: (mid::leaf::Point, bool) = mid::FWD_T",
        1,
    )));
    let mut c = imported(&text);
    let all = hints(&mut c, URI, &text);
    let named: Vec<(&str, &str)> = all
        .iter()
        .map(|(at, label)| (text[..*at].rsplit(' ').next().unwrap(), label.as_str()))
        .collect();
    assert_eq!(named, vec![("direct", ": (lf::Point, bool)")]);
    let mut annotated = text.clone();
    for (at, label) in all.iter().rev() {
        annotated.insert_str(*at, label);
    }
    assert!(compiles(&annotated), "{annotated}");
    let mt = text.find("\nconst MT = mid::FWD_T\n").unwrap() + 7;
    assert_eq!(
        hover(&mut c, URI, &text, mt).as_deref(),
        Some("**constant · (lf::Point, bool)**")
    );
    let ft = text.find("  let ft = mid::FWD_T\n").unwrap() + 6;
    assert_eq!(
        hover(&mut c, URI, &text, ft).as_deref(),
        Some("**variable**")
    );
    c.close();
}
