//! Reachability check tying `scripts/ship/par-test.py`'s target selection to
//! `cargo metadata` `src_path` roots and Rust's `mod` / `#[path]` graph so no
//! `#[test]` in any bin, example, bench, or submodule can be silently skipped.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug)]
enum Json {
    Null,
    Bool,
    Num,
    Str(String),
    Arr(Vec<Json>),
    Obj(BTreeMap<String, Json>),
}

impl Json {
    fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
    fn as_arr(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(a) => Some(a),
            _ => None,
        }
    }
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(m) => m.get(key),
            _ => None,
        }
    }
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Parser<'a> {
    fn skip_ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }

    fn parse(&mut self) -> Json {
        self.skip_ws();
        match *self.b.get(self.i).expect("unexpected EOF in JSON") {
            b'{' => self.obj(),
            b'[' => self.arr(),
            b'"' => Json::Str(self.string()),
            b't' => {
                self.i += 4;
                Json::Bool
            }
            b'f' => {
                self.i += 5;
                Json::Bool
            }
            b'n' => {
                self.i += 4;
                Json::Null
            }
            _ => {
                while self.i < self.b.len()
                    && !matches!(
                        self.b[self.i],
                        b',' | b']' | b'}' | b' ' | b'\n' | b'\r' | b'\t'
                    )
                {
                    self.i += 1;
                }
                Json::Num
            }
        }
    }

    fn string(&mut self) -> String {
        assert_eq!(self.b[self.i], b'"');
        self.i += 1;
        let mut out = String::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            self.i += 1;
            if c == b'"' {
                return out;
            }
            if c == b'\\' {
                let esc = self.b[self.i];
                self.i += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000c}'),
                    b'u' => {
                        let hex = std::str::from_utf8(&self.b[self.i..self.i + 4]).expect("hex");
                        self.i += 4;
                        let code = u32::from_str_radix(hex, 16).expect("unicode escape");
                        if let Some(ch) = char::from_u32(code) {
                            out.push(ch);
                        }
                    }
                    other => out.push(other as char),
                }
            } else {
                // Decode UTF-8 sequence directly from slice.
                let start = self.i - 1;
                let s = std::str::from_utf8(&self.b[start..]).expect("utf8 JSON");
                let ch = s.chars().next().expect("char");
                out.push(ch);
                self.i = start + ch.len_utf8();
            }
        }
        panic!("unterminated JSON string");
    }

    fn arr(&mut self) -> Json {
        self.i += 1;
        let mut out = Vec::new();
        loop {
            self.skip_ws();
            if self.b[self.i] == b']' {
                self.i += 1;
                return Json::Arr(out);
            }
            out.push(self.parse());
            self.skip_ws();
            if self.b[self.i] == b',' {
                self.i += 1;
            }
        }
    }

    fn obj(&mut self) -> Json {
        self.i += 1;
        let mut out = BTreeMap::new();
        loop {
            self.skip_ws();
            if self.b[self.i] == b'}' {
                self.i += 1;
                return Json::Obj(out);
            }
            let k = self.string();
            self.skip_ws();
            assert_eq!(self.b[self.i], b':');
            self.i += 1;
            let v = self.parse();
            out.insert(k, v);
            self.skip_ws();
            if self.b[self.i] == b',' {
                self.i += 1;
            }
        }
    }
}

/// Parse the `--bin` targets explicitly selected by `scripts/ship/par-test.py`
/// (`TESTED_BINS`) and confirm `--lib` and `--test *` are passed.
pub(crate) fn par_test_bins(root: &Path) -> Vec<String> {
    let path = root.join("scripts/ship/par-test.py");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
    assert!(
        text.contains("\"--lib\"") && text.contains("\"--test\"") && text.contains("\"*\""),
        "par-test.py must select --lib and --test '*'"
    );
    assert!(
        text.contains("for bin_name in TESTED_BINS:"),
        "par-test.py must pass TESTED_BINS via --bin"
    );
    let line = text
        .lines()
        .find(|l| l.trim_start().starts_with("TESTED_BINS"))
        .expect("TESTED_BINS declaration in par-test.py");
    let rhs = line.split_once('=').expect("TESTED_BINS = ...").1;
    let mut bins = Vec::new();
    let mut rest = rhs;
    while let Some(q1) = rest.find('"') {
        rest = &rest[q1 + 1..];
        let Some(q2) = rest.find('"') else {
            break;
        };
        bins.push(rest[..q2].to_string());
        rest = &rest[q2 + 1..];
    }
    bins
}

