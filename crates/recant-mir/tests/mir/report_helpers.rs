use recant_mir::ir::Module;
use recant_mir::lower;
use std::io::Write as _;
use std::process::{Command, Stdio};

pub fn lowered(src: &str) -> Module {
    lower::lower(&recant_syntax::parse(src).expect("parses")).expect("lowers")
}

pub fn assert_strict_rfc8259(json: &str, py_assertions: &str) {
    const PRELUDE: &str = r#"
import json, sys
def bad_const(c):
    raise ValueError('non-RFC8259 constant: ' + c)
def no_dup_keys(pairs):
    keys = [k for k, _ in pairs]
    if len(keys) != len(set(keys)):
        raise ValueError('duplicate JSON object key')
    return dict(pairs)
doc = json.loads(sys.stdin.read(), parse_constant=bad_const, object_pairs_hook=no_dup_keys)
"#;
    let script = format!("{PRELUDE}\n{py_assertions}\n");
    let mut child = Command::new("python3")
        .args(["-I", "-c", &script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("python3 runs");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(json.as_bytes())
        .expect("write json");
    let out = child.wait_with_output().expect("python3 finishes");
    assert!(
        out.status.success(),
        "RFC 8259 check failed:\nstderr: {}\njson: {json}",
        String::from_utf8_lossy(&out.stderr)
    );
}
