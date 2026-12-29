#![doc = "End-to-end tests using the compiled CLI and Python v1 stores."]

mod durability;
mod gates;
mod ingest;
mod parity;
mod recovery;

use rusqlite::Connection;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use tempfile::tempdir;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn lab(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_recant-lab"));
    command
        .arg("--root")
        .arg(root)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

fn python() -> Command {
    let mut command = Command::new("python3");
    command.arg("-B").current_dir(repo());
    command
}

fn original(root: &Path) -> Command {
    let mut cmd = python();
    cmd.arg("scripts/lab/recant_lab.py").arg("--root").arg(root);
    cmd
}

fn checked(output: Output, code: i32) -> String {
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn json_output(cmd: &mut Command) -> Value {
    let s = checked(cmd.output().unwrap(), 0);
    serde_json::from_str(&s).unwrap_or_else(|e| panic!("{e}: {s}"))
}

fn run(root: &Path, args: &[&str]) -> Value {
    json_output(lab(root).args(args))
}

fn rejects(root: &Path, args: &[&str]) -> String {
    let out = lab(root).args(args).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(out.stdout.is_empty());
    String::from_utf8(out.stderr).unwrap()
}

fn gate(root: &Path, params: &Value, blocked: bool) {
    let output = lab(root)
        .args(["check-retry", "--strict", "--params", &params.to_string()])
        .output()
        .unwrap();
    let s = checked(output, if blocked { 2 } else { 0 });
    assert!(s.contains(if blocked { "BLOCKED" } else { "CLEAR" }), "{s}");
}

fn db(root: &Path) -> Connection {
    Connection::open(root.join("lab.db")).unwrap()
}

fn write(path: impl AsRef<Path>, data: impl AsRef<[u8]>) {
    let path = path.as_ref();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

fn log(root: &Path, id: &str, verdict: &str, params: &Value) -> Value {
    run(
        root,
        &[
            "log-run",
            "--run-id",
            id,
            "--domain",
            "simulation",
            "--verdict",
            verdict,
            "--params",
            &params.to_string(),
        ],
    )
}

fn offsets(root: &Path) {
    let conn = db(root);
    for table in ["runs", "cards", "edges"] {
        let offset: String = conn
            .query_row(
                "SELECT value FROM store_meta WHERE key=?",
                [format!("{table}_offset")],
                |r| r.get(0),
            )
            .unwrap();
        let size = fs::metadata(root.join(format!("lab_{table}.jsonl")))
            .unwrap()
            .len();
        assert_eq!(offset, size.to_string());
    }
}
