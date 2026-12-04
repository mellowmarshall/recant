#![doc = "Constant expression language server requests over stdio."]

use recant_syntax::render::string;
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn const_exprs_requests_over_stdio() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027/const_exprs.rc")
        .canonicalize()
        .unwrap();
    let source = std::fs::read_to_string(&path)
        .unwrap()
        .replace("(WIDTH >> 1)", "(1 << (K - 1))");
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
    for (id, method, marker) in [
        (2, "signatureHelp", "cant half::<(1 << (K - 1))>("),
        (3, "signatureHelp", "cant half::<N / 2>("),
        (4, "signatureHelp", "cant double("),
        (5, "definition", "0..N"),
        (6, "hover", "0..N"),
        (7, "definition", "[Point; N"),
        (8, "completion", "[Point; N"),
        (9, "completion", "0..N"),
        (10, "hover", "cant stencil"),
        (11, "definition", "cant stencil"),
    ] {
        let end = source.find(marker).unwrap() + marker.len();
        let position = end - usize::from(matches!(method, "hover" | "definition"));
        let prefix = &source[..position];
        let line = prefix.bytes().filter(|b| *b == b'\n').count();
        let character = prefix.rsplit('\n').next().unwrap().encode_utf16().count();
        send(format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"textDocument/{method}","params":{{"textDocument":{{"uri":{}}},"position":{{"line":{line},"character":{character}}}}}}}"#,
            string(&uri)
        ));
    }
    send(format!(
        r#"{{"jsonrpc":"2.0","id":12,"method":"textDocument/documentSymbol","params":{{"textDocument":{{"uri":{}}}}}}}"#,
        string(&uri)
    ));
    send(format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didChange","params":{{"textDocument":{{"uri":{},"version":2}},"contentChanges":[{{"text":{}}}]}}}}"#,
        string(&uri),
        string(&source.replace("N / 2", "N / 0"))
    ));
    send(r#"{"jsonrpc":"2.0","id":13,"method":"shutdown"}"#.into());
    send(r#"{"jsonrpc":"2.0","method":"exit"}"#.into());
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let output = String::from_utf8(output.stdout).unwrap();
    assert!(output.contains(r#""diagnostics":[]"#), "{output}");
    assert!(output.contains("R-WF-017"), "{output}");
    for id in 2..=12 {
        assert!(
            !output.contains(&format!(r#""id":{id},"result":null"#)),
            "{output}"
        );
    }
    for expected in [
        "fn half<const H: u32>",
        "fn double<const N: u32>",
        "const N: u32",
        r#""name":"N""#,
        r#""label":"N""#,
    ] {
        assert!(output.contains(expected), "{expected}: {output}");
    }
}
