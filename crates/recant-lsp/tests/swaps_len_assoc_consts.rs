#![doc = "Associated constants over the language server stdio protocol."]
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
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file:///swaps-len.rc","languageId":"recant","version":1,"text":{}}}}}}}"#,
        recant_syntax::render::string(src)
    ));
    for (i, (method, marker)) in requests.iter().enumerate() {
        let end = src.rfind(marker).unwrap() + marker.len();
        let prefix = &src[..end];
        let line = prefix.bytes().filter(|b| *b == b'\n').count();
        let character = prefix.rsplit('\n').next().unwrap().encode_utf16().count();
        send(format!(
            r#"{{"jsonrpc":"2.0","id":{},"method":"textDocument/{method}","params":{{"textDocument":{{"uri":"file:///swaps-len.rc"}},"position":{{"line":{line},"character":{character}}}}}}}"#,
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
fn swaps_len_stdio_features_and_partial_completion() {
    let src = "edition \"2027\"\nstruct Point { x: u32 }\ntype Ring4 = Point\npts: [Point; 4]\nx: u32\nimpl Point { const DIMS = 2 fn count(&self, out: &mut u32) { out += Self::DIMS } }\nfn main() { x += Point::DIMS; x += Ring4::DIMS; x += len(pts) }\n";
    let messages = requests(
        src,
        &[
            ("completion", "Point::"),
            ("completion", "Ring4::"),
            ("completion", "Self::"),
            ("hover", "Point::DIM"),
            ("definition", "Self::DIM"),
            ("hover", "len(pt"),
            ("documentSymbol", "fn main"),
        ],
    );
    for id in 2..=8 {
        let message = messages
            .iter()
            .find(|m| m.get("id").and_then(Json::integer::<u64>) == Some(id))
            .unwrap();
        let encoded = message.encode();
        assert!(!encoded.contains("\"result\":null"), "{id}: {encoded}");
        if id <= 4 {
            assert!(
                message
                    .get("result")
                    .and_then(Json::array)
                    .unwrap()
                    .iter()
                    .any(|x| x.get("label").and_then(Json::str) == Some("DIMS")),
                "{id}: {encoded}"
            );
        }
        if id == 8 {
            assert!(encoded.contains("DIMS"), "{encoded}");
        }
    }
    for owner in ["Point", "Self", "Ring4"] {
        let src = format!(
            "edition \"2027\"\nstruct Point {{ x: u32 }}\ntype Ring4 = Point\nimpl Point {{ const DIMS = 2 fn count(&self, out: &mut u32) {{ out += {owner}::"
        );
        let messages = requests(&src, &[("completion", &format!("{owner}::"))]);
        assert!(
            messages
                .iter()
                .find(|m| m.get("id").and_then(Json::integer::<u64>) == Some(2))
                .unwrap()
                .encode()
                .contains("DIMS"),
            "{owner}"
        );
    }
}
