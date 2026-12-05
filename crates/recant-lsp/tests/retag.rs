#![doc = "Retag language services over the stdio protocol."]
#[path = "../src/json.rs"]
#[allow(dead_code)]
mod json;

use json::Json;
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn retag_navigation_hover_and_completion() {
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
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-lsp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut send = |message: String| {
        write!(input, "Content-Length: {}\r\n\r\n{message}", message.len()).unwrap();
    };
    send(r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{}}"#.into());
    send(format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file:///retag.rc","languageId":"recant","version":1,"text":{}}}}}}}"#,
        recant_syntax::render::string(source)
    ));
    for (i, (method, marker, shift, _)) in requests.iter().enumerate() {
        let offset = source.find(marker).unwrap() + shift;
        let line = source[..offset].bytes().filter(|&b| b == b'\n').count();
        let character = source[..offset].rsplit('\n').next().unwrap().len();
        let id = i + 1;
        send(format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"textDocument/{method}","params":{{"textDocument":{{"uri":"file:///retag.rc"}},"position":{{"line":{line},"character":{character}}}}}}}"#
        ));
    }
    send(r#"{"jsonrpc":"2.0","id":99,"method":"shutdown"}"#.into());
    send(r#"{"jsonrpc":"2.0","method":"exit"}"#.into());
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let output = String::from_utf8(output.stdout).unwrap();
    assert!(output.contains("\"diagnostics\":[]"), "{output}");
    let messages: Vec<_> = output
        .split("Content-Length: ")
        .filter_map(|f| f.split_once("\r\n\r\n"))
        .map(|(_, b)| json::parse(b.as_bytes()).unwrap())
        .collect();
    for (i, (method, marker, _, want)) in requests.iter().enumerate() {
        let reply = messages
            .iter()
            .find(|m| m.get("id").and_then(Json::integer) == Some((i + 1) as i64))
            .unwrap();
        let result = reply.get("result").unwrap().encode();
        assert!(
            result.contains(want),
            "{method} at {marker}: {result}, wanted {want}"
        );
    }
}
