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

use std::path::Path;
use std::process::Command;

/// The fixture crate's source.
const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../recant-lift-kernels/src/lib.rs"
);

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
    let tag = format!(
        "lift-ir-{name}-{target}-{}-{debuginfo}-{n}",
        std::process::id()
    );
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(tag);
    std::fs::create_dir_all(&dir).expect("temporary directory");
    let out = dir.join(format!("{name}.ll"));
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
    // rustc writes a source file's debug-info name relative to its
    // working directory: run it from the workspace root, so the names do
    // not depend on where the test binary runs (cargo: the package root)
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let status = Command::new(rustc)
        .current_dir(root)
        .arg("--crate-type=lib")
        .args(["--crate-name", name, "--emit=llvm-ir"])
        .args(["--target", target])
        .args(recant_lift::llvm::RUSTC_FLAGS)
        .args(["-C", &format!("debuginfo={debuginfo}"), "-o"])
        .arg(&out)
        .arg(source)
        .status()
        .expect("rustc runs");
    assert!(status.success(), "rustc --emit=llvm-ir failed on {source}");
    let text = std::fs::read_to_string(&out).expect("the IR file");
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
