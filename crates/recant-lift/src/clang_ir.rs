//! Committed C99/Clang LLVM IR fixture generator and drift checker
//! (`recant-clang-ir`, #869, #873, PLAYBOOK §4).
//!
//! Reads the single-source `.c` files under
//! `crates/recant-lift/tests/data/clang_c99/`, computes SHA-256 digests via
//! `recant_workloads::sha256::digest`, and writes or verifies all eleven
//! committed `.ll` fixtures with a line-1 Playbook §4 marker:
//!
//! `; GENERATED from crates/recant-lift/tests/data/clang_c99/<src> (sha256=<64-hex>, body_sha256=<64-hex>, flags=<flags>) by crates/recant-lift (recant-clang-ir); do not edit`

use crate::clang::clang_bin;
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Repo-relative directory of the single-source C99 fixture files.
const SOURCE_DIR: &str = "crates/recant-lift/tests/data/clang_c99";

/// Exact `clang --version` first line pinned for byte-for-byte reproduction.
const PINNED_CLANG_VERSION: &str = "Ubuntu clang version 21.1.8 (6ubuntu1)";

/// Shared base C99-to-LLVM-IR flags used by both `recant-clang-ir` and the
/// live parity tests.
pub const CLANG_BASE_FLAGS: [&str; 4] = ["-std=c99", "-O1", "-S", "-emit-llvm"];

struct Fixture {
    out: &'static str,
    src: &'static str,
    flags: &'static [&'static str],
}

const FIXTURES: [Fixture; 11] = [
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
    Fixture {
        out: "tables_rv32im.ll",
        src: "tables.c",
        flags: &["--target=riscv32", "-march=rv32im"],
    },
    Fixture {
        out: "tables_refused_rv32im.ll",
        src: "tables_refused.c",
        flags: &["--target=riscv32", "-march=rv32im"],
    },
];

