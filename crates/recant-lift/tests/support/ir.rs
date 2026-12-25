//! The LLVM IR of the fixture (and of the differential suite,
//! `suite.rs`), made at test time by the toolchain's own rustc
//! (`rustc --emit=llvm-ir` with `recant_lift::llvm::RUSTC_FLAGS`), so no IR
//! is ever written by hand. Every caller names the target it reads (#543):
//! `recant_lift::llvm::HOST_TARGET` (x86-64) for a test of a reader form,
//! a certificate or a pipeline stage, whose pins are the host's;
//! `recant_lift::llvm::RUSTC_TARGET` (the default target) for a test of the
//! product path (the energy figures, the CLI, the core model), which reads
//! what `energy.lock` reads. The IR does not depend on the host that runs
//! rustc (#528).
// each test binary that includes this file uses a part of it
#![allow(dead_code)]

use std::collections::hash_map::DefaultHasher;
use std::ffi::OsString;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The fixture crate's source.
const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../recant-lift-kernels/src/lib.rs"
);

/// `rustc --version --verbose`, read once per test binary (holds metadata only,
/// no compiler work, so `recant_meter::Once` charges nothing).
fn rustc_version(rustc: &str) -> &'static str {
    static VER: recant_meter::Once<String> = recant_meter::Once::new();
    VER.get_or_init(|| {
        let out = Command::new(rustc)
            .args(["--version", "--verbose"])
            .output()
            .expect("rustc --version --verbose");
        assert!(out.status.success(), "rustc --version --verbose failed");
        String::from_utf8_lossy(&out.stdout).into_owned()
    })
}

/// Mix `bytes` into two independent 64-bit hashes (128-bit fingerprint).
fn mix(h1: &mut DefaultHasher, h2: &mut u64, bytes: &[u8]) {
    bytes.hash(h1);
    for &b in bytes {
        *h2 ^= u64::from(b);
        *h2 = h2.wrapping_mul(0x100000001b3);
    }
    0xffu8.hash(h1);
}

/// Hash every `.rs` file under `dir` in sorted order (relative names only so
/// PID-tagged wrapper dirs hash identically across processes).
fn hash_rs_tree(dir: &Path, base: &Path, h1: &mut DefaultHasher, h2: &mut u64) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd.filter_map(|e| Some(e.ok()?.path())).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            hash_rs_tree(&p, base, h1, h2);
        } else if p.extension().is_some_and(|x| x == "rs") {
            let rel = p.strip_prefix(base).unwrap_or(&p);
            mix(h1, h2, rel.to_string_lossy().as_bytes());
            if let Ok(bytes) = std::fs::read(&p) {
                mix(h1, h2, &bytes);
            }
        }
    }
}

/// Hash any file referenced by `#[path = "..."]` in `src_text`.
fn hash_path_attrs(src_dir: &Path, src_text: &str, h1: &mut DefaultHasher, h2: &mut u64) {
    for line in src_text.lines() {
        let t = line.trim_start();
        if !t.starts_with("#[path") {
            continue;
        }
        let Some((_, after)) = t.split_once('"') else {
            continue;
        };
        let Some((raw, _)) = after.split_once('"') else {
            continue;
        };
        let p = Path::new(raw);
        let full = if p.is_absolute() {
            p.to_path_buf()
        } else {
            src_dir.join(p)
        };
        let canon = std::fs::canonicalize(&full).unwrap_or(full);
        mix(h1, h2, canon.to_string_lossy().as_bytes());
        if let Ok(bytes) = std::fs::read(&canon) {
            mix(h1, h2, &bytes);
        }
    }
}

fn workspace_tree_hash(root: &Path) -> (u64, u64) {
    static HASH: recant_meter::Once<(u64, u64)> = recant_meter::Once::new();
    *HASH.get_or_init(|| {
        let mut h1 = DefaultHasher::new();
        let mut h2 = 0xcbf2_9ce4_8422_2325u64;
        for file in [
            "Cargo.toml",
            "Cargo.lock",
            "crates/recant-workloads/Cargo.toml",
            "crates/recant-workloads/build.rs",
        ] {
            let p = root.join(file);
            mix(&mut h1, &mut h2, file.as_bytes());
            if let Ok(bytes) = std::fs::read(&p) {
                mix(&mut h1, &mut h2, &bytes);
            }
        }
        for rel in [
            "crates/recant-lift-kernels/src",
            "crates/recant-lift-suite/src",
            "crates/recant-workloads/src",
        ] {
            let dir = root.join(rel);
            hash_rs_tree(&dir, &dir, &mut h1, &mut h2);
        }
        (h1.finish(), h2)
    })
}

