use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn programs() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("programs")
}

pub fn emu_file(args: &[&str], file: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .args(args)
        .arg(file)
        .output()
        .expect("run recant-emu")
}

pub fn emu_program(name: &str, args: &[&str]) -> Output {
    emu_file(args, &programs().join(name))
}

pub fn emu_stdin(args: &[&str], src: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .args(args)
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn recant-emu");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(src.as_bytes())
        .expect("write stdin");
    child.wait_with_output().expect("wait recant-emu")
}

pub fn ok_text(out: &Output) -> String {
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        out.stderr.is_empty(),
        "unexpected stderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout.clone()).unwrap()
}

pub fn extract_json_field<'a>(json: &'a str, key: &str) -> &'a str {
    let pat = format!("\"{key}\":");
    let start = json
        .find(&pat)
        .unwrap_or_else(|| panic!("missing {pat} in {json}"))
        + pat.len();
    let bytes = json.as_bytes();
    match bytes[start] {
        b'{' | b'[' => {
            let (open, close) = if bytes[start] == b'{' {
                (b'{', b'}')
            } else {
                (b'[', b']')
            };
            let mut depth = 0usize;
            let mut in_str = false;
            let mut escaped = false;
            for (offset, &b) in bytes[start..].iter().enumerate() {
                if in_str {
                    if escaped {
                        escaped = false;
                    } else if b == b'\\' {
                        escaped = true;
                    } else if b == b'"' {
                        in_str = false;
                    }
                    continue;
                }
                match b {
                    b'"' => in_str = true,
                    c if c == open => depth += 1,
                    c if c == close => {
                        depth -= 1;
                        if depth == 0 {
                            return &json[start..=start + offset];
                        }
                    }
                    _ => {}
                }
            }
            panic!("unterminated {key} in {json}");
        }
        b'"' => {
            let mut escaped = false;
            for (offset, &b) in bytes[start + 1..].iter().enumerate() {
                if escaped {
                    escaped = false;
                } else if b == b'\\' {
                    escaped = true;
                } else if b == b'"' {
                    return &json[start..=start + 1 + offset];
                }
            }
            panic!("unterminated string {key} in {json}");
        }
        _ => {
            let end = bytes[start..]
                .iter()
                .position(|&b| b == b',' || b == b'}' || b == b']')
                .map_or(bytes.len(), |p| start + p);
            &json[start..end]
        }
    }
}

pub fn field_u64(json: &str, key: &str) -> u64 {
    extract_json_field(json, key)
        .parse()
        .unwrap_or_else(|e| panic!("bad u64 for {key} in {json}: {e}"))
}

pub fn trace_events(trace_json: &str) -> Vec<&str> {
    let inner = trace_json
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap();
    if inner.is_empty() {
        return Vec::new();
    }
    let bytes = inner.as_bytes();
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut depth = 0usize;
    let mut in_str = false;
    let mut escaped = false;
    for (i, &b) in bytes.iter().enumerate() {
        if in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' => {
                if depth == 0 {
                    start = i;
                }
                depth += 1;
            }
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    out.push(&inner[start..=i]);
                }
            }
            _ => {}
        }
    }
    out
}

pub fn assert_stats_match_trace(full_json: &str, dir_letter: &str, stats_json: &str) {
    let events = trace_events(extract_json_field(full_json, "trace"));
    let mut completed = 0u64;
    let mut touched = BTreeSet::new();
    let mut output_words = 0u64;
    for ev in events {
        if extract_json_field(ev, "dir") != format!("\"{dir_letter}\"") {
            continue;
        }
        if extract_json_field(ev, "stop") != "null" {
            continue;
        }
        completed += 1;
        let changes = extract_json_field(ev, "changes");
        let mut cursor = changes;
        while let Some(pos) = cursor.find("mem[") {
            let rest = &cursor[pos + 4..];
            if let Some(end) = rest.find("]:") {
                let addr: usize = rest[..end].parse().unwrap();
                touched.insert(addr);
                cursor = &rest[end + 2..];
            } else {
                break;
            }
        }
        output_words += changes.matches("\"out: ").count() as u64;
    }
    let ops = extract_json_field(stats_json, "ops");
    let ops_sum: u64 = [
        "alu", "shift", "branch", "memory", "swap", "park", "io", "burn", "control",
    ]
    .into_iter()
    .map(|f| field_u64(ops, f))
    .sum();
    assert_eq!(field_u64(stats_json, "steps"), completed, "{stats_json}");
    assert_eq!(ops_sum, completed, "{stats_json}");
    assert_eq!(field_u64(ops, "control"), 0, "{stats_json}");
    assert_eq!(
        field_u64(stats_json, "mem_touched"),
        touched.len() as u64,
        "{stats_json}"
    );
    assert_eq!(
        field_u64(stats_json, "output_words"),
        output_words,
        "{stats_json}"
    );
}
