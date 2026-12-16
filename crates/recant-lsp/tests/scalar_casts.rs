#![doc = "Scalar casts through the language server protocol."]
#[path = "../src/json.rs"]
#[allow(dead_code)]
mod json;

use json::Json;
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn scalar_cast_alias_navigation_and_semantic_tokens() {
    let source =
        "edition \"2027\";\ntype Byte = u8;\nx: u32;\nfn main() { x ^= (255 as Byte) as u32 }\n";
    let uri = "file:///scalar-casts.rc";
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
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","languageId":"recant","version":1,"text":{}}}}}}}"#,
        recant_syntax::render::string(source)
    ));
    for (id, method, marker, extra) in [
        (1, "definition", "Byte)", ""),
        (2, "hover", "Byte)", ""),
        (
            3,
            "references",
            "Byte)",
            ",\"context\":{\"includeDeclaration\":true}",
        ),
        (4, "rename", "Byte)", ",\"newName\":\"Octet\""),
        (5, "hover", "as Byte", ""),
    ] {
        let offset = source.find(marker).unwrap();
        let line = source[..offset].bytes().filter(|&b| b == b'\n').count();
        let character = source[..offset].rsplit('\n').next().unwrap().len();
        send(format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"textDocument/{method}","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":{line},"character":{character}}}{extra}}}}}"#
        ));
    }
    send(format!(
        r#"{{"jsonrpc":"2.0","id":6,"method":"textDocument/semanticTokens/full","params":{{"textDocument":{{"uri":"{uri}"}}}}}}"#
    ));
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
    assert!(result(1).encode().contains("\"line\":1"));
    assert!(result(2).encode().contains("type Byte = u8"));
    assert_eq!(result(3).array().unwrap().len(), 2);
    assert_eq!(
        result(4).encode().matches("\"newText\":\"Octet\"").count(),
        2
    );
    assert!(result(5).encode().contains("Converts a scalar value"));
    let data = result(6).get("data").unwrap().array().unwrap();
    let (mut line, mut col) = (0, 0);
    let mut found = Vec::new();
    for token in data.as_chunks::<5>().0 {
        let delta = token[0].integer::<usize>().unwrap();
        line += delta;
        col = if delta > 0 { 0 } else { col } + token[1].integer::<usize>().unwrap();
        let len = token[2].integer::<usize>().unwrap();
        if line == 3 {
            let text = &source.lines().nth(line).unwrap()[col..col + len];
            if matches!(text, "as" | "Byte" | "u32") {
                found.push((text, token[3].integer::<usize>().unwrap()));
            }
        }
    }
    assert_eq!(found, [("as", 0), ("Byte", 1), ("as", 0), ("u32", 1)]);
}

#[test]
fn deep_cast_chains_get_symbols_and_diagnostics() {
    let chain = (0..24).fold("x".to_string(), |e, _| format!("(({e} as i8) as i16)"));
    let modern = |tail: &str| {
        format!("edition \"2027\"\nx: u32\no: u32\nfn main() {{\n  o ^= {chain} as u32{tail}\n}}\n")
    };
    let legacy = format!(
        "x o\n\nprocedure main\n  o ^= {}x{}\n",
        "(".repeat(48),
        ")".repeat(47)
    );
    let docs = [
        ("file:///deep-casts/valid.rc", modern(""), "main", None),
        (
            "file:///deep-casts/broken.rc",
            modern(" +"),
            "main",
            Some(5),
        ),
        ("file:///deep-casts/legacy.rc", legacy, "o", Some(3)),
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
    for (id, (uri, text, _, _)) in docs.iter().enumerate() {
        send(format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","languageId":"recant","version":1,"text":{}}}}}}}"#,
            recant_syntax::render::string(text)
        ));
        send(format!(
            r#"{{"jsonrpc":"2.0","id":{},"method":"textDocument/documentSymbol","params":{{"textDocument":{{"uri":"{uri}"}}}}}}"#,
            id + 1
        ));
    }
    send(r#"{"jsonrpc":"2.0","id":99,"method":"shutdown"}"#.into());
    send(r#"{"jsonrpc":"2.0","method":"exit"}"#.into());
    drop(input);
    let deadline = Instant::now() + Duration::from_secs(15);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("recant-lsp did not end in 15 s");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut output = String::new();
    let mut stdout = child.stdout.take().unwrap();
    stdout.read_to_string(&mut output).unwrap();
    let messages: Vec<_> = output
        .split("Content-Length: ")
        .filter_map(|f| f.split_once("\r\n\r\n"))
        .map(|(_, body)| json::parse(body.as_bytes()).unwrap())
        .collect();
    for (id, (uri, _, symbol, line)) in docs.iter().enumerate() {
        let reply = messages
            .iter()
            .find(|m| m.get("id").and_then(Json::integer) == Some(id + 1))
            .unwrap();
        let symbols = reply.get("result").unwrap().encode();
        assert!(symbols.contains(&format!("\"{symbol}\"")), "{symbols}");
        let published = messages
            .iter()
            .filter_map(|m| m.get("params"))
            .rfind(|p| p.get("uri").and_then(Json::str) == Some(*uri))
            .unwrap();
        let found = published.get("diagnostics").unwrap().encode();
        match line {
            None => assert_eq!(found, "[]"),
            Some(line) => {
                assert_eq!(found.matches("\"message\"").count(), 1, "{found}");
                assert!(found.contains("R-SYN-001"), "{found}");
                assert!(found.contains(&format!("\"line\":{line}")), "{found}");
            }
        }
    }
}