/// Maximum `.ll` entries retained in `recant-ir-cache` so the shared test
/// cache stays bounded across commits.
const MAX_CACHE_FILES: usize = 256;

/// Resolve the exact source argument passed to `rustc` (running from `root`).
/// Workspace sources outside `CARGO_TARGET_TMPDIR` use their canonical
/// workspace-relative path (e.g. `crates/recant-lift-kernels/src/lib.rs`) so
/// every crate passes identical argv and gets bit-identical IR (including
/// panic `Location` strings and `DIFile` names). Temp wrappers stay exact.
fn rustc_source_arg(root: &Path, source: &str) -> (String, PathBuf, bool) {
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let tmp_canon = std::fs::canonicalize(tmp).unwrap_or_else(|_| tmp.to_path_buf());
    let root_canon = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let raw_src = if Path::new(source).is_absolute() {
        PathBuf::from(source)
    } else {
        root.join(source)
    };
    let src_canon = std::fs::canonicalize(&raw_src).unwrap_or(raw_src);
    let in_tmp = src_canon.starts_with(&tmp_canon);
    let arg = if !in_tmp
        && let Ok(rel) = src_canon.strip_prefix(&root_canon)
        && let Some(s) = rel.to_str()
    {
        s.to_string()
    } else {
        source.to_string()
    };
    (arg, src_canon, in_tmp)
}

/// Prune oldest `.ll` files in `dir` when more than [`MAX_CACHE_FILES`] exist,
/// and remove stale `.tmp` and orphaned `.lock` files older than 10 minutes so
/// aborted runs or historical commits cannot accumulate debris without racing
/// active `flock` holders.
fn trim_ir_cache(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let stale_cutoff = std::time::Duration::from_secs(600);
    let now = std::time::SystemTime::now();
    let mut ll_entries: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    let mut aux_entries: Vec<(std::time::SystemTime, PathBuf, bool)> = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        let Ok(mtime) = std::fs::metadata(&p).and_then(|m| m.modified()) else {
            continue;
        };
        match p.extension().and_then(|x| x.to_str()) {
            Some("ll") => ll_entries.push((mtime, p)),
            Some("tmp") => aux_entries.push((mtime, p, true)),
            Some("lock") => aux_entries.push((mtime, p, false)),
            _ => {}
        }
    }
    if ll_entries.len() > MAX_CACHE_FILES {
        ll_entries.sort_by_key(|(t, _)| *t);
        let drop_n = ll_entries.len() - MAX_CACHE_FILES;
        for (_, p) in ll_entries.into_iter().take(drop_n) {
            std::fs::remove_file(&p).ok();
        }
    }
    for (mtime, p, is_tmp) in aux_entries {
        if now
            .duration_since(mtime)
            .is_ok_and(|age| age >= stale_cutoff)
            && (is_tmp || !p.with_extension("ll").exists())
        {
            std::fs::remove_file(p).ok();
        }
    }
}

