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
fn multi_dim_stdio_hover_definition_completion() {
    let src = "edition \"2027\"\nconst M: [[u32; 2]; 2] = [[1, 2]; 2]\nstruct Frame { grid: [[u32; 2]; 2] }\nmat: [[u32; 2]; 2]\nf: Frame\nout: u32\nfn read(a: &[[u32; 2]; 2]) { out ^= a[0][1] }\nfn main() { local tmp: [[u32; 2]; 2] { out ^= tmp[0][1] } delocal tmp; out ^= mat[0][1]; out ^= f.grid[0][1]; out ^= M[0][1] }\n";
    for (marker, name) in [
        ("out ^= a", "a"),
        ("out ^= tmp", "tmp"),
        ("out ^= mat", "mat"),
        ("f.grid", "grid"),
        ("out ^= M", "M"),
    ] {
        let messages = requests(
            src,
            &[
                ("hover", marker),
                ("definition", marker),
                ("completion", marker),
            ],
        );
        for (i, method) in ["hover", "definition", "completion"].iter().enumerate() {
            let result = messages
                .iter()
                .find(|m| m.get("id").and_then(Json::integer::<usize>) == Some(i + 2))
                .unwrap()
                .get("result")
                .unwrap();
            let text = result.encode();
            assert_ne!(text, "null", "{method} {marker}: {text}");
            if *method == "hover" {
                assert!(text.contains("[[u32; 2]; 2]"), "{marker}: {text}");
            }
            if *method == "definition" {
                assert!(text.contains("range"), "{text}");
            }
            if *method == "completion" {
                assert!(
                    result
                        .array()
                        .unwrap()
                        .iter()
                        .any(|item| item.get("label").and_then(Json::str) == Some(name)),
                    "{marker}: {text}"
                );
            }
        }
    }
}