/// Extract `#[path = "..."]` string value from an attribute line, if present.
fn path_attr(line: &str) -> Option<&str> {
    let after = line.strip_prefix("#[path")?;
    let q1 = after.find('"')?;
    let rest = &after[q1 + 1..];
    let q2 = rest.find('"')?;
    Some(&rest[..q2])
}

/// Extract the module name of an out-of-line `mod <name>;` declaration.
fn external_mod_name(line: &str) -> Option<&str> {
    let mut s = line.trim();
    if let Some(r) = s.strip_prefix("pub") {
        let r = r.trim_start();
        if let Some(r) = r.strip_prefix('(') {
            let end = r.find(')')?;
            s = r[end + 1..].trim_start();
        } else if !r.is_empty() && !s.starts_with("pub_") {
            s = r;
        }
    }
    let rest = s.strip_prefix("mod ")?.trim_start();
    let semi = rest.find(';')?;
    let name = rest[..semi].trim();
    (!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .then_some(name)
}

/// Recursively add `file` and all files reachable via `mod` / `#[path]` / `include!`.
fn walk_file(file: &Path, is_root: bool, seen: &mut BTreeSet<PathBuf>) {
    let canon = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    if !canon.is_file() || !seen.insert(canon.clone()) {
        return;
    }
    let Ok(text) = std::fs::read_to_string(&canon) else {
        return;
    };
    let dir = canon.parent().expect("file parent");
    let stem = canon.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let sub_dir = if is_root || stem == "mod" {
        dir.to_path_buf()
    } else {
        dir.join(stem)
    };

    let mut pending_path: Option<String> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if line.starts_with("#[") {
            if let Some(p) = path_attr(line) {
                pending_path = Some(p.to_string());
            }
            continue;
        }
        if let Some(name) = external_mod_name(line) {
            if let Some(rel) = pending_path.take() {
                for base in [dir, sub_dir.as_path()] {
                    let cand = base.join(&rel);
                    if cand.is_file() {
                        walk_file(&cand, false, seen);
                        break;
                    }
                }
            } else {
                let f1 = sub_dir.join(format!("{name}.rs"));
                let f2 = sub_dir.join(name).join("mod.rs");
                if f1.is_file() {
                    walk_file(&f1, false, seen);
                } else if f2.is_file() {
                    walk_file(&f2, true, seen);
                }
            }
            continue;
        }
        pending_path = None;
        let mut rest = line;
        while let Some(at) = rest.find("include!(") {
            rest = &rest[at + 9..];
            let Some(q1) = rest.find('"') else {
                break;
            };
            rest = &rest[q1 + 1..];
            let Some(q2) = rest.find('"') else {
                break;
            };
            let cand = dir.join(&rest[..q2]);
            if cand.is_file() {
                walk_file(&cand, false, seen);
            }
            rest = &rest[q2 + 1..];
        }
    }
}

/// Every `.rs` file compiled into a test target selected by `par-test.py`
/// (`--lib`, `--test '*'`, plus every `--bin` in `tested_bins`).
pub(crate) fn reachable_test_files(root: &Path, tested_bins: &[String]) -> BTreeSet<PathBuf> {
    let out = Command::new("cargo")
        .current_dir(root)
        .args(["metadata", "--no-deps", "--locked", "--format-version", "1"])
        .output()
        .expect("cargo metadata runs");
    assert!(
        out.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut p = Parser {
        b: &out.stdout,
        i: 0,
    };
    let meta = p.parse();
    let pkgs = meta
        .get("packages")
        .and_then(Json::as_arr)
        .expect("packages array in cargo metadata");

    let mut roots = Vec::new();
    for pkg in pkgs {
        let targets = pkg
            .get("targets")
            .and_then(Json::as_arr)
            .expect("targets array");
        for tgt in targets {
            let kinds: Vec<&str> = tgt
                .get("kind")
                .and_then(Json::as_arr)
                .expect("target kind")
                .iter()
                .filter_map(Json::as_str)
                .collect();
            let name = tgt.get("name").and_then(Json::as_str).expect("target name");
            let src = tgt
                .get("src_path")
                .and_then(Json::as_str)
                .expect("target src_path");
            let selected = kinds.contains(&"lib")
                || kinds.contains(&"test")
                || (kinds.contains(&"bin") && tested_bins.iter().any(|b| b == name));
            if selected {
                roots.push(PathBuf::from(src));
            }
        }
    }

    let mut seen = BTreeSet::new();
    for r in roots {
        walk_file(&r, true, &mut seen);
    }
    seen
}
