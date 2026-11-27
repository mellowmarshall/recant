//! Committed C99/Clang LLVM IR fixture generator and drift checker
//! (`recant-clang-ir`, #869, PLAYBOOK §4).
//!
//! Reads the six single-source `.c` files under
//! `crates/recant-lift/tests/data/clang_c99/`, computes each file's SHA-256
//! digest via `recant_workloads::sha256::digest`, and writes or verifies all
//! nine committed `.ll` fixtures with a line-1 Playbook §4 marker:
//!
//! `; GENERATED from crates/recant-lift/tests/data/clang_c99/<src> (sha256=<64-hex>, flags=<flags>) by crates/recant-lift (recant-clang-ir); do not edit`

use crate::clang::{clang_bin, normalize_ir};
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Repo-relative directory of the single-source C99 fixture files.
const SOURCE_DIR: &str = "crates/recant-lift/tests/data/clang_c99";

/// Clang major version pinned for live IR parity comparison in `--check` mode.
const PINNED_CLANG_MAJOR: u32 = 21;

struct Fixture {
    out: &'static str,
    src: &'static str,
    flags: &'static [&'static str],
}

const FIXTURES: [Fixture; 9] = [
    Fixture {
        out: "kernels_rv32im.ll",
        src: "kernels.c",
        flags: &["--target=riscv32", "-march=rv32im"],
    },
    Fixture {
        out: "refused_rv32im.ll",
        src: "refused.c",
        flags: &["--target=riscv32", "-march=rv32im"],
    },
    Fixture {
        out: "refused_rv32imf.ll",
        src: "refused.c",
        flags: &["--target=riscv32", "-march=rv32imf"],
    },
    Fixture {
        out: "refused_dbg.ll",
        src: "refused.c",
        flags: &["--target=riscv32", "-march=rv32im", "-g"],
    },
    Fixture {
        out: "refused_x86_64.ll",
        src: "refused.c",
        flags: &["--target=x86_64-unknown-linux-gnu"],
    },
    Fixture {
        out: "arrays_rv32im.ll",
        src: "arrays.c",
        flags: &["--target=riscv32", "-march=rv32im"],
    },
    Fixture {
        out: "arrays_refused_rv32im.ll",
        src: "arrays_refused.c",
        flags: &["--target=riscv32", "-march=rv32im"],
    },
    Fixture {
        out: "structs_rv32im.ll",
        src: "structs.c",
        flags: &["--target=riscv32", "-march=rv32im"],
    },
    Fixture {
        out: "structs_refused_rv32im.ll",
        src: "structs_refused.c",
        flags: &["--target=riscv32", "-march=rv32im"],
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClangHost {
    Missing,
    Available { major: Option<u32> },
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Result<Self, String> {
        let dir =
            std::env::temp_dir().join(format!("recant-clang-ir-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let canon = std::fs::canonicalize(&dir).unwrap_or(dir);
        Ok(Self(canon))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(64);
    for b in recant_workloads::sha256::digest(bytes) {
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn marker(fixture: &Fixture, sha256: &str) -> String {
    let flags = fixture.flags.join(" ");
    format!(
        "; GENERATED from {SOURCE_DIR}/{} (sha256={sha256}, flags={flags}) by crates/recant-lift (recant-clang-ir); do not edit\n",
        fixture.src
    )
}

fn parse_clang_major(version_output: &str) -> Option<u32> {
    let first = version_output.lines().next()?;
    if first.starts_with("Apple ") {
        return None;
    }
    let (_, after) = first.split_once("clang version ")?;
    after.split(['.', '-', ' ']).next()?.parse().ok()
}

fn probe_clang(bin: &OsStr) -> ClangHost {
    let Ok(out) = Command::new(bin).arg("--version").output() else {
        return ClangHost::Missing;
    };
    if !out.status.success() {
        return ClangHost::Missing;
    }
    ClangHost::Available {
        major: parse_clang_major(&String::from_utf8_lossy(&out.stdout)),
    }
}

fn compile(bin: &OsStr, dir: &Path, fixture: &Fixture, tmp: &Path) -> Result<String, String> {
    let out = tmp.join(fixture.out);
    let mut cmd = Command::new(bin);
    cmd.current_dir(dir)
        .args(["-std=c99", "-O1", "-S", "-emit-llvm"])
        .args(fixture.flags);
    if fixture.flags.contains(&"-g") {
        cmd.arg("-fdebug-compilation-dir=.");
    }
    let output = cmd
        .arg(fixture.src)
        .arg("-o")
        .arg(&out)
        .output()
        .map_err(|e| format!("{}: {e}", Path::new(bin).display()))?;
    if !output.status.success() {
        return Err(format!(
            "clang failed on {} ({}): {}",
            fixture.src,
            fixture.flags.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    std::fs::read_to_string(&out).map_err(|e| format!("{}: {e}", out.display()))
}

fn check_marker_and_body(committed: &str, expected_marker: &str) -> Result<(), &'static str> {
    let expected_line = expected_marker.trim_end_matches('\n');
    let Some((first, body)) = committed.split_once('\n') else {
        return Err("missing marker or empty IR body");
    };
    if first != expected_line {
        return Err("marker/sha256/flags mismatch");
    }
    if body.trim().is_empty() {
        return Err("empty IR body");
    }
    Ok(())
}

fn run_dir(dir: &Path, check: bool, bin: &OsStr, host: ClangHost) -> Result<(), (u8, Vec<String>)> {
    let mut errors = Vec::new();
    let mut code = 1u8;
    let need_compile = match host {
        ClangHost::Missing => false,
        ClangHost::Available { major } => !check || major == Some(PINNED_CLANG_MAJOR),
    };
    let tmp = if need_compile {
        match TempDir::new(if check { "check" } else { "write" }) {
            Ok(t) => Some(t),
            Err(e) => return Err((2, vec![e])),
        }
    } else {
        None
    };

    for fixture in &FIXTURES {
        let src_path = dir.join(fixture.src);
        let out_path = dir.join(fixture.out);
        let src_bytes = match std::fs::read(&src_path) {
            Ok(b) => b,
            Err(e) => {
                errors.push(format!("{}: {e}", src_path.display()));
                code = 2;
                continue;
            }
        };
        let expected_marker = marker(fixture, &sha256_hex(&src_bytes));
        if check {
            let committed = match std::fs::read_to_string(&out_path) {
                Ok(s) => s,
                Err(e) => {
                    errors.push(format!(
                        "{} is stale ({e}): run scripts/generate/all.sh",
                        out_path.display()
                    ));
                    continue;
                }
            };
            if let Err(why) = check_marker_and_body(&committed, &expected_marker) {
                errors.push(format!(
                    "{} is stale ({why}): run scripts/generate/all.sh",
                    out_path.display()
                ));
                continue;
            }
            if let Some(tmp) = &tmp {
                match compile(bin, dir, fixture, tmp.path()) {
                    Err(e) => {
                        errors.push(e);
                        code = 2;
                    }
                    Ok(compiled) => {
                        if normalize_ir(&committed) != normalize_ir(&compiled) {
                            errors.push(format!(
                                "{} is stale (IR drifted from clang): run scripts/generate/all.sh",
                                out_path.display()
                            ));
                        }
                    }
                }
            }
        } else if let Some(tmp) = &tmp {
            match compile(bin, dir, fixture, tmp.path()) {
                Err(e) => {
                    errors.push(e);
                    code = 2;
                }
                Ok(compiled) => {
                    if let Err(e) = std::fs::write(&out_path, expected_marker + &compiled) {
                        errors.push(format!("{}: {e}", out_path.display()));
                        code = 2;
                    }
                }
            }
        } else {
            let freshness = std::fs::read_to_string(&out_path)
                .map_err(|e| e.to_string())
                .and_then(|committed| {
                    check_marker_and_body(&committed, &expected_marker).map_err(str::to_string)
                });
            if let Err(why) = freshness {
                errors.push(format!(
                    "{} is stale ({why}) and clang is not installed (install clang or set RECANT_CLANG)",
                    out_path.display()
                ));
            }
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err((code, errors))
    }
}

/// Generate (`check == false`) or verify (`check == true`) all nine committed
/// clang C99 LLVM IR fixtures in `dir` using `clang_bin()`.
pub fn run(dir: &Path, check: bool) -> Result<(), (u8, Vec<String>)> {
    let bin = clang_bin();
    let host = probe_clang(&bin);
    run_dir(dir, check, &bin, host)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy_fixtures(dst: &Path) {
        let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/clang_c99");
        for fixture in &FIXTURES {
            let c_dst = dst.join(fixture.src);
            if !c_dst.exists() {
                std::fs::copy(src_dir.join(fixture.src), &c_dst).expect("copy .c fixture");
            }
            std::fs::copy(src_dir.join(fixture.out), dst.join(fixture.out))
                .expect("copy .ll fixture");
        }
    }

    #[test]
    fn parse_clang_major_handles_banners() {
        assert_eq!(
            parse_clang_major("Ubuntu clang version 21.1.8 (6ubuntu1)\nTarget: x86_64"),
            Some(21)
        );
        assert_eq!(parse_clang_major("clang version 21.0.0\n"), Some(21));
        assert_eq!(parse_clang_major("Debian clang version 19.1.7\n"), Some(19));
        assert_eq!(parse_clang_major("Apple clang version 21.0.0\n"), None);
        assert_eq!(parse_clang_major("gcc (Ubuntu 14.2.0)\n"), None);
    }

    #[test]
    fn editing_c_source_byte_changes_sha256_and_fails_check() {
        let committed_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/clang_c99");
        let absent = OsStr::new("/nonexistent-clang");
        assert_eq!(
            run_dir(&committed_dir, true, absent, ClangHost::Missing),
            Ok(()),
            "committed fixtures must pass offline --check"
        );

        let tmp = TempDir::new("unit-drift").expect("temp dir");
        copy_fixtures(tmp.path());
        assert_eq!(
            run_dir(tmp.path(), true, absent, ClangHost::Missing),
            Ok(())
        );
        assert_eq!(
            run_dir(tmp.path(), false, absent, ClangHost::Missing),
            Ok(()),
            "write mode without clang must exit 0 when all markers are fresh"
        );

        let kernels_c = tmp.path().join("kernels.c");
        let orig = std::fs::read(&kernels_c).expect("read kernels.c");
        let mut edited = orig.clone();
        edited.push(b' ');
        assert_ne!(sha256_hex(&orig), sha256_hex(&edited));
        std::fs::write(&kernels_c, &edited).expect("write edited kernels.c");

        let (code, errs) = run_dir(tmp.path(), true, absent, ClangHost::Missing)
            .expect_err("1-byte edit to kernels.c must fail --check");
        assert_eq!(code, 1);
        assert!(
            errs.iter().any(|e| e.contains("kernels_rv32im.ll")),
            "expected kernels_rv32im.ll in errors: {errs:?}"
        );

        let (write_code, write_errs) = run_dir(tmp.path(), false, absent, ClangHost::Missing)
            .expect_err("stale write mode without clang must fail");
        assert_eq!(write_code, 1);
        assert!(
            write_errs
                .iter()
                .any(|e| e.contains("kernels_rv32im.ll") && e.contains("RECANT_CLANG")),
            "expected stale file and RECANT_CLANG in errors: {write_errs:?}"
        );

        // Restore kernels.c and verify empty IR body with valid marker still fails.
        std::fs::write(&kernels_c, &orig).expect("restore kernels.c");
        let empty_marker = marker(&FIXTURES[0], &sha256_hex(&orig));
        std::fs::write(tmp.path().join("kernels_rv32im.ll"), &empty_marker)
            .expect("write empty-body ll");
        let (_, empty_errs) = run_dir(tmp.path(), true, absent, ClangHost::Missing)
            .expect_err("empty IR body must fail --check");
        assert!(
            empty_errs
                .iter()
                .any(|e| e.contains("kernels_rv32im.ll") && e.contains("empty IR body")),
            "expected empty IR body error: {empty_errs:?}"
        );
    }
}
