#![doc = "Edition 2027 language server requests over stdio."]

use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn stdio_exposes_modern_symbols_and_reports_the_original_mutation_span() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-lsp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    for message in [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
        r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///modern.rc","languageId":"recant","version":1,"text":"edition \"2027\";\ninput: u32\noutput: u32\nfn add(a: &u32, b: &mut u32) { b += a }\nfn main() {\n  cant add(&input, &mut output)\n  recant add(&input, &mut output)\n  for i in 0..2 {}\n}"}}}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"textDocument/signatureHelp","params":{"textDocument":{"uri":"file:///modern.rc"},"position":{"line":5,"character":22}}}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"textDocument/definition","params":{"textDocument":{"uri":"file:///modern.rc"},"position":{"line":6,"character":10}}}"#,
        r#"{"jsonrpc":"2.0","id":4,"method":"textDocument/documentSymbol","params":{"textDocument":{"uri":"file:///modern.rc"}}}"#,
        r#"{"jsonrpc":"2.0","id":5,"method":"textDocument/completion","params":{"textDocument":{"uri":"file:///modern.rc"},"position":{"line":5,"character":8}}}"#,
        r#"{"jsonrpc":"2.0","id":6,"method":"textDocument/hover","params":{"textDocument":{"uri":"file:///modern.rc"},"position":{"line":3,"character":1}}}"#,
        r#"{"jsonrpc":"2.0","id":7,"method":"textDocument/hover","params":{"textDocument":{"uri":"file:///modern.rc"},"position":{"line":5,"character":3}}}"#,
        r#"{"jsonrpc":"2.0","id":8,"method":"textDocument/hover","params":{"textDocument":{"uri":"file:///modern.rc"},"position":{"line":6,"character":3}}}"#,
        r#"{"jsonrpc":"2.0","id":9,"method":"textDocument/hover","params":{"textDocument":{"uri":"file:///modern.rc"},"position":{"line":7,"character":8}}}"#,
        r#"{"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":"file:///modern.rc","version":2},"contentChanges":[{"text":"edition \"2027\"\ninput: u32\noutput: u32\nfn add(a: &u32, b: &mut u32) { a += b }\nfn main() { cant add(&input, &mut output) }"}]}}"#,
        r#"{"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":"file:///modern.rc","version":3},"contentChanges":[{"text":"edition \"2027\"\ninput: u32\noutput: u32\nfn add(a: &u32, b: &mut u32) { b += a }\nfn main() {\n  cant add(&input, &mut out"}]}}"#,
        r#"{"jsonrpc":"2.0","id":10,"method":"textDocument/signatureHelp","params":{"textDocument":{"uri":"file:///modern.rc"},"position":{"line":5,"character":26}}}"#,
        r#"{"jsonrpc":"2.0","id":11,"method":"shutdown"}"#,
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
        r#""label":"fn add(a: &u32, b: &mut u32)""#,
        r#""activeParameter":1"#,
        r#""character":3,"line":3"#,
        r#""name":"main""#,
        r#""label":"add""#,
        "**fn**",
        "**cant**",
        "**recant**",
        "**in**",
        r#""code":"R-CHG-009""#,
        r#""start":{"character":31,"line":3}"#,
    ] {
        assert!(replies.contains(want), "{want}: {replies}");
    }
    assert_eq!(
        replies
            .matches(r#""label":"fn add(a: &u32, b: &mut u32)""#)
            .count(),
        2,
        "{replies}"
    );
}

#[test]
fn shadowed_cant_and_recant_callees_resolve_to_procedures() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-lsp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let doc = r#"edition \"2027\"\nfn add(a: &u32, b: &mut u32) { b += a }\nfn shadow_test(add: &u32, dst: &mut u32) {\n  cant add(&add, &mut dst)\n  recant add(&add, &mut dst)\n}\nfn main() {}"#;
    let open = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file:///shadow.rc","languageId":"recant","version":1,"text":"{doc}"}}}}}}"#
    );
    for message in [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
        open.as_str(),
        r#"{"jsonrpc":"2.0","id":2,"method":"textDocument/definition","params":{"textDocument":{"uri":"file:///shadow.rc"},"position":{"line":3,"character":8}}}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"textDocument/definition","params":{"textDocument":{"uri":"file:///shadow.rc"},"position":{"line":4,"character":10}}}"#,
        r#"{"jsonrpc":"2.0","id":4,"method":"textDocument/hover","params":{"textDocument":{"uri":"file:///shadow.rc"},"position":{"line":3,"character":8}}}"#,
        r#"{"jsonrpc":"2.0","id":5,"method":"textDocument/signatureHelp","params":{"textDocument":{"uri":"file:///shadow.rc"},"position":{"line":3,"character":18}}}"#,
        r#"{"jsonrpc":"2.0","id":6,"method":"textDocument/signatureHelp","params":{"textDocument":{"uri":"file:///shadow.rc"},"position":{"line":4,"character":20}}}"#,
        r#"{"jsonrpc":"2.0","id":7,"method":"shutdown"}"#,
        r#"{"jsonrpc":"2.0","method":"exit"}"#,
    ] {
        write!(input, "Content-Length: {}\r\n\r\n{message}", message.len()).unwrap();
    }
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let replies = String::from_utf8(output.stdout).unwrap();
    assert!(replies.contains(r#""diagnostics":[]"#), "{replies}");
    assert_eq!(
        replies
            .matches(r#""start":{"character":3,"line":1}"#)
            .count(),
        2,
        "cant/recant definitions must target fn add: {replies}"
    );
    assert!(
        replies.contains("procedure") && replies.contains("fn add(a: &u32, b: &mut u32)"),
        "{replies}"
    );
    assert_eq!(
        replies
            .matches(r#""label":"fn add(a: &u32, b: &mut u32)""#)
            .count(),
        2,
        "cant/recant signatureHelp must resolve fn add: {replies}"
    );
}