/// Content-hashed cache path under `CARGO_TARGET_TMPDIR`'s shared parent so
/// `recant-lift`, `recant-smt`, `recant-cli`, and `recant-core-model` reuse
/// bit-identical `rustc --emit=llvm-ir` outputs within the same target dir.
fn cache_path(
    root: &Path,
    rustc: &str,
    source_key: Option<&str>,
    src_canon: &Path,
    name: &str,
    debuginfo: u8,
    target: &str,
) -> PathBuf {
    let mut h1 = DefaultHasher::new();
    let mut h2 = 0xcbf2_9ce4_8422_2325u64;
    mix(&mut h1, &mut h2, rustc_version(rustc).as_bytes());
    mix(&mut h1, &mut h2, name.as_bytes());
    mix(&mut h1, &mut h2, target.as_bytes());
    mix(&mut h1, &mut h2, &[debuginfo]);
    let inc = std::env::var("CARGO_INCREMENTAL").unwrap_or_default();
    let rflags = std::env::var("RUSTFLAGS").unwrap_or_default();
    mix(&mut h1, &mut h2, inc.as_bytes());
    mix(&mut h1, &mut h2, rflags.as_bytes());
    for flag in recant_lift::llvm::RUSTC_FLAGS {
        mix(&mut h1, &mut h2, flag.as_bytes());
    }
    match source_key {
        Some(arg) => mix(&mut h1, &mut h2, arg.as_bytes()),
        None => {
            mix(&mut h1, &mut h2, b"<tmp>");
            if let Some(fname) = src_canon.file_name() {
                mix(&mut h1, &mut h2, fname.to_string_lossy().as_bytes());
            }
        }
    }
    if let Ok(bytes) = std::fs::read(src_canon) {
        mix(&mut h1, &mut h2, &bytes);
        if let (Some(parent), Ok(text)) = (src_canon.parent(), std::str::from_utf8(&bytes)) {
            hash_path_attrs(parent, text, &mut h1, &mut h2);
        }
    }
    let (w1, w2) = workspace_tree_hash(root);
    mix(&mut h1, &mut h2, &w1.to_le_bytes());
    mix(&mut h1, &mut h2, &w2.to_le_bytes());
    let key = format!("{:016x}{:016x}", h1.finish(), h2);
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let base = tmp.parent().unwrap_or(tmp).join("recant-ir-cache");
    base.join(format!("{name}-{target}-d{debuginfo}-{key}.ll"))
}

pub fn cache_path_for(source: &str, name: &str, debuginfo: u8, target: &str) -> PathBuf {
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (rustc_arg, src_canon, in_tmp) = rustc_source_arg(&root, source);
    let key = (!in_tmp).then_some(rustc_arg.as_str());
    cache_path(&root, &rustc, key, &src_canon, name, debuginfo, target)
}

/// Read `path` from `recant-ir-cache`, or serialize concurrent processes and
/// threads on a per-key advisory file lock (`File::lock`) so `build` runs at
/// most once per key across all shards and test binaries (#1355).
fn singleflight_cache(path: &Path, build: impl FnOnce() -> String) -> String {
    if let Ok(text) = std::fs::read_to_string(path) {
        return text;
    }
    let Some(parent) = path.parent() else {
        return build();
    };
    if std::fs::create_dir_all(parent).is_err() {
        return build();
    }
    let lock_path = path.with_extension("lock");
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&lock_path)
        .ok();
    let locked = lock.as_ref().is_some_and(|f| f.lock().is_ok());
    if locked && let Ok(text) = std::fs::read_to_string(path) {
        return text;
    }
    let text = build();
    static WRITES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp_file = parent.join(format!(
        ".{}.{}.{n}.tmp",
        path.file_name().unwrap().to_string_lossy(),
        std::process::id()
    ));
    if std::fs::write(&tmp_file, &text).is_ok() {
        if std::fs::rename(&tmp_file, path).is_err() {
            std::fs::remove_file(&tmp_file).ok();
        } else {
            trim_ir_cache(parent);
        }
    } else {
        std::fs::remove_file(&tmp_file).ok();
    }
    drop(lock);
    text
}

/// Content-hashed, singleflight-cached LLVM IR build shared across all test
/// binaries in the same Cargo target directory (`recant-lift`, `recant-smt`,
/// `recant-cli`, `recant-core-model`).
pub fn cached_build(tag: &str, key_parts: &[&[u8]], build: impl FnOnce() -> String) -> String {
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let root_canon = std::fs::canonicalize(&root).unwrap_or_else(|_| root.clone());
    let mut h1 = DefaultHasher::new();
    let mut h2 = 0xcbf2_9ce4_8422_2325u64;
    mix(&mut h1, &mut h2, b"cached_build_v3");
    mix(&mut h1, &mut h2, rustc_version(&rustc).as_bytes());
    mix(&mut h1, &mut h2, root_canon.to_string_lossy().as_bytes());
    mix(
        &mut h1,
        &mut h2,
        std::env::var("CARGO_INCREMENTAL")
            .unwrap_or_default()
            .as_bytes(),
    );
    mix(
        &mut h1,
        &mut h2,
        std::env::var("RUSTFLAGS").unwrap_or_default().as_bytes(),
    );
    for flag in recant_lift::llvm::RUSTC_FLAGS {
        mix(&mut h1, &mut h2, flag.as_bytes());
    }
    mix(&mut h1, &mut h2, tag.as_bytes());
    for part in key_parts {
        mix(&mut h1, &mut h2, part);
    }
    let (w1, w2) = workspace_tree_hash(&root);
    mix(&mut h1, &mut h2, &w1.to_le_bytes());
    mix(&mut h1, &mut h2, &w2.to_le_bytes());
    let key = format!("{:016x}{:016x}", h1.finish(), h2);
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let path = tmp
        .parent()
        .unwrap_or(tmp)
        .join("recant-ir-cache")
        .join(format!("{tag}-{key}.ll"));
    singleflight_cache(&path, build)
}

