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
/// (`TESTED_BINS`) and confirm `--workspace --tests` plus the `bin` filter are active.
pub(crate) fn par_test_bins(root: &Path) -> Vec<String> {
    let path = root.join("scripts/ship/par-test.py");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
    assert!(
        text.contains("\"--workspace\"") && text.contains("\"--tests\""),
        "par-test.py must select --workspace and --tests"
    );
    assert!(
        text.contains("if kind == [\"bin\"] and tgt_name not in TESTED_BINS:"),
        "par-test.py must filter bin harnesses to TESTED_BINS"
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

pub(crate) struct ReachableFiles {
    pub(crate) ci: BTreeSet<PathBuf>,
    pub(crate) opt_in: BTreeSet<PathBuf>,
}

fn is_inline_mod(line: &str) -> bool {
    let mut s = line.trim();
    if let Some(r) = s.strip_prefix("pub") {
        let r = r.trim_start();
        if let Some(r) = r.strip_prefix('(') {
            let Some(end) = r.find(')') else {
                return false;
            };
            s = r[end + 1..].trim_start();
        } else if !r.is_empty() && !s.starts_with("pub_") {
            s = r;
        }
    }
    s.strip_prefix("mod ")
        .is_some_and(|rest| rest.contains('{'))
}

pub(crate) fn walk_lines(
    canon: &Path,
    text: &str,
    is_root: bool,
    is_test_target: bool,
    opt_in_ctx: bool,
    out: &mut ReachableFiles,
) {
    let dir = canon.parent().expect("file parent");
    let stem = canon.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let sub_dir = if is_root || stem == "mod" {
        dir.to_path_buf()
    } else {
        dir.join(stem)
    };

    let mut pending_path: Option<String> = None;
    let mut pending_cfgs: Vec<(usize, String)> = Vec::new();
    for (idx, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if line.starts_with("#![cfg")
            && line.contains("feature")
            && (is_test_target || line.contains("\"opt-in\""))
        {
            panic!(
                "{}:{}: inner feature cfg is unsupported: {line}",
                canon.display(),
                idx + 1
            );
        }
        if line.starts_with("#[") {
            if let Some(p) = path_attr(line) {
                pending_path = Some(p.to_string());
            } else if line.starts_with("#[cfg")
                && line.contains("feature")
                && (is_test_target || line.contains("\"opt-in\""))
            {
                pending_cfgs.push((idx + 1, line.to_string()));
            }
            continue;
        }
        if let Some(name) = external_mod_name(line) {
            let mut mod_opt_in = false;
            for (ln, attr) in pending_cfgs.drain(..) {
                mod_opt_in |=
                    crate::tier_opt_in::parse_feature_cfg(&canon.display().to_string(), ln, &attr);
            }
            let child_opt_in = opt_in_ctx || mod_opt_in;
            if let Some(rel) = pending_path.take() {
                for base in [dir, sub_dir.as_path()] {
                    let cand = base.join(&rel);
                    if cand.is_file() {
                        walk_file(&cand, false, is_test_target, child_opt_in, out);
                        break;
                    }
                }
            } else {
                let f1 = sub_dir.join(format!("{name}.rs"));
                let f2 = sub_dir.join(name).join("mod.rs");
                if f1.is_file() {
                    walk_file(&f1, false, is_test_target, child_opt_in, out);
                } else if f2.is_file() {
                    walk_file(&f2, true, is_test_target, child_opt_in, out);
                }
            }
            continue;
        }
        if let Some((ln, attr)) = pending_cfgs.first()
            && is_inline_mod(line)
        {
            panic!(
                "{}:{ln}: feature cfg on inline mod is unsupported: {attr}",
                canon.display()
            );
        }
        pending_cfgs.clear();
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
                walk_file(&cand, false, is_test_target, opt_in_ctx, out);
            }
            rest = &rest[q2 + 1..];
        }
    }
}

fn walk_file(
    file: &Path,
    is_root: bool,
    is_test_target: bool,
    opt_in_ctx: bool,
    out: &mut ReachableFiles,
) {
    let canon = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    let seen = if opt_in_ctx {
        &mut out.opt_in
    } else {
        &mut out.ci
    };
    if !canon.is_file() || !seen.insert(canon.clone()) {
        return;
    }
    if let Some(text) = crate::cert_trust::read_cached_source(&canon) {
        walk_lines(&canon, text, is_root, is_test_target, opt_in_ctx, out);
    } else if let Ok(text) = std::fs::read_to_string(&canon) {
        walk_lines(&canon, &text, is_root, is_test_target, opt_in_ctx, out);
    }
}

struct MetaTarget {
    kinds: Vec<String>,
    name: String,
    src: PathBuf,
    req: Vec<String>,
}

static META_TARGETS: recant_meter::Once<(PathBuf, Vec<MetaTarget>)> = recant_meter::Once::new();

fn metadata_targets(root: &Path) -> &'static [MetaTarget] {
    let (cached_root, targets) = META_TARGETS.get_or_init(|| {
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
        let mut targets = Vec::new();
        for pkg in pkgs {
            for tgt in pkg
                .get("targets")
                .and_then(Json::as_arr)
                .expect("targets array")
            {
                let kinds = tgt
                    .get("kind")
                    .and_then(Json::as_arr)
                    .expect("target kind")
                    .iter()
                    .filter_map(Json::as_str)
                    .map(str::to_owned)
                    .collect();
                let name = tgt
                    .get("name")
                    .and_then(Json::as_str)
                    .expect("target name")
                    .to_owned();
                let src = PathBuf::from(
                    tgt.get("src_path")
                        .and_then(Json::as_str)
                        .expect("target src_path"),
                );
                let req = tgt
                    .get("required-features")
                    .and_then(Json::as_arr)
                    .map(|a| {
                        a.iter()
                            .filter_map(Json::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                targets.push(MetaTarget {
                    kinds,
                    name,
                    src,
                    req,
                });
            }
        }
        (root.to_path_buf(), targets)
    });
    assert_eq!(cached_root, root, "cargo metadata cache root mismatch");
    targets
}

pub(crate) fn reachable_test_files_split(root: &Path, tested_bins: &[String]) -> ReachableFiles {
    let mut ci_roots = Vec::new();
    let mut opt_in_roots = Vec::new();
    for tgt in metadata_targets(root) {
        let kinds = &tgt.kinds;
        let name = tgt.name.as_str();
        let src = &tgt.src;
        let req: Vec<&str> = tgt.req.iter().map(String::as_str).collect();
        if kinds.iter().any(|k| k == "test") {
            match req.as_slice() {
                [] => ci_roots.push((src.clone(), true)),
                ["opt-in"] => opt_in_roots.push((src.clone(), true)),
                other => panic!(
                    "test target `{name}` ({}) has unrecognized required-features: {other:?}",
                    src.display()
                ),
            }
        } else if kinds.iter().any(|k| k == "lib")
            || (kinds.iter().any(|k| k == "bin") && tested_bins.iter().any(|b| b == name))
        {
            assert!(
                req.is_empty(),
                "selected target `{name}` ({}) must not set required-features: {req:?}",
                src.display()
            );
            ci_roots.push((src.clone(), false));
        }
    }

    let mut files = ReachableFiles {
        ci: BTreeSet::new(),
        opt_in: BTreeSet::new(),
    };
    for (r, is_test) in ci_roots {
        walk_file(&r, true, is_test, false, &mut files);
    }
    for (r, is_test) in opt_in_roots {
        walk_file(&r, true, is_test, true, &mut files);
    }
    files
}
