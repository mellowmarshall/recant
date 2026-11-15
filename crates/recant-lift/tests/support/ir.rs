//! The LLVM IR of the fixture (and of the differential suite,
//! `suite.rs`), made at test time by the toolchain's own rustc
//! (`rustc --emit=llvm-ir` with `recant_lift::llvm::RUSTC_FLAGS`, for
//! `recant_lift::llvm::RUSTC_TARGET` on every host), so no IR is ever written by
//! hand.

use std::path::Path;
use std::process::Command;

/// The fixture crate's source.
const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../recant-lift-kernels/src/lib.rs"
);

/// The fixture's IR with `-C debuginfo=<debuginfo>`.
pub fn compile(debuginfo: u8) -> String {
    compile_crate(FIXTURE, "kernels", debuginfo)
}

/// The IR of the crate whose root is `source`, compiled as the crate
/// `name` with `-C debuginfo=<debuginfo>`.
pub fn compile_crate(source: &str, name: &str, debuginfo: u8) -> String {
    compile_crate_for(source, name, debuginfo, recant_lift::llvm::RUSTC_TARGET)
}

/// [`compile_crate`] for the target `target` (#536: RV32IM's
/// `riscv32im-unknown-none-elf`, which `rust-toolchain.toml` lists).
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

/// The fixture's IR without debug info, compiled once per test binary.
pub fn ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| compile(0))
}
