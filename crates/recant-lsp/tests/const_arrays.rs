#![doc = "Typed constant arrays over the language server stdio protocol."]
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
    let library = "edition \"2027\"\nconst K: [u8; 2] = [1, 2]\n";
    send(format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file:///const-arrays/lib.rc","languageId":"recant","version":1,"text":{}}}}}}}"#,
        recant_syntax::render::string(library)
    ));
    send(format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file:///const-arrays/main.rc","languageId":"recant","version":1,"text":{}}}}}}}"#,
        recant_syntax::render::string(src)
    ));
    for (i, (method, marker)) in requests.iter().enumerate() {
        let end = src.rfind(marker).unwrap() + marker.len() - usize::from(*method != "completion");
        let prefix = &src[..end];
        let line = prefix.bytes().filter(|b| *b == b'\n').count();
        let character = prefix.rsplit('\n').next().unwrap().encode_utf16().count();
        send(format!(
            r#"{{"jsonrpc":"2.0","id":{},"method":"textDocument/{method}","params":{{"textDocument":{{"uri":"file:///const-arrays/main.rc"}},"position":{{"line":{line},"character":{character}}}}}}}"#,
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
fn const_arrays_stdio_hover_definition_completion() {
    let src = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst K: [u8; 2] = [3, 4]\nstruct Aes { x: u32 }\nout: u8\ni: u32\nimpl Aes { const SBOX: [u8; 2] = [5, 6] fn read(&self, out: &mut u8, i: u32) { out ^= Self::SBOX[i] } }\nfn main() { out ^= K[i]; out ^= lib::K[i]; out ^= Aes::SBOX[i] }\n";
    let cases = [
        ("hover", "out ^= K"),
        ("definition", "out ^= K"),
        ("completion", "out ^= K"),
        ("hover", "Self::SBO"),
        ("definition", "Self::SBO"),
        ("completion", "Self::"),
        ("hover", "lib::K"),
        ("definition", "lib::K"),
        ("completion", "lib::"),
        ("hover", "Aes::SBO"),
        ("definition", "Aes::SBO"),
        ("completion", "Aes::"),
    ];
    let messages = requests(src, &cases);
    for (i, (method, marker)) in cases.iter().enumerate() {
        let result = messages
            .iter()
            .find(|m| m.get("id").and_then(Json::integer::<usize>) == Some(i + 2))
            .unwrap()
            .get("result")
            .unwrap();
        let text = result.encode();
        assert_ne!(text, "null", "{method} {marker}: {text}");
        if *method == "hover" {
            assert!(text.contains("[u8; 2]"), "{text}");
        }
        if *method == "definition" {
            assert!(text.contains("range"), "{text}");
            if marker.starts_with("lib") {
                assert!(text.contains("lib.rc"), "{text}");
            }
        }
        if *method == "completion" {
            let name = if marker.contains("Self") || marker.contains("Aes") {
                "SBOX"
            } else {
                "K"
            };
            assert!(
                result
                    .array()
                    .unwrap()
                    .iter()
                    .any(|x| x.get("label").and_then(Json::str) == Some(name)),
                "{text}"
            );
        }
    }
}
