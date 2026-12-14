//! The binary: its human and `--json` renderings of a real example with
//! mistakes, and of a clean example, and its exit codes.

use crate::json;

use json::Value;
use recant_syntax::parse_checked;
use recant_syntax::render::json_all;
use std::path::PathBuf;
use std::process::Command;

fn examples_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/examples")
}

/// sum_loop.rc with two mistakes, written to a file of its own.
fn broken() -> (PathBuf, String) {
    let src = std::fs::read_to_string(examples_dir().join("sum_loop.rc"))
        .expect("example")
        .replacen("  x1 += x0", "  x1 += += x0", 1)
        .replacen("    call add", "    call", 1);
    let path = std::env::temp_dir().join(format!("recant-syntax-cli-{}.rc", std::process::id()));
    std::fs::write(&path, &src).expect("temporary file");
    (path, src)
}

fn run(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_recant-syntax"))
        .args(args)
        .output()
        .expect("the binary runs");
    let text = |b: Vec<u8>| String::from_utf8(b).expect("UTF-8");
    (
        out.status.code().unwrap_or(-1),
        text(out.stdout),
        text(out.stderr),
    )
}

#[test]
fn json_lines_per_file() {
    let (path, src) = broken();
    let clean = examples_dir().join("call_swap.rc");
    let (p, c) = (path.display().to_string(), clean.display().to_string());
    let (code, out, err) = run(&["--json", &p, &c]);
    assert_eq!(code, 1, "{err}");
    assert!(err.is_empty(), "{err}");
    let ds = parse_checked(&src).expect_err("two mistakes");
    assert_eq!(ds.len(), 2);
    json::assert_json(&ds, &src);
    let want = [
        (p.clone(), json::parse(&json_all(&ds, &src)).expect("JSON")),
        (c.clone(), Value::Arr(Vec::new())),
    ];
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 2, "{out}");
    for (line, (file, diagnostics)) in lines.iter().zip(want) {
        let Ok(Value::Obj(o)) = json::parse(line) else {
            panic!("not a JSON object: {line}");
        };
        assert_eq!(o.get("file"), Some(&Value::Str(file)));
        assert_eq!(o.get("diagnostics"), Some(&diagnostics));
        assert_eq!(o.len(), 2);
    }
    let (code, out, err) = run(&[&p]);
    assert_eq!((code, out.as_str()), (1, ""));
    assert_eq!(
        err,
        format!(
            "{p}:22:9: R-SYN-001 syntax: expected \"!\", \"(\", \"-\", \"declassify\", \"len\", \"m\", \"old\", \"sdiv64\", \"smulhi64\", \"srem64\", \"udiv64\", \"umulhi64\", \"urem64\", \"~\", byte string literal, character literal, identifier or number, found `+=`\n\
             {p}:28:3: R-SYN-001 syntax: expected identifier, found `loop`\n"
        )
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn clean_files_and_usage() {
    let clean = examples_dir().join("call_swap.rc").display().to_string();
    assert_eq!(run(&[&clean]), (0, String::new(), String::new()));
    let (code, out, _) = run(&["--json", &clean]);
    assert_eq!(code, 0);
    assert!(out.ends_with(",\"diagnostics\":[]}\n"), "{out}");
    assert_eq!(run(&["--nope", &clean]).0, 2);
    assert_eq!(run(&[]).0, 2);
}
