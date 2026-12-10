#![doc = "Command-line flag coverage for the `recant-lsp` executable."]
#[allow(dead_code)]
#[path = "../src/json.rs"]
mod json;

use std::io::Write;
use std::process::{Child, Command, Output, Stdio};

fn start(args: &[&str]) -> Child {
    Command::new(env!("CARGO_BIN_EXE_recant-lsp"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

#[doc = "Runs the binary while its stdin pipe stays open, so a read of stdin cannot end."]
fn run_with_open_stdin(args: &[&str]) -> (Output, String, String) {
    let mut child = start(args);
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
    let mut child = start(&["--stdio"]);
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
