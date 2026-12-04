#![doc = "Inherent method language server requests over stdio."]

#[path = "../src/json.rs"]
mod json;

use json::Json;
use recant_syntax::render::string;
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn impl_methods_stdio_features() {
    let src = "edition \"2027\"\nstruct P { x: u32 }\nenum Mode { Idle }\np: P\nmode: Mode\ndelta: u32\ntotal: u32\nimpl P { fn add(&mut self, dx: &u32, out: &mut u32) { self.x += dx; out += dx } fn init(target: &mut P) {} }\nimpl Mode { fn step(&mut self) {} }\nfn main() { cant p.add(&delta, &mut total); cant P::add(&mut p, &delta, &mut total); cant mode.step(); cant Mode::step(&mut mode) }\n";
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
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file:///impl-methods.rc","languageId":"recant","version":1,"text":{}}}}}}}"#,
        string(src)
    ));
    for (id, method, marker) in [
        (2, "hover", "p.ad"),
        (3, "definition", "p.ad"),
        (4, "definition", "P::ad"),
        (5, "completion", "p."),
        (6, "completion", "mode."),
        (7, "signatureHelp", "p.add(&delta,"),
        (8, "signatureHelp", "P::add(&mut p, &delta,"),
        (11, "hover", "fn ad"),
        (12, "hover", "imp"),
        (13, "completion", "P::"),
        (14, "completion", "Mode::"),
        (15, "hover", "cant P::"),
        (16, "definition", "cant P::"),
        (17, "hover", "cant Mod"),
        (18, "definition", "cant Mod"),
        (19, "hover", "cant p."),
    ] {
        let end = match id {
            15 | 16 => src.find(marker).unwrap() + "cant ".len(),
            19 => src.find(marker).unwrap() + "cant ".len(),
            _ => src.find(marker).unwrap() + marker.len(),
        };
        let prefix = &src[..end];
        let line = prefix.bytes().filter(|b| *b == b'\n').count();
        let character = prefix.rsplit('\n').next().unwrap().encode_utf16().count();
        send(format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"textDocument/{method}","params":{{"textDocument":{{"uri":"file:///impl-methods.rc"}},"position":{{"line":{line},"character":{character}}}}}}}"#
        ));
    }
    send(r#"{"jsonrpc":"2.0","id":9,"method":"textDocument/documentSymbol","params":{"textDocument":{"uri":"file:///impl-methods.rc"}}}"#.into());
    send(r#"{"jsonrpc":"2.0","id":10,"method":"shutdown"}"#.into());
    send(r#"{"jsonrpc":"2.0","method":"exit"}"#.into());
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let output = String::from_utf8(output.stdout).unwrap();
    let messages: Vec<_> = output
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
    let hover = result(2)
        .get("contents")
        .unwrap()
        .get("value")
        .unwrap()
        .str()
        .unwrap();
    assert!(
        hover.contains("fn add(&mut self, dx: &u32, out: &mut u32)"),
        "{output}"
    );
    for id in [3, 4] {
        assert_eq!(
            result(id).get("uri").unwrap().str(),
            Some("file:///impl-methods.rc")
        );
        let start = result(id).get("range").unwrap().get("start").unwrap();
        assert_eq!(start.get("line").unwrap().integer(), Some(7));
        assert_eq!(start.get("character").unwrap().integer(), Some(12));
    }
    let labels: Vec<_> = result(5)
        .array()
        .unwrap()
        .iter()
        .map(|x| x.get("label").unwrap().str().unwrap())
        .collect();
    assert!(
        labels.contains(&"add") && labels.contains(&"x") && !labels.contains(&"init"),
        "{output}"
    );
    assert!(
        result(6)
            .array()
            .unwrap()
            .iter()
            .any(|x| x.get("label").unwrap().str() == Some("step")),
        "{output}"
    );
    for (id, count, active) in [(7, 2, 1), (8, 3, 2)] {
        let sig = result(id);
        assert_eq!(
            sig.get("activeParameter").unwrap().integer(),
            Some(active),
            "{output}"
        );
        let first = &sig.get("signatures").unwrap().array().unwrap()[0];
        assert_eq!(
            first.get("parameters").unwrap().array().unwrap().len(),
            count,
            "{output}"
        );
        assert_eq!(
            first.get("label").unwrap().str().unwrap().contains("self"),
            count == 3
        );
    }
    let block = result(9)
        .array()
        .unwrap()
        .iter()
        .find(|s| s.get("name").unwrap().str() == Some("impl P"))
        .unwrap();
    assert_eq!(block.get("children").unwrap().array().unwrap().len(), 2);
    let def_hover = result(11)
        .get("contents")
        .unwrap()
        .get("value")
        .unwrap()
        .str()
        .unwrap();
    assert!(
        def_hover.contains("Worst-case energy events:"),
        "{def_hover}"
    );
    let kw_hover = result(12)
        .get("contents")
        .unwrap()
        .get("value")
        .unwrap()
        .str()
        .unwrap();
    assert!(kw_hover.contains("**impl**"), "{kw_hover}");
    let struct_assoc: Vec<_> = result(13)
        .array()
        .unwrap()
        .iter()
        .map(|x| x.get("label").unwrap().str().unwrap())
        .collect();
    assert!(
        struct_assoc.contains(&"add") && struct_assoc.contains(&"init"),
        "{struct_assoc:?}"
    );
    let enum_assoc: Vec<_> = result(14)
        .array()
        .unwrap()
        .iter()
        .map(|x| x.get("label").unwrap().str().unwrap())
        .collect();
    assert!(
        enum_assoc.contains(&"Idle") && enum_assoc.contains(&"step"),
        "{enum_assoc:?}"
    );
    let p_hover = result(15)
        .get("contents")
        .unwrap()
        .get("value")
        .unwrap()
        .str()
        .unwrap();
    assert!(p_hover.contains("struct P"), "{p_hover}");
    assert_eq!(
        result(16)
            .get("range")
            .unwrap()
            .get("start")
            .unwrap()
            .get("line")
            .unwrap()
            .integer(),
        Some(1)
    );
    let mode_hover = result(17)
        .get("contents")
        .unwrap()
        .get("value")
        .unwrap()
        .str()
        .unwrap();
    assert!(mode_hover.contains("enum Mode"), "{mode_hover}");
    assert_eq!(
        result(18)
            .get("range")
            .unwrap()
            .get("start")
            .unwrap()
            .get("line")
            .unwrap()
            .integer(),
        Some(2)
    );
    let recv_hover = result(19)
        .get("contents")
        .unwrap()
        .get("value")
        .unwrap()
        .str()
        .unwrap();
    assert!(recv_hover.contains("p: P"), "{recv_hover}");
}

#[test]
fn impl_methods_partial_block_self_completion() {
    for src in [
        "edition \"2027\"\nstruct Point { x: u32 }\nimpl Point {\n    fn bump(&mut self) { self.x += 1 }\n    fn work(&mut self) { cant self. }\n}\n",
        "edition \"2027\"\nstruct Point { x: u32 }\nimpl Point {\n    fn bump(&mut self) { self.x += 1 }\n    fn work(&mut self) { cant self.",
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
            r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file:///partial-impl.rc","languageId":"recant","version":1,"text":{}}}}}}}"#,
            string(src)
        ));
        let end = src.find("cant self.").unwrap() + "cant self.".len();
        let prefix = &src[..end];
        let line = prefix.bytes().filter(|b| *b == b'\n').count();
        let character = prefix.rsplit('\n').next().unwrap().encode_utf16().count();
        send(format!(
            r#"{{"jsonrpc":"2.0","id":2,"method":"textDocument/completion","params":{{"textDocument":{{"uri":"file:///partial-impl.rc"}},"position":{{"line":{line},"character":{character}}}}}}}"#
        ));
        send(r#"{"jsonrpc":"2.0","id":3,"method":"shutdown"}"#.into());
        send(r#"{"jsonrpc":"2.0","method":"exit"}"#.into());
        drop(input);
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        let output = String::from_utf8(output.stdout).unwrap();
        let messages: Vec<_> = output
            .split("Content-Length: ")
            .filter_map(|frame| frame.split_once("\r\n\r\n"))
            .map(|(_, body)| json::parse(body.as_bytes()).unwrap())
            .collect();
        let labels: Vec<_> = messages
            .iter()
            .find(|m| m.get("id").and_then(Json::integer) == Some(2))
            .unwrap()
            .get("result")
            .unwrap()
            .array()
            .unwrap()
            .iter()
            .map(|x| x.get("label").unwrap().str().unwrap())
            .collect();
        assert!(
            labels.contains(&"x") && labels.contains(&"bump"),
            "{src}: {labels:?}"
        );
    }
}

#[test]
fn impl_keyword_hover_not_shadowed_by_impl_variable() {
    let src = "edition \"2027\"\nimpl: u32\nstruct P { x: u32 }\nimpl P { fn bump(&mut self) { self.x += 1 } }\nfn main() { impl += 1 }\n";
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
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file:///impl-shadow.rc","languageId":"recant","version":1,"text":{}}}}}}}"#,
        string(src)
    ));
    let at = src.find("impl P").unwrap() + 1;
    let prefix = &src[..at];
    let line = prefix.bytes().filter(|b| *b == b'\n').count();
    let character = prefix.rsplit('\n').next().unwrap().encode_utf16().count();
    send(format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{{"textDocument":{{"uri":"file:///impl-shadow.rc"}},"position":{{"line":{line},"character":{character}}}}}}}"#
    ));
    send(r#"{"jsonrpc":"2.0","id":3,"method":"shutdown"}"#.into());
    send(r#"{"jsonrpc":"2.0","method":"exit"}"#.into());
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let output = String::from_utf8(output.stdout).unwrap();
    let messages: Vec<_> = output
        .split("Content-Length: ")
        .filter_map(|frame| frame.split_once("\r\n\r\n"))
        .map(|(_, body)| json::parse(body.as_bytes()).unwrap())
        .collect();
    let value = messages
        .iter()
        .find(|m| m.get("id").and_then(Json::integer) == Some(2))
        .unwrap()
        .get("result")
        .unwrap()
        .get("contents")
        .unwrap()
        .get("value")
        .unwrap()
        .str()
        .unwrap();
    assert!(value.contains("**impl**"), "{value}");
}
