//! Shared C99/Clang test helpers for `tests/clang_c99*.rs` (#4, #51, #53).

use recant_lift::{Error, lift_clang};
#[cfg(feature = "opt-in")]
use std::path::{Path, PathBuf};
#[cfg(feature = "opt-in")]
use std::process::Command;

/// A scratch directory under the system temp dir, removed on drop.
#[cfg(feature = "opt-in")]
pub struct Scratch(PathBuf);

#[cfg(feature = "opt-in")]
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

#[cfg(feature = "opt-in")]
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(feature = "opt-in")]
fn clang() -> Command {
    Command::new(recant_lift::clang::clang_bin())
}

#[cfg(feature = "opt-in")]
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

/// Compile C99 source `src_text` (stored as `name` inside `s`) to LLVM IR at
/// `-O1` with the given `extra` target/compiler flags. Runs from `s`'s scratch
/// directory with the relative filename so clang emits one canonical `!DIFile`
/// entry regardless of `$TMPDIR` and checkout path.
#[cfg(feature = "opt-in")]
pub fn clang_ir(s: &Scratch, name: &str, src_text: &str, extra: &[&str]) -> String {
    let _ = s.file(name, src_text);
    let ll_name = format!("{name}.ll");
    let mut cmd = clang();
    cmd.current_dir(&s.0)
        .args(recant_lift::clang_ir::CLANG_BASE_FLAGS)
        .args(extra)
        .arg(name)
        .arg("-o")
        .arg(&ll_name);
    ok(cmd);
    std::fs::read_to_string(s.0.join(&ll_name)).expect("clang IR")
}

/// Compile C99 source `src_text` for RV32 with `-march` flag `march` and
/// optional `extra` flags.
#[cfg(feature = "opt-in")]
pub fn rv32im_ir(s: &Scratch, name: &str, src_text: &str, march: &str, extra: &[&str]) -> String {
    let mut args = Vec::with_capacity(2 + extra.len());
    args.push("--target=riscv32");
    args.push(march);
    args.extend_from_slice(extra);
    clang_ir(s, name, src_text, &args)
}

/// Compile a native C99 `-O0` reference harness executable from `src`.
#[cfg(feature = "opt-in")]
pub fn compile_native(s: &Scratch, src: &Path) -> PathBuf {
    let exe = s.0.join("harness");
    let mut cmd = clang();
    cmd.args(recant_lift::clang_golden_suites::NATIVE_CLANG_FLAGS)
        .arg(src)
        .arg("-o")
        .arg(&exe);
    ok(cmd);
    exe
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