#[derive(Debug, Clone, PartialEq, Eq)]
enum ClangHost {
    Missing,
    Pinned,
    Other(String),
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

fn marker(fixture: &Fixture, src_sha256: &str, body_sha256: &str) -> String {
    let flags = fixture.flags.join(" ");
    format!(
        "; GENERATED from {SOURCE_DIR}/{} (sha256={src_sha256}, body_sha256={body_sha256}, flags={flags}) by crates/recant-lift (recant-clang-ir); do not edit\n",
        fixture.src
    )
}

fn classify_clang_version(version_output: &str) -> ClangHost {
    let first = version_output.lines().next().unwrap_or("").trim();
    if first == PINNED_CLANG_VERSION {
        ClangHost::Pinned
    } else {
        ClangHost::Other(first.to_string())
    }
}

fn probe_clang(bin: &OsStr) -> ClangHost {
    let Ok(out) = Command::new(bin).arg("--version").output() else {
        return ClangHost::Missing;
    };
    if !out.status.success() {
        return ClangHost::Missing;
    }
    classify_clang_version(&String::from_utf8_lossy(&out.stdout))
}

fn compile(bin: &OsStr, dir: &Path, fixture: &Fixture, tmp: &Path) -> Result<String, String> {
    let out = tmp.join(fixture.out);
    let mut cmd = Command::new(bin);
    cmd.current_dir(dir)
        .args(CLANG_BASE_FLAGS)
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

fn check_marker_and_body(
    committed: &str,
    fixture: &Fixture,
    src_sha256: &str,
) -> Result<(), &'static str> {
    let Some((first, body)) = committed.split_once('\n') else {
        return Err("missing marker or empty IR body");
    };
    if body.trim().is_empty() {
        return Err("empty IR body");
    }
    let expected = marker(fixture, src_sha256, &sha256_hex(body.as_bytes()));
    if first != expected.trim_end_matches('\n') {
        return Err("marker/sha256/body_sha256/flags mismatch");
    }
    Ok(())
}

fn run_dir(
    dir: &Path,
    check: bool,
    bin: &OsStr,
    host: &ClangHost,
) -> Result<(), (u8, Vec<String>)> {
    let mut errors = Vec::new();
    let mut code = 1u8;
    let tmp = if matches!(host, ClangHost::Pinned) {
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
        let src_sha = sha256_hex(&src_bytes);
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
            if let Err(why) = check_marker_and_body(&committed, fixture, &src_sha) {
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
                        let expected =
                            marker(fixture, &src_sha, &sha256_hex(compiled.as_bytes())) + &compiled;
                        if committed != expected {
                            errors.push(format!(
                                "{} is stale (raw bytes drifted from {PINNED_CLANG_VERSION}): run scripts/generate/all.sh",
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
                    let expected =
                        marker(fixture, &src_sha, &sha256_hex(compiled.as_bytes())) + &compiled;
                    if let Err(e) = std::fs::write(&out_path, expected) {
                        errors.push(format!("{}: {e}", out_path.display()));
                        code = 2;
                    }
                }
            }
        } else {
            let freshness = std::fs::read_to_string(&out_path)
                .map_err(|e| e.to_string())
                .and_then(|committed| {
                    check_marker_and_body(&committed, fixture, &src_sha).map_err(str::to_string)
                });
            if let Err(why) = freshness {
                let host_desc = match host {
                    ClangHost::Missing => "clang is not installed".to_string(),
                    ClangHost::Other(v) => format!("found `{v}` instead"),
                    ClangHost::Pinned => unreachable!(),
                };
                errors.push(format!(
                    "{} is stale ({why}) and requires `{PINNED_CLANG_VERSION}` ({host_desc}; set RECANT_CLANG)",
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

/// Generate (`check == false`) or verify (`check == true`) all eleven committed
/// clang C99 LLVM IR fixtures in `dir` using `clang_bin()`.
pub fn run(dir: &Path, check: bool) -> Result<(), (u8, Vec<String>)> {
    let bin = clang_bin();
    let host = probe_clang(&bin);
    run_dir(dir, check, &bin, &host)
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
    fn classify_clang_version_pins_exact_identity() {
        assert_eq!(
            classify_clang_version("Ubuntu clang version 21.1.8 (6ubuntu1)\nTarget: x86_64"),
            ClangHost::Pinned
        );
        assert_eq!(
            classify_clang_version("Ubuntu clang version 21.1.9 (6ubuntu1)\n"),
            ClangHost::Other("Ubuntu clang version 21.1.9 (6ubuntu1)".into())
        );
        assert_eq!(
            classify_clang_version("clang version 21.1.8\n"),
            ClangHost::Other("clang version 21.1.8".into())
        );
        assert_eq!(
            classify_clang_version("Apple clang version 21.0.0\n"),
            ClangHost::Other("Apple clang version 21.0.0".into())
        );
    }

    #[test]
    fn offline_check_catches_source_and_body_edits_and_refuses_unpinned_write() {
        let committed_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/clang_c99");
        let absent = OsStr::new("/nonexistent-clang");
        assert_eq!(
            run_dir(&committed_dir, true, absent, &ClangHost::Missing),
            Ok(()),
            "committed fixtures must pass offline --check"
        );

        let tmp = TempDir::new("unit-drift").expect("temp dir");
        copy_fixtures(tmp.path());
        let other = ClangHost::Other("clang version 22.0.0".into());
        assert_eq!(
            run_dir(tmp.path(), true, absent, &ClangHost::Missing),
            Ok(())
        );
        assert_eq!(
            run_dir(tmp.path(), false, absent, &ClangHost::Missing),
            Ok(())
        );
        assert_eq!(run_dir(tmp.path(), false, absent, &other), Ok(()));

        // 1-byte edit to .c source fails both --check and write without pinned clang.
        let kernels_c = tmp.path().join("kernels.c");
        let orig_c = std::fs::read(&kernels_c).expect("read kernels.c");
        let mut edited_c = orig_c.clone();
        edited_c.push(b' ');
        std::fs::write(&kernels_c, &edited_c).expect("write edited kernels.c");

        let (code, errs) = run_dir(tmp.path(), true, absent, &ClangHost::Missing)
            .expect_err("1-byte edit to kernels.c must fail --check");
        assert_eq!(code, 1);
        assert!(
            errs.iter().any(|e| e.contains("kernels_rv32im.ll")),
            "{errs:?}"
        );

        let (w_code, w_errs) = run_dir(tmp.path(), false, absent, &other)
            .expect_err("unpinned clang must refuse stale write");
        assert_eq!(w_code, 1);
        assert!(
            w_errs
                .iter()
                .any(|e| e.contains("kernels_rv32im.ll") && e.contains("clang version 22.0.0")),
            "{w_errs:?}"
        );
        std::fs::write(&kernels_c, &orig_c).expect("restore kernels.c");

        // 1-byte edit to .ll body (e.g. source_filename or instruction) fails offline --check!
        let ll_path = tmp.path().join("kernels_rv32im.ll");
        let orig_ll = std::fs::read_to_string(&ll_path).expect("read kernels_rv32im.ll");
        let tampered_ll = orig_ll.replacen(
            "source_filename = \"kernels.c\"",
            "source_filename = \"tampered.c\"",
            1,
        );
        assert_ne!(orig_ll, tampered_ll);
        std::fs::write(&ll_path, &tampered_ll).expect("write tampered ll");
        let (_, body_errs) = run_dir(tmp.path(), true, absent, &ClangHost::Missing)
            .expect_err("tampered .ll body must fail offline --check");
        assert!(
            body_errs
                .iter()
                .any(|e| e.contains("kernels_rv32im.ll") && e.contains("body_sha256")),
            "{body_errs:?}"
        );

        // Empty body with matching source hash still fails.
        let empty_marker = marker(&FIXTURES[0], &sha256_hex(&orig_c), &sha256_hex(b""));
        std::fs::write(&ll_path, &empty_marker).expect("write empty-body ll");
        let (_, empty_errs) = run_dir(tmp.path(), true, absent, &ClangHost::Missing)
            .expect_err("empty IR body must fail --check");
        assert!(
            empty_errs
                .iter()
                .any(|e| e.contains("kernels_rv32im.ll") && e.contains("empty IR body")),
            "{empty_errs:?}"
        );
    }
}
