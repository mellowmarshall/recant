#![doc = "Qualified module and alias requests through the language server protocol."]

use recant_syntax::render::string;
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn aliases_and_module_members_resolve_over_stdio() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027/qualified_aliases.rc")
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
    for (id, method, marker) in [
        (2, "definition", "type Word = a::Word"),
        (3, "hover", "x: Word"),
        (4, "completion", "cant a::"),
        (5, "signatureHelp", "cant a::step("),
        (6, "definition", "b::Mode::Idle"),
        (7, "completion", "b::Mode::"),
        (8, "hover", "cant b::step"),
    ] {
        let end = source.find(marker).unwrap() + marker.len();
        let position = if matches!(method, "hover" | "definition") {
            end - 1
        } else {
            end
        };
        let prefix = &source[..position];
        let line = prefix.bytes().filter(|b| *b == b'\n').count();
        let character = prefix.rsplit('\n').next().unwrap().encode_utf16().count();
        send(format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"textDocument/{method}","params":{{"textDocument":{{"uri":{}}},"position":{{"line":{line},"character":{character}}}}}}}"#,
            string(&uri)
        ));
    }
    send(format!(
        r#"{{"jsonrpc":"2.0","id":9,"method":"textDocument/documentSymbol","params":{{"textDocument":{{"uri":{}}}}}}}"#,
        string(&uri)
    ));
    send(r#"{"jsonrpc":"2.0","id":10,"method":"shutdown"}"#.into());
    send(r#"{"jsonrpc":"2.0","method":"exit"}"#.into());
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let output = String::from_utf8(output.stdout).unwrap();
    for id in 2..=9 {
        assert!(
            !output.contains(&format!(r#""id":{id},"result":null"#)),
            "{output}"
        );
    }
    for want in [
        "alias_a.rc",
        "alias_b.rc",
        "type alias",
        "type Word = u32",
        "fn step(x: &mut Word)",
        r#""label":"Idle""#,
        r#""label":"step""#,
        r#""name":"AliasEnum""#,
        r#""diagnostics":[]"#,
    ] {
        assert!(output.contains(want), "missing {want}: {output}");
    }
}
