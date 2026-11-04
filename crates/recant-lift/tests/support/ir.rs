//! The LLVM IR of the fixture (and of the differential suite,
//! `suite.rs`), made at test time by the toolchain's own rustc
//! (`rustc --emit=llvm-ir -C opt-level=1`), so no IR is ever written by
//! hand.

use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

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
    let tag = format!("lift-ir-{name}-{}-{debuginfo}", std::process::id());
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(tag);
    std::fs::create_dir_all(&dir).expect("temporary directory");
    let out = dir.join(format!("{name}.ll"));
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
    let status = Command::new(rustc)
        .args(["--edition", "2024", "--crate-type=lib"])
        .args(["--crate-name", name, "--emit=llvm-ir"])
        .args(["-C", "opt-level=1", "-C", &format!("debuginfo={debuginfo}")])
        .args(["-C", "overflow-checks=off", "-C", "codegen-units=1", "-o"])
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
    static IR: OnceLock<String> = OnceLock::new();
    IR.get_or_init(|| compile(0))
}
