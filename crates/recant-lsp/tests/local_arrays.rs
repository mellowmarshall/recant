#![doc = "Local array editor operations through the real stdio server."]

#[path = "../src/json.rs"]
mod json;

use json::Json;
use recant_syntax::render::string;
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn local_arrays_stdio_hover_definition_completion_closed_and_eof() {
    for body in [
        "local buf: [u32; 4] { out ^= buf[0] } delocal buf\n}",
        "local buf: [u32; 4] { out ^= buf",
        "with { let buf: [u32; 4]; buf[0] += 1 } do { out ^= buf[0] }\n}",
        "with { let buf: [u32; 4]; buf[0] += 1 } do { out ^= buf",
        "let buf: [u32; 4]; out ^= buf[0]\n}",
        "let buf: [u32; 4]; out ^= buf",
    ] {
        let source = format!("edition \"2027\"\nout: u32\nfn main() {{\n{body}");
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
            r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file:///local-arrays.rc","languageId":"recant","version":1,"text":{}}}}}}}"#,
            string(&source)
        ));
        let at = source.find("out ^= buf").unwrap() + "out ^= b".len();
        let line = source[..at].bytes().filter(|b| *b == b'\n').count();
        let character = source[..at]
            .rsplit('\n')
            .next()
            .unwrap()
            .encode_utf16()
            .count();
        for (id, method) in [(2, "hover"), (3, "definition"), (4, "completion")] {
            send(format!(
                r#"{{"jsonrpc":"2.0","id":{id},"method":"textDocument/{method}","params":{{"textDocument":{{"uri":"file:///local-arrays.rc"}},"position":{{"line":{line},"character":{character}}}}}}}"#
            ));
        }
        send(r#"{"jsonrpc":"2.0","id":5,"method":"shutdown"}"#.into());
        send(r#"{"jsonrpc":"2.0","method":"exit"}"#.into());
        drop(input);
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        let text = String::from_utf8(output.stdout).unwrap();
        let messages: Vec<_> = text
            .split("Content-Length: ")
            .filter_map(|f| f.split_once("\r\n\r\n"))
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
        assert!(
            result(2).encode().contains("buf: [u32; 4]"),
            "{source}\n{text}"
        );
        assert_eq!(
            result(3)
                .get("range")
                .unwrap()
                .get("start")
                .unwrap()
                .get("line")
                .and_then(Json::integer),
            Some(3),
            "{text}"
        );
        let items = result(4)
            .get("items")
            .and_then(Json::array)
            .or_else(|| result(4).array())
            .unwrap();
        assert!(
            items
                .iter()
                .any(|i| i.get("label").and_then(Json::str) == Some("buf")),
            "{source}\n{text}"
        );
    }
}
