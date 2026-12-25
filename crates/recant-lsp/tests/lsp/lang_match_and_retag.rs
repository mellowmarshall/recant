#![doc = "Expression match, pattern matching, retag, and scalar match over LSP stdio."]

use crate::json::{Json, number, object, string};
use crate::protocol::{Client, apply, at, doc, field, put};
use crate::queries::{diag_codes, started};

fn match_params(uri: &str, line: usize, character: usize) -> Json {
    object([
        ("textDocument", object([("uri", string(uri))])),
        (
            "position",
            object([("line", number(line)), ("character", number(character))]),
        ),
        (
            "context",
            object([("includeDeclaration", Json::Bool(true))]),
        ),
        ("newName", string("renamed")),
    ])
}

#[test]
fn expression_scrutinee_navigation_and_folding() {
    let uri = "file:///expr-match.rc";
    let source = "edition \"2027\"\nx: u32\nout: u32\nfn main() {\n  match x & 3 {\n    0 => { out += 1 },\n    _ => {},\n  }\n}\n";
    let mut client = started();
    client.open(uri, source);
    let hov = client.result("textDocument/hover", match_params(uri, 4, 8));
    let refs = client.result("textDocument/references", match_params(uri, 4, 8));
    let ren = client.result("textDocument/rename", match_params(uri, 4, 8));
    let folds = client.result("textDocument/foldingRange", match_params(uri, 4, 8));
    let def = client.result("textDocument/definition", match_params(uri, 4, 8));
    assert_eq!(client.diagnostics[uri], Json::Array(vec![]));
    client.close();

    assert!(hov.encode().contains("u32"));
    assert_eq!(refs.array().unwrap().len(), 2);
    assert_eq!(ren.encode().matches("renamed").count(), 2);
    assert!(folds.array().unwrap().iter().any(|r| {
        field(r, "startLine").integer::<usize>() == Some(4)
            && field(r, "endLine").integer::<usize>() == Some(7)
    }));
    assert!(def.encode().contains("\"line\":1"));
}

#[test]
fn expression_match_quickfix_and_mutation_diagnostics() {
    let uri = "file:///expr-match.rc";
    let source = "edition \"2027\"\nx: u32\nfn main() { match x & 3 { 0 => {} } }\n";
    let mut client = started();
    client.open(uri, source);
    let params = object([
        ("textDocument", object([("uri", string(uri))])),
        (
            "range",
            object([
                (
                    "start",
                    object([("line", number(0)), ("character", number(0))]),
                ),
                (
                    "end",
                    object([("line", number(3)), ("character", number(0))]),
                ),
            ]),
        ),
        ("context", object([("diagnostics", Json::Array(vec![]))])),
    ]);
    let actions = client.result("textDocument/codeAction", params);
    let action = actions
        .array()
        .unwrap()
        .iter()
        .find(|a| a.get("title").and_then(Json::str) == Some("Add wildcard match arm"))
        .expect("wildcard action");
    let edits = field(field(field(action, "edit"), "changes"), uri);
    let fixed = apply(source, edits);
    recant_syntax::parse_checked(&fixed).unwrap();

    let bad = source.replace("0 => {}", "_ => { x += 1 }");
    let codes = diag_codes(&mut client, uri, &bad);
    assert!(codes.iter().any(|c| c == "R-WF-026"), "{codes:?}");
    client.close();
}

