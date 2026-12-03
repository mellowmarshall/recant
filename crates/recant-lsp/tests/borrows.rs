#![doc = "Shared borrow language server requests over stdio."]

use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn stdio_reports_signatures_definitions_and_charge_diagnostics() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-lsp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    for message in [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
        r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///borrows.rc","languageId":"recant","version":1,"text":"u32 x\nu32 out\nprocedure read(&u32 a, &mut u32 b)\n b += a\nprocedure main call read(&x, &mut out)"}}}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"textDocument/signatureHelp","params":{"textDocument":{"uri":"file:///borrows.rc"},"position":{"line":4,"character":28}}}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"textDocument/hover","params":{"textDocument":{"uri":"file:///borrows.rc"},"position":{"line":3,"character":6}}}"#,
        r#"{"jsonrpc":"2.0","id":4,"method":"textDocument/definition","params":{"textDocument":{"uri":"file:///borrows.rc"},"position":{"line":4,"character":26}}}"#,
        r#"{"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":"file:///borrows.rc","version":2},"contentChanges":[{"text":"u32 x\nu32 out\nprocedure read(&u32 a, &mut u32 b) b += a\nprocedure main park x; call read(&x, &mut out); wake x"}]}}"#,
        r#"{"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":"file:///borrows.rc","version":3},"contentChanges":[{"text":"u32 x\nu32 out\nprocedure read(&u32 a, &mut u32 b) a += b\nprocedure main call read(&x, &mut out)"}]}}"#,
        r#"{"jsonrpc":"2.0","id":5,"method":"shutdown"}"#,
        r#"{"jsonrpc":"2.0","method":"exit"}"#,
    ] {
        write!(input, "Content-Length: {}\r\n\r\n{message}", message.len()).unwrap();
    }
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let replies = String::from_utf8(output.stdout).unwrap();
    for want in [
        r#""diagnostics":[]"#,
        r#""label":"procedure read(&u32 a, &mut u32 b)""#,
        r#""activeParameter":1"#,
        r#""label":"&mut u32 b""#,
        "&u32 a",
        r#""character":4,"line":0"#,
        "R-CHG-001",
        "R-CHG-009",
    ] {
        assert!(replies.contains(want), "{want}: {replies}");
    }
}
