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
    let mut rest = src_text;
    while let Some(at) = rest.find("#[path") {
        rest = &rest[at + 6..];
        let Some(q1) = rest.find('"') else {
            break;
        };
        rest = &rest[q1 + 1..];
        let Some(q2) = rest.find('"') else {
            break;
        };
        let raw = &rest[..q2];
        rest = &rest[q2 + 1..];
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

/// Maximum `.ll` entries retained in `recant-ir-cache` so the shared test
/// cache stays bounded across commits.
const MAX_CACHE_FILES: usize = 128;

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

/// Prune oldest `.ll` files in `dir` when more than [`MAX_CACHE_FILES`] exist.
fn trim_ir_cache(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<(std::time::SystemTime, PathBuf)> = rd
        .filter_map(|e| {
            let p = e.ok()?.path();
            if p.extension().is_none_or(|x| x != "ll") {
                return None;
            }
            let mtime = std::fs::metadata(&p).ok()?.modified().ok()?;
            Some((mtime, p))
        })
        .collect();
    if entries.len() <= MAX_CACHE_FILES {
        return;
    }
    entries.sort_by_key(|(t, _)| *t);
    let drop_n = entries.len() - MAX_CACHE_FILES;
    for (_, p) in entries.into_iter().take(drop_n) {
        std::fs::remove_file(p).ok();
    }
}

/// Content-hashed cache path under `CARGO_TARGET_TMPDIR`'s shared parent so
/// `recant-lift`, `recant-smt`, `recant-cli`, and `recant-core-model` reuse
/// bit-identical `rustc --emit=llvm-ir` outputs within the same target dir.
fn cache_path(
    root: &Path,
    rustc: &str,
    rustc_arg: &str,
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
    for flag in recant_lift::llvm::RUSTC_FLAGS {
        mix(&mut h1, &mut h2, flag.as_bytes());
    }
    // Hash the exact source argv passed to rustc so cached IR is bit-identical
    // to a fresh compile (including panic Location strings and DIFile names).
    mix(&mut h1, &mut h2, rustc_arg.as_bytes());
    if let Ok(bytes) = std::fs::read(src_canon) {
        mix(&mut h1, &mut h2, &bytes);
        if let (Some(parent), Ok(text)) = (src_canon.parent(), std::str::from_utf8(&bytes)) {
            hash_path_attrs(parent, text, &mut h1, &mut h2);
        }
    }
    // Fixture crates include files from workloads/suite/kernels via `#[path]`.
    for rel in [
        "crates/recant-lift-kernels/src",
        "crates/recant-lift-suite/src",
        "crates/recant-workloads/src",
    ] {
        let dir = root.join(rel);
        hash_rs_tree(&dir, &dir, &mut h1, &mut h2);
    }
    let key = format!("{:016x}{:016x}", h1.finish(), h2);
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let base = tmp.parent().unwrap_or(tmp).join("recant-ir-cache");
    base.join(format!("{name}-{target}-d{debuginfo}-{key}.ll"))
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
    let cached = (!in_tmp).then(|| {
        cache_path(
            &root, &rustc, &rustc_arg, &src_canon, name, debuginfo, target,
        )
    });
    if let Some(path) = &cached
        && let Ok(text) = std::fs::read_to_string(path)
    {
        return text;
    }
    let tag = format!(
        "lift-ir-{name}-{target}-{}-{debuginfo}-{n}",
        std::process::id()
    );
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(tag);
    std::fs::create_dir_all(&dir).expect("temporary directory");
    let out = dir.join(format!("{name}.ll"));
    let status = Command::new(&rustc)
        .current_dir(&root)
        .arg("--crate-type=lib")
        .args(["--crate-name", name, "--emit=llvm-ir"])
        .args(["--target", target])
        .args(recant_lift::llvm::RUSTC_FLAGS)
        .args(["-C", &format!("debuginfo={debuginfo}"), "-o"])
        .arg(&out)
        .arg(&rustc_arg)
        .status()
        .expect("rustc runs");
    assert!(
        status.success(),
        "rustc --emit=llvm-ir failed on {rustc_arg}"
    );
    let text = std::fs::read_to_string(&out).expect("the IR file");
    if let Some(path) = &cached
        && let Some(parent) = path.parent()
        && std::fs::create_dir_all(parent).is_ok()
    {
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
        }
    }
    std::fs::remove_dir_all(&dir).ok();
    text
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
