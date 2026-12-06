#![doc = "Expression matches through the language server stdio protocol."]
#[path = "../src/json.rs"]
mod json;
use json::{Json, number, object, string};
use std::io::Write;
use std::process::{Command, Stdio};

fn exchange(source: &str, requests: &[(&str, Json)]) -> Vec<Json> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-lsp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut send = |value: Json| {
        let message = value.encode();
        write!(input, "Content-Length: {}\r\n\r\n{message}", message.len()).unwrap();
    };
    send(object([
        ("jsonrpc", string("2.0")),
        ("id", number(0)),
        ("method", string("initialize")),
        ("params", object([])),
    ]));
    send(object([
        ("jsonrpc", string("2.0")),
        ("method", string("textDocument/didOpen")),
        (
            "params",
            object([(
                "textDocument",
                object([
                    ("uri", string("file:///expr-match.rc")),
                    ("languageId", string("recant")),
                    ("version", number(1)),
                    ("text", string(source)),
                ]),
            )]),
        ),
    ]));
    for (id, (method, params)) in requests.iter().enumerate() {
        send(object([
            ("jsonrpc", string("2.0")),
            ("id", number(id + 1)),
            ("method", string(format!("textDocument/{method}"))),
            ("params", params.clone()),
        ]));
    }
    send(object([
        ("jsonrpc", string("2.0")),
        ("id", number(99)),
        ("method", string("shutdown")),
    ]));
    send(object([
        ("jsonrpc", string("2.0")),
        ("method", string("exit")),
    ]));
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout)
        .unwrap()
        .split("Content-Length: ")
        .filter_map(|f| f.split_once("\r\n\r\n"))
        .map(|(_, body)| json::parse(body.trim().as_bytes()).unwrap())
        .collect()
}

fn params(line: usize, character: usize) -> Json {
    object([
        (
            "textDocument",
            object([("uri", string("file:///expr-match.rc"))]),
        ),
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

fn result(messages: &[Json], id: usize) -> &Json {
    messages
        .iter()
        .find(|m| m.get("id").and_then(Json::integer::<usize>) == Some(id))
        .unwrap()
        .get("result")
        .unwrap()
}

fn action_params() -> Json {
    object([
        (
            "textDocument",
            object([("uri", string("file:///expr-match.rc"))]),
        ),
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
    ])
}

#[test]
fn expression_scrutinee_navigation_and_folding() {
    let source = "edition \"2027\"\nx: u32\nout: u32\nfn main() {\n  match x & 3 {\n    0 => { out += 1 },\n    _ => {},\n  }\n}\n";
    let messages = exchange(
        source,
        &[
            ("hover", params(4, 8)),
            ("references", params(4, 8)),
            ("rename", params(4, 8)),
            ("foldingRange", params(4, 8)),
            ("definition", params(4, 8)),
        ],
    );
    assert!(
        messages
            .iter()
            .any(|m| m.encode().contains("\"diagnostics\":[]"))
    );
    assert!(result(&messages, 1).encode().contains("u32"));
    assert_eq!(result(&messages, 2).array().unwrap().len(), 2);
    assert_eq!(result(&messages, 3).encode().matches("renamed").count(), 2);
    assert!(result(&messages, 4).array().unwrap().iter().any(|r| {
        r.get("startLine").and_then(Json::integer::<usize>) == Some(4)
            && r.get("endLine").and_then(Json::integer::<usize>) == Some(7)
    }));
    assert!(result(&messages, 5).encode().contains("\"line\":1"));
}

#[test]
fn expression_match_quickfix_and_mutation_diagnostics() {
    let source = "edition \"2027\"\nx: u32\nfn main() { match x & 3 { 0 => {} } }\n";
    let messages = exchange(source, &[("codeAction", action_params())]);
    let actions = result(&messages, 1).array().unwrap();
    let action = actions
        .iter()
        .find(|a| a.get("title").and_then(Json::str) == Some("Add wildcard match arm"))
        .expect("wildcard action");
    let edit = &action
        .get("edit")
        .unwrap()
        .get("changes")
        .unwrap()
        .get("file:///expr-match.rc")
        .unwrap()
        .array()
        .unwrap()[0];
    let start = edit.get("range").unwrap().get("start").unwrap();
    let line = start.get("line").unwrap().integer::<usize>().unwrap();
    let column = start.get("character").unwrap().integer::<usize>().unwrap();
    let offset = source
        .split_inclusive('\n')
        .take(line)
        .map(str::len)
        .sum::<usize>()
        + column;
    let mut fixed = source.to_owned();
    fixed.insert_str(offset, edit.get("newText").unwrap().str().unwrap());
    recant_syntax::parse_checked(&fixed).unwrap();
    let bad = source.replace("0 => {}", "_ => { x += 1 }");
    let messages = exchange(&bad, &[]);
    assert!(
        messages.iter().any(|m| m.encode().contains("R-WF-026")),
        "{messages:?}"
    );
}
