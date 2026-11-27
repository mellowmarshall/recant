//! Shared C99/Clang test helpers for `tests/clang_c99*.rs` (#4, #51, #53).

use recant_lift::{Error, lift_clang};
use std::path::{Path, PathBuf};
use std::process::Command;

/// A scratch directory under the system temp dir, removed on drop.
pub struct Scratch(PathBuf);

impl Scratch {
    pub fn new(suite: &str, tag: &str) -> Self {
        let d = std::env::temp_dir().join(format!(
            "recant-clang-c99-{suite}-{}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch directory");
        Self(d)
    }

    pub fn file(&self, name: &str, text: &str) -> PathBuf {
        let p = self.0.join(name);
        std::fs::write(&p, text).expect("scratch file");
        p
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn clang() -> Command {
    Command::new(recant_lift::clang::clang_bin())
}

fn ok(mut cmd: Command) {
    let out = cmd
        .output()
        .unwrap_or_else(|e| panic!("{cmd:?}: {e} (install clang)"));
    assert!(
        out.status.success(),
        "{cmd:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Normalize host/scratch paths in LLVM module headers and `!DIFile` entries
/// while keeping all instructions, attributes, metadata, and checksums intact.
pub fn normalize_ir(ir: &str) -> String {
    ir.lines()
        .map(|l| {
            if l.starts_with("; ModuleID = ") {
                "; ModuleID = <path>".to_string()
            } else if l.starts_with("source_filename = ") {
                "source_filename = \"<path>\"".to_string()
            } else if let Some((head, tail)) = l.split_once("!DIFile(filename: \"")
                && let Some((_, rest)) = tail.split_once("\", directory: \"")
                && let Some((_, after_dir)) = rest.split_once('"')
            {
                format!("{head}!DIFile(filename: \"<path>\", directory: \"<dir>\"{after_dir}")
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Compile C99 source `src_text` (stored as `name` inside `s`) to LLVM IR at
/// `-O1` with the given `extra` target/compiler flags.
pub fn clang_ir(s: &Scratch, name: &str, src_text: &str, extra: &[&str]) -> String {
    let src = s.file(name, src_text);
    let ll = s.0.join(format!("{name}.ll"));
    let mut cmd = clang();
    cmd.args(["-std=c99", "-O1", "-S", "-emit-llvm"])
        .args(extra)
        .arg(&src)
        .arg("-o")
        .arg(&ll);
    ok(cmd);
    std::fs::read_to_string(&ll).expect("clang IR")
}

/// Compile C99 source `src_text` for RV32 with `-march` flag `march` and
/// optional `extra` flags.
pub fn rv32im_ir(s: &Scratch, name: &str, src_text: &str, march: &str, extra: &[&str]) -> String {
    let mut args = Vec::with_capacity(2 + extra.len());
    args.push("--target=riscv32");
    args.push(march);
    args.extend_from_slice(extra);
    clang_ir(s, name, src_text, &args)
}

/// Compile a native C99 `-O0` reference harness executable from `src`.
pub fn compile_native(s: &Scratch, src: &Path) -> PathBuf {
    let exe = s.0.join("harness");
    let mut cmd = clang();
    cmd.args(["-std=c99", "-O0", "-Wall", "-Werror"])
        .arg(src)
        .arg("-o")
        .arg(&exe);
    ok(cmd);
    exe
}

/// The low `w` bits of `v`.
pub fn mask(v: u32, w: u32) -> u32 {
    if w >= 32 { v } else { v & ((1 << w) - 1) }
}

/// Assert that lifting `name` from `ir` fails closed with `Error::Unsupported`
/// mentioning `want` at a clang source line containing `at`.
pub fn refused(ir: &str, name: &str, want: &str, at: &str) {
    match lift_clang(ir, name) {
        Ok(_) => panic!("{name}: unexpectedly lifted"),
        Err(e @ Error::Unsupported { line, .. }) => {
            assert!(e.to_string().contains(want), "{name}: {e}");
            let l = ir.lines().nth(line.wrapping_sub(1)).unwrap_or_default();
            assert!(l.contains(at), "{name}: line {line} `{l}` lacks `{at}`");
        }
        Err(e) => panic!("{name}: expected Unsupported, got {e}"),
    }
}