fn check_pattern_bindings(
    client: &mut Client,
    source: &str,
    markers: &[(&str, &str)],
    complete: bool,
) {
    let uri = "file:///pattern_matching.rc";
    client.open(uri, source);
    for &(prefix, field_name) in markers {
        let end = source.find(prefix).unwrap() + prefix.len();
        for method in ["completion", "definition", "hover"] {
            let offset = if method == "completion" {
                if complete { end } else { source.len() }
            } else {
                end + 1
            };
            let req = format!("textDocument/{method}");
            let res = client.result(&req, at(uri, source, offset));
            let text = res.encode();
            assert_ne!(text, "null", "{method} {field_name}: {text}");
            match method {
                "completion" => {
                    assert!(
                        text.contains(&format!(r#""label":"{field_name}""#)),
                        "{text}"
                    );
                    assert!(!text.contains(r#""label":"_""#), "{text}");
                }
                "definition" => assert!(
                    text.contains(r#""uri":"file://"#) && text.contains(r#""range":{"#),
                    "{text}"
                ),
                "hover" => assert!(text.contains(field_name), "{text}"),
                _ => unreachable!(),
            }
        }
    }
    if complete {
        assert_eq!(client.diagnostics[uri], Json::Array(vec![]));
    }
}

#[test]
fn pattern_matching_stdio_bindings_and_eof() {
    let source = r#"edition "2027"
enum S { A, B(u32), C { x: u32, y: u32 } }
s: S
states: [S; 2]
out: u32
fn main() {
  if let S::B(value) = s { out += value }
  if let S::C { x, .. } = states[0] { out += x }
  match states[1] { S::B(item) => { out += item }, S::C { .. } | S::A => {} }
}
"#;
    let unclosed = r#"edition "2027"
enum S { A, B(u32, u32) }
s: S
out: u32
fn main() { if let S::B(value, _) = s { out += value"#;
    let mut client = started();
    check_pattern_bindings(
        &mut client,
        source,
        &[
            ("out += ", "value"),
            ("states[0] { out += ", "x"),
            ("S::B(item) => { out += ", "item"),
        ],
        true,
    );
    check_pattern_bindings(&mut client, unclosed, &[("out += ", "value")], false);
    client.close();
}

#[test]
fn retag_navigation_hover_and_completion() {
    let uri = "file:///retag.rc";
    let source = "edition \"2027\"\nenum State { Idle, Active(u32) }\ntype Alias = State\ns: Alias\nretag: u32\nimpl State { fn start(&mut self) { retag self: Self::Idle -> Self::Active } }\nfn main() { retag s: Alias::Idle -> State::Active; retag += 1 }\n";
    let requests = [
        ("hover", "retag s:", 0, "**retag**"),
        ("definition", "retag s:", 6, "\"line\":3"),
        ("hover", "retag s:", 6, "s: Alias"),
        ("completion", "retag s:", 7, "\"label\":\"s\""),
        ("definition", "Alias::Idle", 0, "\"line\":2"),
        ("hover", "Alias::Idle", 0, "type Alias = State"),
        ("completion", "retag s: Alias", 13, "\"label\":\"Alias\""),
        ("definition", "Alias::Idle", 7, "\"line\":1"),
        ("hover", "Alias::Idle", 7, "Idle"),
        ("completion", "Alias::", 7, "\"label\":\"Active\""),
        ("definition", "State::Active", 0, "\"line\":1"),
        ("hover", "State::Active", 0, "enum State"),
        ("definition", "State::Active", 7, "\"line\":1"),
        ("hover", "State::Active", 7, "Active(u32)"),
        ("completion", "State::", 7, "\"label\":\"Idle\""),
        ("definition", "retag self", 6, "\"line\":5"),
        ("hover", "retag self", 6, "self"),
        ("definition", "Self::Idle", 0, "\"line\":1"),
        ("hover", "Self::Idle", 0, "enum State"),
        ("completion", "retag self: Self", 15, "\"label\":\"Self\""),
        ("definition", "Self::Idle", 6, "\"line\":1"),
        ("completion", "Self::", 6, "\"label\":\"Active\""),
        ("definition", "Self::Active", 6, "\"line\":1"),
        ("hover", "Self::Active", 6, "Active(u32)"),
        ("hover", "retag +=", 0, "retag: u32"),
    ];
    let mut client = started();
    client.open(uri, source);
    for (method, marker, shift, want) in requests {
        let offset = source.find(marker).unwrap() + shift;
        let req = format!("textDocument/{method}");
        let result = client.result(&req, at(uri, source, offset)).encode();
        assert!(
            result.contains(want),
            "{method} at {marker}: {result}, wanted {want}"
        );
    }
    assert_eq!(client.diagnostics[uri], Json::Array(vec![]));
    client.close();
}

#[test]
fn scalar_match_constants_support_navigation_rename_and_tokens() {
    let uri = "file:///scalar-match.rc";
    let source = "edition \"2027\"\nconst OP_ADD = 1\nstruct Packet { kind: u32 }\np: Packet\nimpl Packet { const LIMIT = 8 fn classify(&self) { match self.kind { OP_ADD | Self::LIMIT => {}, _ => {} } } }\nfn main() { match p.kind { OP_ADD | Packet::LIMIT => {}, 10..=20 => {}, _ => {} } }\n";
    let mut client = started();
    client.open(uri, source);
    for marker in ["OP_ADD", "Self::LIMIT", "Packet::LIMIT"] {
        let offset = source.rfind(marker).unwrap() + marker.len() - 2;
        for method in [
            "hover",
            "definition",
            "references",
            "rename",
            "documentHighlight",
        ] {
            let mut params = at(uri, source, offset);
            put(&mut params, "newName", string("RENAMED"));
            put(
                &mut params,
                "context",
                object([("includeDeclaration", Json::Bool(true))]),
            );
            let req = format!("textDocument/{method}");
            let response = client.result(&req, params);
            let encoded = response.encode();
            assert!(
                !matches!(encoded.as_str(), "null" | "[]" | "{}"),
                "{method}: {encoded}"
            );
            if matches!(method, "references" | "documentHighlight") {
                assert_eq!(response.array().unwrap().len(), 3, "{method}: {encoded}");
            }
            if method == "definition" {
                assert_eq!(field(&response, "uri").str(), Some(uri));
            }
            if method == "rename" {
                assert_eq!(encoded.matches("RENAMED").count(), 3, "{encoded}");
            }
        }
    }
    let tokens = client.result("textDocument/semanticTokens/full", doc(uri));
    assert_eq!(client.diagnostics[uri], Json::Array(vec![]));
    client.close();

    let data = field(&tokens, "data").array().unwrap();
    let (mut line, mut column) = (0usize, 0usize);
    let mut constants = Vec::new();
    for token in data.as_chunks::<5>().0 {
        let delta = token[0].integer::<usize>().unwrap();
        line += delta;
        column = if delta == 0 {
            column + token[1].integer::<usize>().unwrap()
        } else {
            token[1].integer::<usize>().unwrap()
        };
        let len = token[2].integer::<usize>().unwrap();
        if token[3].integer::<usize>().unwrap() == 7
            && token[4].integer::<usize>().unwrap() & 2 != 0
        {
            constants.push(source.lines().nth(line).unwrap()[column..column + len].to_owned());
        }
    }
    assert_eq!(
        constants.iter().filter(|s| s.as_str() == "OP_ADD").count(),
        3,
        "{constants:?}"
    );
    assert_eq!(
        constants.iter().filter(|s| s.as_str() == "LIMIT").count(),
        3,
        "{constants:?}"
    );
}
