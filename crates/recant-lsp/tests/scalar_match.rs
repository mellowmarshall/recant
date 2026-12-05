#![doc = "Scalar pattern symbols through the language server protocol."]
#[path = "../src/json.rs"]
mod json;
use json::Json;
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn scalar_match_constants_support_navigation_rename_and_tokens() {
    let source = "edition \"2027\"\nconst OP_ADD = 1\nstruct Packet { kind: u32 }\np: Packet\nimpl Packet { const LIMIT = 8 fn classify(&self) { match self.kind { OP_ADD | Self::LIMIT => {}, _ => {} } } }\nfn main() { match p.kind { OP_ADD | Packet::LIMIT => {}, 10..=20 => {}, _ => {} } }\n";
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
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file:///scalar-match.rc","languageId":"recant","version":1,"text":{}}}}}}}"#,
        recant_syntax::render::string(source)
    ));
    let mut checks = Vec::new();
    let mut id = 2;
    for marker in ["OP_ADD", "Self::LIMIT", "Packet::LIMIT"] {
        let offset = source.rfind(marker).unwrap() + marker.len() - 2;
        let prefix = &source[..offset];
        let line = prefix.bytes().filter(|b| *b == b'\n').count();
        let character = prefix.rsplit('\n').next().unwrap().len();
        for method in [
            "hover",
            "definition",
            "references",
            "rename",
            "documentHighlight",
        ] {
            send(format!(
                r#"{{"jsonrpc":"2.0","id":{id},"method":"textDocument/{method}","params":{{"textDocument":{{"uri":"file:///scalar-match.rc"}},"position":{{"line":{line},"character":{character}}},"newName":"RENAMED","context":{{"includeDeclaration":true}}}}}}"#
            ));
            checks.push((id, method));
            id += 1;
        }
    }
    send(format!(
        r#"{{"jsonrpc":"2.0","id":{id},"method":"textDocument/semanticTokens/full","params":{{"textDocument":{{"uri":"file:///scalar-match.rc"}}}}}}"#
    ));
    let tokens_id = id;
    send(r#"{"jsonrpc":"2.0","id":99,"method":"shutdown"}"#.into());
    send(r#"{"jsonrpc":"2.0","method":"exit"}"#.into());
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let raw = String::from_utf8(output.stdout).unwrap();
    assert!(raw.contains("\"diagnostics\":[]"), "{raw}");
    let messages: Vec<Json> = raw
        .split("Content-Length: ")
        .filter_map(|f| f.split_once("\r\n\r\n"))
        .map(|(_, body)| json::parse(body.trim().as_bytes()).unwrap())
        .collect();
    let result = |id| {
        messages
            .iter()
            .find(|m| m.get("id").and_then(Json::integer::<u64>) == Some(id))
            .unwrap()
            .get("result")
            .unwrap()
    };
    for (id, method) in checks {
        let response = result(id);
        let encoded = response.encode();
        assert!(
            !matches!(encoded.as_str(), "null" | "[]" | "{}"),
            "{method}: {encoded}"
        );
        if matches!(method, "references" | "documentHighlight") {
            assert_eq!(response.array().unwrap().len(), 3, "{method}: {encoded}");
        }
        if method == "definition" {
            assert_eq!(
                response.get("uri").and_then(Json::str),
                Some("file:///scalar-match.rc")
            );
        }
        if method == "rename" {
            assert_eq!(encoded.matches("RENAMED").count(), 3, "{encoded}");
        }
    }
    let data = result(tokens_id).get("data").unwrap().array().unwrap();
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