/// The fixture's IR for the host, x86-64 (`recant_lift::llvm::HOST_TARGET`),
/// with `-C debuginfo=<debuginfo>`.
pub fn compile_host(debuginfo: u8) -> String {
    compile_crate_host(FIXTURE, "kernels", debuginfo)
}

/// The fixture's IR for the default target (`recant_lift::llvm::RUSTC_TARGET`),
/// with `-C debuginfo=<debuginfo>`.
pub fn compile_default(debuginfo: u8) -> String {
    compile_crate_default(FIXTURE, "kernels", debuginfo)
}

/// The IR of the crate whose root is `source`, compiled as the crate
/// `name` with `-C debuginfo=<debuginfo>`, for the host, x86-64
/// (`recant_lift::llvm::HOST_TARGET`).
pub fn compile_crate_host(source: &str, name: &str, debuginfo: u8) -> String {
    compile_crate_for(source, name, debuginfo, recant_lift::llvm::HOST_TARGET)
}

/// [`compile_crate_host`] for the default target
/// (`recant_lift::llvm::RUSTC_TARGET`).
pub fn compile_crate_default(source: &str, name: &str, debuginfo: u8) -> String {
    compile_crate_for(source, name, debuginfo, recant_lift::llvm::RUSTC_TARGET)
}

/// The IR of the crate whose root is `source`, compiled as the crate
/// `name` with `-C debuginfo=<debuginfo>`, for the target `target` (both
/// targets are in `rust-toolchain.toml`).
pub fn compile_crate_for(source: &str, name: &str, debuginfo: u8, target: &str) -> String {
    // a directory of its own per call: two crates of one name may compile
    // at once in one test binary (recant-smt's `two64` and `two64_div`)
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
    // rustc writes a source file's debug-info name relative to its
    // working directory: run it from the workspace root, so the names do
    // not depend on where the test binary runs (cargo: the package root)
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (rustc_arg, src_canon, in_tmp) = rustc_source_arg(&root, source);
    let key = (!in_tmp).then_some(rustc_arg.as_str());
    let path = cache_path(&root, &rustc, key, &src_canon, name, debuginfo, target);
    let build = || {
        let tag = format!(
            "lift-ir-{name}-{target}-{}-{debuginfo}-{n}",
            std::process::id()
        );
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(tag);
        std::fs::create_dir_all(&dir).expect("temporary directory");
        let out = dir.join(format!("{name}.ll"));
        let mut cmd = Command::new(&rustc);
        cmd.current_dir(&root)
            .arg("--crate-type=lib")
            .args(["--crate-name", name, "--emit=llvm-ir"])
            .args(["--target", target])
            .args(recant_lift::llvm::RUSTC_FLAGS)
            .args(["-C", &format!("debuginfo={debuginfo}"), "-o"])
            .arg(&out);
        if in_tmp && let Some(src_dir) = src_canon.parent() {
            let mut remap = OsString::from("--remap-path-prefix=");
            remap.push(src_dir);
            remap.push("=/recant-tmp");
            cmd.arg(remap).arg(&src_canon);
        } else {
            cmd.arg(&rustc_arg);
        }
        let status = cmd.status().expect("rustc runs");
        assert!(
            status.success(),
            "rustc --emit=llvm-ir failed on {rustc_arg}"
        );
        let text = std::fs::read_to_string(&out).expect("the IR file");
        std::fs::remove_dir_all(&dir).ok();
        text
    };
    singleflight_cache(&path, build)
}

/// The fixture's IR for the host without debug info, compiled once per
/// test binary.
pub fn ir_host() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| compile_host(0))
}

/// The fixture's IR for the default target without debug info, compiled
/// once per test binary.
pub fn ir_default() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| compile_default(0))
}

/// The fixture's IR for the host with debug info (`-C debuginfo=2`), compiled
/// once per test binary.
pub fn ir_host_dbg() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| compile_host(2))
}
