#![doc = "Pattern bindings through the language server stdio protocol."]

use recant_syntax::render::string;
use std::io::Write;
use std::process::{Command, Stdio};

fn requests(source: &str, markers: &[(&str, &str)], complete: bool) {
    let uri = "file:///pattern_matching.rc";
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-lsp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut send = |message: String| {
        write!(input, "Content-Length: {}\r\n\r\n{message}", message.len()).unwrap();
    };
    send(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#.into());
    send(format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":{},"languageId":"recant","version":1,"text":{}}}}}}}"#,
        string(uri),
        string(source)
    ));
    let mut checks = Vec::new();
    let mut id = 2;
    for (prefix, field) in markers {
        let end = source.find(prefix).unwrap() + prefix.len();
        for method in ["completion", "definition", "hover"] {
            let pos = if method == "completion" {
                if complete { end } else { source.len() }
            } else {
                end + 1
            };
            let before = &source[..pos];
            let line = before.bytes().filter(|b| *b == b'\n').count();
            let character = before.rsplit('\n').next().unwrap().encode_utf16().count();
            send(format!(
                r#"{{"jsonrpc":"2.0","id":{id},"method":"textDocument/{method}","params":{{"textDocument":{{"uri":{}}},"position":{{"line":{line},"character":{character}}}}}}}"#,
                string(uri)
            ));
            checks.push((id, method, *field));
            id += 1;
        }
    }
    send(format!(
        r#"{{"jsonrpc":"2.0","id":{id},"method":"shutdown"}}"#
    ));
    send(r#"{"jsonrpc":"2.0","method":"exit"}"#.into());
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let output = String::from_utf8(output.stdout).unwrap();
    if complete {
        assert!(output.contains(r#""diagnostics":[]"#), "{output}");
    }
    for (id, method, field) in checks {
        let response = output
            .split("Content-Length:")
            .find(|r| r.contains(&format!(r#""id":{id},"#)))
            .unwrap();
        assert!(
            !response.contains(r#""result":null"#),
            "{method} {field}: {response}"
        );
        match method {
            "completion" => {
                assert!(
                    response.contains(&format!(r#""label":"{field}""#)),
                    "{response}"
                );
                assert!(!response.contains(r#""label":"_""#), "{response}");
            }
            "definition" => assert!(
                response.contains(r#""uri":"file://"#) && response.contains(r#""range":{"#),
                "{response}"
            ),
            "hover" => assert!(response.contains(field), "{response}"),
            _ => unreachable!(),
        }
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
    requests(
        source,
        &[
            ("out += ", "value"),
            ("states[0] { out += ", "x"),
            ("S::B(item) => { out += ", "item"),
        ],
        true,
    );
    let unclosed = r#"edition "2027"
enum S { A, B(u32, u32) }
s: S
out: u32
fn main() { if let S::B(value, _) = s { out += value"#;
    requests(unclosed, &[("out += ", "value")], false);
}
