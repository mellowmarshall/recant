#![doc = "Command-line flag coverage for the `recant-lsp` executable."]

use crate::json;
use crate::protocol::spawn_cli;
use std::io::{Read, Write};
use std::process::Output;
use std::time::Duration;

#[doc = "Runs the binary while its stdin pipe stays open, so a read of stdin cannot end."]
fn run_with_open_stdin(args: &[&str]) -> (Output, String, String) {
    let mut child = spawn_cli(args);
    let held_stdin = child.stdin.take().unwrap();
    let out = child.wait_with_output().unwrap();
    drop(held_stdin);
    let stdout = String::from_utf8(out.stdout.clone()).unwrap();
    let stderr = String::from_utf8(out.stderr.clone()).unwrap();
    (out, stdout, stderr)
}

#[test]
fn version_prints_the_name_and_version() {
    let (out, stdout, stderr) = run_with_open_stdin(&["--version"]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        stdout,
        format!("recant-lsp {}\n", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(stderr, "");
}

#[test]
fn help_prints_usage_without_reading_stdin() {
    let (_, long, _) = run_with_open_stdin(&["--help"]);
    for flag in ["-h", "--help"] {
        let (out, stdout, stderr) = run_with_open_stdin(&[flag]);
        assert_eq!(out.status.code(), Some(0), "{flag}");
        assert_eq!(stderr, "", "{flag}");
        assert_eq!(stdout, long, "{flag}");
        for needle in ["usage: recant-lsp", "--stdio", "--version", "-h, --help"] {
            assert!(stdout.contains(needle), "{flag} missing `{needle}`");
        }
    }
}

#[test]
fn stdio_serves_an_initialize_shutdown_exit_handshake() {
    let mut child = spawn_cli(&["--stdio"]);
    let mut input = child.stdin.take().unwrap();
    for message in [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"shutdown"}"#,
        r#"{"jsonrpc":"2.0","method":"exit"}"#,
    ] {
        write!(input, "Content-Length: {}\r\n\r\n{message}", message.len()).unwrap();
    }
    drop(input);
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8(out.stderr).unwrap(), "");
    let stdout = String::from_utf8(out.stdout).unwrap();
    let replies: Vec<json::Json> = stdout
        .split("Content-Length: ")
        .filter_map(|frame| frame.split_once("\r\n\r\n"))
        .map(|(_, body)| json::parse(body.trim().as_bytes()).unwrap())
        .collect();
    let reply = |id: i64| {
        replies
            .iter()
            .find(|r| r.get("id").and_then(json::Json::integer::<i64>) == Some(id))
            .unwrap_or_else(|| panic!("no reply to request {id}: {stdout}"))
    };
    let initialize = reply(1);
    assert!(initialize.get("error").is_none(), "{stdout}");
    let result = initialize.get("result").expect("initialize result");
    assert!(result.get("capabilities").is_some(), "{stdout}");
    assert!(reply(2).get("error").is_none(), "{stdout}");
}

#[test]
fn bad_invocations_fail_with_usage_on_stderr_without_reading_stdin() {
    for (args, problem) in [
        (&["--bogus"][..], "unexpected argument `--bogus`"),
        (&["-x"], "unexpected argument `-x`"),
        (&["--"], "unexpected argument `--`"),
        (&[""], "unexpected argument ``"),
        (&["file.rc"], "unexpected argument `file.rc`"),
        (&["--stdio", "--stdio"], "expected at most one argument"),
        (&["--stdio", "--version"], "expected at most one argument"),
        (&["--stdio", "--help"], "expected at most one argument"),
        (&["--help", "--version"], "expected at most one argument"),
    ] {
        let (out, stdout, stderr) = run_with_open_stdin(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert_eq!(stdout, "", "{args:?}");
        assert!(
            stderr.starts_with(&format!("recant-lsp: {problem}\n")),
            "{args:?}: {stderr}"
        );
        for needle in ["usage: recant-lsp", "--stdio", "--version", "-h, --help"] {
            assert!(stderr.contains(needle), "{args:?} missing `{needle}`");
        }
    }
}

#[test]
fn oversized_content_length_is_rejected_immediately() {
    let mut child = spawn_cli(&[]);
    let mut stdin = child.stdin.take().unwrap();
    stdin
        .write_all(b"Content-Length: 10000000000\r\n\r\nhello")
        .unwrap();
    stdin.flush().unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "recant-lsp stalled on oversized Content-Length"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    drop(stdin);
    assert!(!status.success());
    let mut err = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut err)
        .unwrap();
    assert!(err.contains("Content-Length exceeds limit"), "{err}");
}
