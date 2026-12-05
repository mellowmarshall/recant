#![doc = "Runtime and reversed range loops."]
#[path = "../src/json.rs"]
mod json;

use json::Json;
use std::io::Write;
use std::process::{Command, Stdio};

fn requests(src: &str, requests: &[(&str, &str)]) -> Vec<Json> {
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
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file:///runtime-for.rc","languageId":"recant","version":1,"text":{}}}}}}}"#,
        recant_syntax::render::string(src)
    ));
    for (i, (method, marker)) in requests.iter().enumerate() {
        let end = src.rfind(marker).unwrap() + marker.len();
        let prefix = &src[..end];
        let line = prefix.bytes().filter(|b| *b == b'\n').count();
        let character = prefix.rsplit('\n').next().unwrap().encode_utf16().count();
        send(format!(
            r#"{{"jsonrpc":"2.0","id":{},"method":"textDocument/{method}","params":{{"textDocument":{{"uri":"file:///runtime-for.rc"}},"position":{{"line":{line},"character":{character}}}}}}}"#,
            i + 2
        ));
    }
    send(r#"{"jsonrpc":"2.0","id":99,"method":"shutdown"}"#.into());
    send(r#"{"jsonrpc":"2.0","method":"exit"}"#.into());
    drop(input);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let output = String::from_utf8(out.stdout).unwrap();
    output
        .split("Content-Length: ")
        .filter_map(|f| f.split_once("\r\n\r\n"))
        .map(|(_, body)| json::parse(body.trim().as_bytes()).unwrap())
        .collect()
}

#[test]
fn runtime_for_stdio_bounds_index_and_incomplete_scope() {
    for range in ["lo..hi", "(lo..hi).rev()", "(lo + 1)..hi"] {
        for close in ["}}", ""] {
            let src = format!(
                "edition \"2027\"\nlo: u32\nhi: u32\nx: u32\nfn main() {{\nfor i in {range} {{\nx += i\n{close}"
            );
            let messages = requests(
                &src,
                &[
                    ("hover", "x += i"),
                    ("definition", "x += i"),
                    ("hover", "..h"),
                    ("definition", "..h"),
                    ("hover", "in "),
                    ("completion", "x += "),
                    (
                        "hover",
                        if range.starts_with('(') {
                            "in (l"
                        } else {
                            "in l"
                        },
                    ),
                    (
                        "definition",
                        if range.starts_with('(') {
                            "in (l"
                        } else {
                            "in l"
                        },
                    ),
                ],
            );
            for id in [2, 3, 4, 5, 8, 9] {
                let result = messages
                    .iter()
                    .find(|m| m.get("id").and_then(Json::integer::<u64>) == Some(id))
                    .unwrap()
                    .get("result")
                    .unwrap();
                assert_ne!(result.encode(), "null", "{src}: {messages:?}");
                if id == 2 {
                    assert!(result.encode().contains("u32"), "{result:?}");
                }
                if id == 3 {
                    assert!(result.encode().contains(r#""line":5"#), "{result:?}");
                }
                if id == 5 {
                    assert!(result.encode().contains(r#""line":2"#), "{result:?}");
                }
                if id == 9 {
                    assert!(result.encode().contains(r#""line":1"#), "{result:?}");
                }
            }
            let completion = messages
                .iter()
                .find(|m| m.get("id").and_then(Json::integer::<u64>) == Some(7))
                .unwrap();
            assert!(
                completion
                    .get("result")
                    .and_then(Json::array)
                    .unwrap()
                    .iter()
                    .any(|item| item.get("label").and_then(Json::str) == Some("i")),
                "{completion:?}"
            );
        }
    }
}
