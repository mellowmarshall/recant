#![doc = "Real stdio language-server diagnostics for extended arithmetic."]

use std::io::Write as _;
use std::process::{Command, Stdio};

#[test]
fn accepts_extended_ops_in_a_with_setup_and_refuses_unscoped_mutation() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-lsp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    for message in [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{}}}"#,
        r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#,
        r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///extended-arithmetic.rc","languageId":"recant","version":1,"text":"a b out\nprocedure main\n with if a then a -= 1 fi do out ^= (a / b) >>$ b end"}}}"#,
        r#"{"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":"file:///extended-arithmetic.rc","version":2},"contentChanges":[{"text":"a b out\nprocedure main\n if a then a -= 1 fi"}]}}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"shutdown"}"#,
        r#"{"jsonrpc":"2.0","method":"exit"}"#,
    ] {
        write!(input, "Content-Length: {}\r\n\r\n{message}", message.len()).unwrap();
    }
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let replies = String::from_utf8(output.stdout).unwrap();
    let accepted = replies.find(r#""diagnostics":[]"#).unwrap();
    let refused = replies.find("R-WF-026").unwrap();
    assert!(accepted < refused, "{replies}");
}
