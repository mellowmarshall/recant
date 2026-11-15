//! `recant-ir32 DIR [--check]` (#511)
//!
//! Writes the LLVM IR of the lifter's fixture crates for RV32IM
//! (`riscv32im-unknown-none-elf`, the CMOS baseline's target) to
//! `DIR/<crate>.ll`: each crate compiled by the toolchain's own rustc with
//! `recant_lift::llvm::RUSTC_FLAGS`, `--target riscv32im-unknown-none-elf`
//! and `-C debuginfo=0`, run from the workspace root (so a panic's file
//! names are the same on every host). The Tier 1 tests read the committed
//! text: the repository's toolchain file does not install the target.
//! With `--check` it writes nothing and fails if a file differs from what
//! it would write. It needs the target (`rustup target add --toolchain
//! 1.99.1 riscv32im-unknown-none-elf`, as `scripts/baseline/setup.sh`).

use std::path::Path;
use std::process::{Command, ExitCode};

/// The crates: their names and roots, from the workspace root.
const CRATES: [(&str, &str); 4] = [
    ("kernels", "crates/recant-lift-kernels/src/lib.rs"),
    ("suite", "crates/recant-lift-suite/src/lib.rs"),
    ("gaps", "crates/recant-lift-kernels/src/gaps.rs"),
    ("outputs", "crates/recant-lift-kernels/src/outputs.rs"),
];

/// The target the IR is for.
const TARGET: &str = "riscv32im-unknown-none-elf";

/// The IR of crate `name` at `root`, compiled into the scratch directory
/// `tmp`.
fn compile(name: &str, root: &str, tmp: &Path) -> Result<String, String> {
    let out = tmp.join(format!("{name}.ll"));
    // the toolchain file's rustc (no environment variable: the fleet
    // declares none for this bin)
    let status = Command::new("rustc")
        .args(["--crate-type=lib", "--crate-name", name, "--emit=llvm-ir"])
        .args(recant_lift::llvm::RUSTC_FLAGS)
        .args(["--target", TARGET, "-C", "debuginfo=0", "-o"])
        .arg(&out)
        .arg(root)
        .status()
        .map_err(|e| format!("rustc: {e}"))?;
    if !status.success() {
        return Err(format!("rustc failed on {root} (is {TARGET} installed?)"));
    }
    std::fs::read_to_string(&out).map_err(|e| format!("{}: {e}", out.display()))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let check = args.iter().any(|a| a == "--check");
    let dirs: Vec<&String> = args.iter().filter(|a| *a != "--check").collect();
    let [dir] = dirs[..] else {
        eprintln!("usage: recant-ir32 DIR [--check]");
        return ExitCode::from(2);
    };
    let tmp = std::env::temp_dir().join(format!("recant-ir32-{}", std::process::id()));
    if let Err(e) = std::fs::create_dir_all(&tmp) {
        eprintln!("{}: {e}", tmp.display());
        return ExitCode::from(2);
    }
    let mut status = ExitCode::SUCCESS;
    for (name, root) in CRATES {
        let file = Path::new(dir).join(format!("{name}.ll"));
        match compile(name, root, &tmp) {
            Err(e) => {
                eprintln!("{e}");
                status = ExitCode::from(2);
            }
            Ok(text) if check => {
                if std::fs::read_to_string(&file).ok().as_deref() != Some(text.as_str()) {
                    eprintln!("{} is stale: run scripts/generate/all.sh", file.display());
                    status = ExitCode::FAILURE;
                }
            }
            Ok(text) => {
                if let Err(e) = std::fs::write(&file, text) {
                    eprintln!("{}: {e}", file.display());
                    status = ExitCode::from(2);
                }
            }
        }
    }
    std::fs::remove_dir_all(&tmp).ok();
    status
}
