#![doc = "Const generic type requests through the language server transport."]
#[path = "../src/json.rs"]
mod json;
use json::Json;
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn const_generic_types_editor_requests() {
    let src = "edition \"2027\"\nstruct Ring<const N: u32> { x: u32, buf: [u32; N] }\nenum Choice<const N: u32> { Empty }\ntype Ring4 = Ring<4>\nr: Ring4\nv: u32\nimpl<const N: u32> Ring<N> { fn write_xor(&mut self, value: &u32) { self.x ^= value } }\nfn main() { cant r.write_xor(&v); recant r.write_xor(&v); cant Ring4::write_xor(&mut r, &v); cant Ring::<4>::write_xor(&mut r, &v) }\n";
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
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file:///generic-types.rc","languageId":"recant","version":1,"text":{}}}}}}}"#,
        recant_syntax::render::string(src)
    ));
    for (id, method, marker) in [
        (2, "completion", "cant r."),
        (3, "hover", "r.write"),
        (4, "definition", "r.write"),
        (5, "signatureHelp", "r.write_xor("),
        (6, "completion", "cant Ring4::"),
        (7, "hover", "u32; N"),
        (8, "definition", "u32; N"),
        (9, "hover", "type Ring4 = Ri"),
        (14, "completion", "cant Ring::<4>::"),
        (15, "definition", "Ring::<4>::write"),
        (16, "signatureHelp", "Ring::<4>::write_xor("),
    ] {
        request(&mut send, src, id, method, marker);
    }
    send(r#"{"jsonrpc":"2.0","id":10,"method":"textDocument/documentSymbol","params":{"textDocument":{"uri":"file:///generic-types.rc"}}}"#.into());
    for (version, tail, id) in [
        (2, "fn main() { local tmp: Ring<4> { cant tmp.", 11),
        (
            3,
            "fn main() { with { let tmp: Ring<4> } do { cant tmp.",
            12,
        ),
        (
            4,
            "impl<const N: u32> Ring<N> { fn partial(&mut self) { cant self.",
            13,
        ),
    ] {
        let prefix = if id == 13 {
            src.split("impl<const").next().unwrap()
        } else {
            src.split("fn main").next().unwrap()
        };
        let changed = format!("{prefix}\n{tail}");
        send(format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didChange","params":{{"textDocument":{{"uri":"file:///generic-types.rc","version":{version}}},"contentChanges":[{{"text":{}}}]}}}}"#,
            recant_syntax::render::string(&changed)
        ));
        request(
            &mut send,
            &changed,
            id,
            "completion",
            if id == 13 { "cant self." } else { "cant tmp." },
        );
    }
    send(r#"{"jsonrpc":"2.0","id":20,"method":"shutdown"}"#.into());
    send(r#"{"jsonrpc":"2.0","method":"exit"}"#.into());
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let output = String::from_utf8(output.stdout).unwrap();
    let messages: Vec<_> = output
        .split("Content-Length: ")
        .filter_map(|f| f.split_once("\r\n\r\n"))
        .map(|(_, b)| json::parse(b.as_bytes()).unwrap())
        .collect();
    let result = |id| {
        messages
            .iter()
            .find(|m| m.get("id").and_then(Json::integer) == Some(id))
            .unwrap()
            .get("result")
            .unwrap()
    };
    for id in [2, 11, 12, 13] {
        assert!(
            result(id).encode().contains("\"label\":\"x\""),
            "{id}: {}",
            result(id).encode()
        );
    }
    assert!(result(2).encode().contains("write_xor"));
    let sig = &result(5).get("signatures").unwrap().array().unwrap()[0];
    assert_eq!(sig.get("parameters").unwrap().array().unwrap().len(), 1);
    assert!(
        sig.get("label")
            .unwrap()
            .str()
            .unwrap()
            .contains("write_xor")
    );
    for id in [3, 5, 6, 11, 12, 14, 16] {
        assert!(
            result(id).encode().contains("write_xor"),
            "{id}: {}",
            result(id).encode()
        );
    }
    for id in [4, 8, 15] {
        assert_ne!(result(id).encode(), "null", "request {id}");
    }
    assert!(result(7).encode().contains("const N"));
    assert!(result(9).encode().contains("Ring"));
    let symbols = result(10).encode();
    for name in ["Ring", "Choice", "impl Ring"] {
        assert!(symbols.contains(name), "{symbols}");
    }
}

fn request(send: &mut impl FnMut(String), src: &str, id: u32, method: &str, marker: &str) {
    let end = src.find(marker).unwrap() + marker.len() - usize::from(id == 7 || id == 8);
    let prefix = &src[..end];
    let line = prefix.bytes().filter(|b| *b == b'\n').count();
    let character = prefix.rsplit('\n').next().unwrap().encode_utf16().count();
    send(format!(
        r#"{{"jsonrpc":"2.0","id":{id},"method":"textDocument/{method}","params":{{"textDocument":{{"uri":"file:///generic-types.rc"}},"position":{{"line":{line},"character":{character}}}}}}}"#
    ));
}
