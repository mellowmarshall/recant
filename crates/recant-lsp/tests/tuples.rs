#![doc = "Tuple language services over the real LSP stdio protocol."]

use recant_syntax::render::string;
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn tuples_hover_completion_highlight_and_tokens() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027/tuples.rc")
        .canonicalize()
        .unwrap();
    let source = std::fs::read_to_string(&path).unwrap();
    let uri = format!("file://{}", path.display());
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
        string(&uri),
        string(&source)
    ));
    let mut checks = Vec::new();
    let mut id = 2;
    for prefix in ["p.", "nested.0.", "node.pos.", "pairs[index].", "temp."] {
        let end = source.find(prefix).unwrap() + prefix.len();
        for method in ["completion", "hover", "documentHighlight"] {
            let at = if method == "completion" { end } else { end + 1 };
            let before = &source[..at];
            let line = before.bytes().filter(|b| *b == b'\n').count();
            let character = before.rsplit('\n').next().unwrap().encode_utf16().count();
            send(format!(
                r#"{{"jsonrpc":"2.0","id":{id},"method":"textDocument/{method}","params":{{"textDocument":{{"uri":{}}},"position":{{"line":{line},"character":{character}}}}}}}"#,
                string(&uri)
            ));
            checks.push((id, method, prefix));
            id += 1;
        }
    }
    send(format!(
        r#"{{"jsonrpc":"2.0","id":{id},"method":"textDocument/semanticTokens/full","params":{{"textDocument":{{"uri":{}}}}}}}"#,
        string(&uri)
    ));
    let semantic_id = id;
    id += 1;
    send(format!(
        r#"{{"jsonrpc":"2.0","id":{id},"method":"shutdown"}}"#
    ));
    send(r#"{"jsonrpc":"2.0","method":"exit"}"#.into());
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let output = String::from_utf8(output.stdout).unwrap();
    assert!(output.contains(r#""diagnostics":[]"#), "{output}");
    let response = |id| {
        output
            .split("Content-Length:")
            .find(|r| r.contains(&format!(r#""id":{id},"#)))
            .unwrap()
    };
    for (id, method, prefix) in checks {
        let result = response(id);
        assert!(
            !result.contains(r#""result":null"#),
            "{method} {prefix}: {result}"
        );
        match method {
            "completion" => {
                assert!(result.contains(r#""label":"0""#), "{prefix}: {result}");
                assert!(result.contains(r#""label":"1""#), "{prefix}: {result}");
            }
            "hover" => assert!(result.contains("field"), "{prefix}: {result}"),
            "documentHighlight" => assert!(result.contains(r#""kind":3"#), "{prefix}: {result}"),
            _ => unreachable!(),
        }
    }
    let data = response(semantic_id)
        .split_once(r#""data":["#)
        .unwrap()
        .1
        .split(']')
        .next()
        .unwrap();
    let data: Vec<usize> = data.split(',').map(|s| s.parse().unwrap()).collect();
    let (mut line, mut character) = (0, 0);
    let mut positions = Vec::new();
    for token in data.as_chunks::<5>().0 {
        if token[0] > 0 {
            character = 0;
        }
        line += token[0];
        character += token[1];
        if token[3] == 8 {
            positions.push((line, character));
        }
    }
    for prefix in ["p.", "nested.0.", "node.pos.", "pairs[index]."] {
        let at = source.find(prefix).unwrap() + prefix.len();
        let line = source[..at].bytes().filter(|b| *b == b'\n').count();
        let character = source[..at]
            .rsplit('\n')
            .next()
            .unwrap()
            .encode_utf16()
            .count();
        assert!(
            positions.contains(&(line, character)),
            "missing tuple property token: {prefix}"
        );
    }
}
