#![doc = "Scoped record and indexed call integration tests."]

#[path = "../src/json.rs"]
mod json;

use json::Json;
use recant_syntax::render::string;
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn local_records_and_indexed_method_stdio_features() {
    let source = "edition \"2027\"\nstruct Point { x: u32 }\npts: [Point; 4]\ni: u32\ndx: u32\nimpl Point { fn add(&mut self, delta: &u32) { self.x += delta } }\nfn main() { local tmp: Point { cant tmp.add(&dx); recant tmp.add(&dx) } delocal tmp; with { let value: Point } do { cant value.add(&dx); recant value.add(&dx) }; cant pts[i].add(&dx) }\n";
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-lsp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut send = |message: String| {
        write!(input, "Content-Length: {}\r\n\r\n{message}", message.len()).unwrap();
    };
    send(
        json::object([
            ("jsonrpc", json::string("2.0")),
            ("id", json::number(1)),
            ("method", json::string("initialize")),
            ("params", json::object([])),
        ])
        .encode(),
    );
    send(format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file:///local-records.rc","languageId":"recant","version":1,"text":{}}}}}}}"#,
        string(source)
    ));
    for (id, method, marker) in [
        (2, "completion", "tmp."),
        (3, "completion", "value."),
        (4, "completion", "pts[i]."),
        (5, "hover", "tmp.ad"),
        (6, "hover", "pts[i].ad"),
        (7, "definition", "tmp.ad"),
        (8, "definition", "pts[i].ad"),
        (9, "signatureHelp", "pts[i].add("),
        (10, "signatureHelp", "tmp.add("),
    ] {
        let at = source.find(marker).unwrap() + marker.len();
        let prefix = &source[..at];
        let line = prefix.bytes().filter(|b| *b == b'\n').count();
        let character = prefix.rsplit('\n').next().unwrap().encode_utf16().count();
        send(format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"textDocument/{method}","params":{{"textDocument":{{"uri":"file:///local-records.rc"}},"position":{{"line":{line},"character":{character}}}}}}}"#
        ));
    }
    send(r#"{"jsonrpc":"2.0","id":11,"method":"shutdown"}"#.into());
    send(r#"{"jsonrpc":"2.0","method":"exit"}"#.into());
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    let messages: Vec<_> = text
        .split("Content-Length: ")
        .filter_map(|frame| frame.split_once("\r\n\r\n"))
        .map(|(_, body)| json::parse(body.as_bytes()).unwrap())
        .collect();
    let result = |id| {
        messages
            .iter()
            .find(|m| m.get("id").and_then(Json::integer) == Some(id))
            .unwrap()
            .get("result")
            .unwrap()
    };
    for id in [2, 3, 4] {
        let items = result(id)
            .get("items")
            .and_then(Json::array)
            .or_else(|| result(id).array())
            .unwrap();
        for label in ["x", "add"] {
            assert!(
                items
                    .iter()
                    .any(|i| i.get("label").and_then(Json::str) == Some(label)),
                "{id}: {text}"
            );
        }
    }
    for id in [5, 6] {
        assert!(
            result(id)
                .encode()
                .contains("fn add(&mut self, delta: &u32)"),
            "{id}: {text}"
        );
    }
    for id in [7, 8] {
        assert_eq!(
            result(id).get("uri").and_then(Json::str),
            Some("file:///local-records.rc")
        );
        assert_eq!(
            result(id)
                .get("range")
                .unwrap()
                .get("start")
                .unwrap()
                .get("line")
                .and_then(Json::integer),
            Some(5)
        );
    }
    for id in [9, 10] {
        let label = result(id).get("signatures").unwrap().array().unwrap()[0]
            .get("label")
            .unwrap()
            .str()
            .unwrap();
        assert!(
            label.contains("delta: &u32") && !label.contains("self"),
            "{id}: {text}"
        );
    }
}

#[test]
fn local_records_completion_during_incomplete_typing() {
    for (source, marker) in [
        (
            "edition \"2027\"\nstruct Point { x: u32 }\nimpl Point { fn add(&mut self, d: &u32) { self.x += d } }\nfn main() { local tmp: Point { tmp. } delocal tmp }\n",
            "tmp.",
        ),
        (
            "edition \"2027\"\nstruct Point { x: u32 }\nimpl Point { fn add(&mut self, d: &u32) { self.x += d } }\nfn main() { local tmp: Point { tmp.",
            "tmp.",
        ),
        (
            "edition \"2027\"\nstruct Point { x: u32 }\nimpl Point { fn add(&mut self, d: &u32) { self.x += d } }\nfn main() { with { let value: Point } do { value. } }\n",
            "value.",
        ),
        (
            "edition \"2027\"\nstruct Point { x: u32 }\nimpl Point { fn add(&mut self, d: &u32) { self.x += d } }\nfn main() { with { let value: Point } do { value.",
            "value.",
        ),
        (
            "edition \"2027\"\nstruct Point { x: u32 }\nimpl Point { fn add(&mut self, d: &u32) { self.x += d } }\nfn main() { let value: Point\n value.",
            "value.",
        ),
        (
            "edition \"2027\"\nstruct Point { x: u32 }\nimpl Point { fn add(&mut self, d: &u32) { self.x += d }\n fn work(&mut self) { local tmp: Point { tmp. } delocal tmp } }\n",
            "tmp.",
        ),
    ] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_recant-lsp"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut send = |message: String| {
            write!(input, "Content-Length: {}\r\n\r\n{message}", message.len()).unwrap();
        };
        send(
            json::object([
                ("jsonrpc", json::string("2.0")),
                ("id", json::number(1)),
                ("method", json::string("initialize")),
                ("params", json::object([])),
            ])
            .encode(),
        );
        send(format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file:///partial-local.rc","languageId":"recant","version":1,"text":{}}}}}}}"#,
            string(source)
        ));
        let at = source.rfind(marker).unwrap() + marker.len();
        let prefix = &source[..at];
        let line = prefix.bytes().filter(|b| *b == b'\n').count();
        let character = prefix.rsplit('\n').next().unwrap().encode_utf16().count();
        send(format!(
            r#"{{"jsonrpc":"2.0","id":2,"method":"textDocument/completion","params":{{"textDocument":{{"uri":"file:///partial-local.rc"}},"position":{{"line":{line},"character":{character}}}}}}}"#
        ));
        send(r#"{"jsonrpc":"2.0","id":3,"method":"shutdown"}"#.into());
        send(r#"{"jsonrpc":"2.0","method":"exit"}"#.into());
        drop(input);
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        let text = String::from_utf8(output.stdout).unwrap();
        let messages: Vec<_> = text
            .split("Content-Length: ")
            .filter_map(|frame| frame.split_once("\r\n\r\n"))
            .map(|(_, body)| json::parse(body.as_bytes()).unwrap())
            .collect();
        let result = messages
            .iter()
            .find(|m| m.get("id").and_then(Json::integer) == Some(2))
            .unwrap()
            .get("result")
            .unwrap();
        let items = result
            .get("items")
            .and_then(Json::array)
            .or_else(|| result.array())
            .unwrap();
        for label in ["x", "add"] {
            assert!(
                items
                    .iter()
                    .any(|i| i.get("label").and_then(Json::str) == Some(label)),
                "missing {label} for `{source}`: {text}"
            );
        }
    }
}
