//! `recant-ir32 DIR [--check]` (#511)
//!
//! Writes the LLVM IR of the lifter's fixture crates for the default
//! target, RV32IM (`recant_lift::llvm::RUSTC_TARGET`,
//! `riscv32im-unknown-none-elf`, the CMOS baseline's target, #543), to
//! `DIR/<crate>.ll`: each crate compiled by the toolchain's own rustc with
//! `recant_lift::llvm::RUSTC_FLAGS`, `--target` that target and
//! `-C debuginfo=0`, run from the workspace root (so a panic's file
//! names are the same on every host). The Tier 1 tests read the committed
//! text. Line 1 of each file is the generated-file marker (PLAYBOOK §4,
//! #533), an LLVM comment that names the crate's root; rustc's text
//! follows it unchanged. With `--check` it writes nothing and fails if a
//! file differs from what it would write. It needs the target, which the
//! repository's toolchain file lists.

use std::path::Path;
use std::process::{Command, ExitCode};

/// The crates: their names and roots, from the workspace root.
const CRATES: [(&str, &str); 4] = [
    ("kernels", "crates/recant-lift-kernels/src/lib.rs"),
    ("suite", "crates/recant-lift-suite/src/lib.rs"),
    ("gaps", "crates/recant-lift-kernels/src/gaps.rs"),
    ("outputs", "crates/recant-lift-kernels/src/outputs.rs"),
];

/// The target the IR is for: the default, RV32IM (the RV32IM tests read
/// these files as RV32IM's).
const TARGET: &str = recant_lift::llvm::RUSTC_TARGET;

/// The marker line of a file generated from the crate at `root`: an LLVM
/// comment (`;` to the end of the line), so both readers and LLVM's own
/// tools read the module as rustc wrote it.
fn marker(root: &str) -> String {
    format!("; GENERATED from {root} by crates/recant-lift (recant-ir32); do not edit\n")
}

/// The IR of crate `name` at `root`, compiled into the scratch directory
/// `tmp`, under its marker line.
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
    let text = std::fs::read_to_string(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(marker(root) + &text)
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
    let compiled: Vec<(&str, &str, Result<String, String>)> =
        recant_meter::par::each(&CRATES, |&(name, root)| {
            (name, root, compile(name, root, &tmp))
        });
    let mut status = ExitCode::SUCCESS;
    for (name, _root, res) in compiled {
        let file = Path::new(dir).join(format!("{name}.ll"));
        match res {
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
