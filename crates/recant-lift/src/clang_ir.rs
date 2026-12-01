//! Committed C99/Clang LLVM IR and native golden TSV fixture generator and
//! drift checker (`recant-clang-ir`, #869, #873, #883, #910, PLAYBOOK §4).
//!
//! Reads the single-source `.c` and authoritative `*_inputs.tsv` files under
//! `crates/recant-lift/tests/data/clang_c99/`, requires exact pinned
//! `Ubuntu clang version 21.1.8 (6ubuntu1)` unconditionally in both write and
//! `--check` modes (failing closed if clang is missing or any other version),
//! and emits or byte-for-byte verifies all fifteen committed `.ll` fixtures and
//! all five committed `*_golden.tsv` fixtures with line-1 Playbook §4 markers:
//!
//! `; GENERATED from crates/recant-lift/tests/data/clang_c99/<src> (sha256=<64-hex>, body_sha256=<64-hex>, flags=<flags>) by crates/recant-lift (recant-clang-ir); do not edit`

use crate::clang::clang_bin;
use crate::clang_golden_suites::{GoldenSuite, SUITES};
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Repo-relative directory of the single-source C99 fixture files.
pub(crate) const SOURCE_DIR: &str = "crates/recant-lift/tests/data/clang_c99";

/// Exact `clang --version` first line pinned for byte-for-byte reproduction.
pub(crate) const PINNED_CLANG_VERSION: &str = "Ubuntu clang version 21.1.8 (6ubuntu1)";

/// Shared base C99-to-LLVM-IR flags used by both `recant-clang-ir` and the
/// live parity tests.
pub const CLANG_BASE_FLAGS: [&str; 4] = ["-std=c99", "-O1", "-S", "-emit-llvm"];

struct Fixture {
    out: &'static str,
    src: &'static str,
    flags: &'static [&'static str],
}

const FIXTURES: [Fixture; 15] = [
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
    Fixture {
        out: "loops_rv32im.ll",
        src: "loops.c",
        flags: &["--target=riscv32", "-march=rv32im"],
    },
    Fixture {
        out: "loops_refused_rv32im.ll",
        src: "loops_refused.c",
        flags: &["--target=riscv32", "-march=rv32im"],
    },
    Fixture {
        out: "scalars_rv32im.ll",
        src: "scalars.c",
        flags: &["--target=riscv32", "-march=rv32im"],
    },
    Fixture {
        out: "scalars_refused_rv32im.ll",
        src: "scalars_refused.c",
        flags: &["--target=riscv32", "-march=rv32im"],
    },
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ClangHost {
    Missing,
    Pinned,
    Other(String),
}

pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(tag: &str) -> Result<Self, String> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let seq = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "recant-clang-ir-{}-{seq}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let canon = std::fs::canonicalize(&dir).unwrap_or(dir);
        Ok(Self(canon))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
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

pub(crate) fn probe_clang(bin: &OsStr) -> ClangHost {
    let Ok(out) = Command::new(bin).arg("--version").output() else {
        return ClangHost::Missing;
    };
    if !out.status.success() {
        return ClangHost::Missing;
    }
    classify_clang_version(&String::from_utf8_lossy(&out.stdout))
}

pub(crate) fn require_pinned_clang(bin: &OsStr, host: &ClangHost) -> Result<(), (u8, Vec<String>)> {
    match host {
        ClangHost::Pinned => Ok(()),
        ClangHost::Missing => Err((
            2,
            vec![format!(
                "recant-clang-ir requires `{PINNED_CLANG_VERSION}`, but `{}` is not installed (set RECANT_CLANG)",
                Path::new(bin).display()
            )],
        )),
        ClangHost::Other(v) => Err((
            2,
            vec![format!(
                "recant-clang-ir requires `{PINNED_CLANG_VERSION}`, found `{v}` (set RECANT_CLANG)"
            )],
        )),
    }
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

fn run_fixture(
    dir: &Path,
    fixture: &Fixture,
    check: bool,
    bin: &OsStr,
    tmp: &Path,
) -> Result<(), (u8, String)> {
    let src_path = dir.join(fixture.src);
    let out_path = dir.join(fixture.out);
    let src_bytes =
        std::fs::read(&src_path).map_err(|e| (2u8, format!("{}: {e}", src_path.display())))?;
    let src_sha = sha256_hex(&src_bytes);
    if check {
        let committed = std::fs::read_to_string(&out_path).map_err(|e| {
            (
                1u8,
                format!(
                    "{} is stale ({e}): run scripts/generate/all.sh",
                    out_path.display()
                ),
            )
        })?;
        check_marker_and_body(&committed, fixture, &src_sha).map_err(|why| {
            (
                1u8,
                format!(
                    "{} is stale ({why}): run scripts/generate/all.sh",
                    out_path.display()
                ),
            )
        })?;
        let compiled = compile(bin, dir, fixture, tmp).map_err(|e| (2u8, e))?;
        let expected = marker(fixture, &src_sha, &sha256_hex(compiled.as_bytes())) + &compiled;
        if committed != expected {
            return Err((
                1u8,
                format!(
                    "{} is stale (raw bytes drifted from {PINNED_CLANG_VERSION}): run scripts/generate/all.sh",
                    out_path.display()
                ),
            ));
        }
    } else {
        let compiled = compile(bin, dir, fixture, tmp).map_err(|e| (2u8, e))?;
        let expected = marker(fixture, &src_sha, &sha256_hex(compiled.as_bytes())) + &compiled;
        std::fs::write(&out_path, expected)
            .map_err(|e| (2u8, format!("{}: {e}", out_path.display())))?;
    }
    Ok(())
}

fn run_selection(
    dir: &Path,
    fixtures: &[Fixture],
    suites: &[&GoldenSuite],
    check: bool,
    bin: &OsStr,
    host: &ClangHost,
) -> Result<(), (u8, Vec<String>)> {
    require_pinned_clang(bin, host)?;
    let mut errors = Vec::new();
    let mut code = 1u8;

    let fx_tmp = if fixtures.is_empty() {
        None
    } else {
        Some(TempDir::new(if check { "check" } else { "write" }).map_err(|e| (2u8, vec![e]))?)
    };
    enum Task<'a> {
        Suites,
        Fixture(&'a Fixture),
    }
    enum Out {
        Suites(Result<(), (u8, Vec<String>)>),
        Fixture(Result<(), (u8, String)>),
    }
    let mut tasks = Vec::with_capacity(fixtures.len() + 1);
    if fx_tmp.is_some() {
        tasks.extend(fixtures.iter().map(Task::Fixture));
    }
    tasks.push(Task::Suites);
    let fx_path = fx_tmp.as_ref().map(|t| t.path());
    let done = recant_meter::par::each(&tasks, |task| match task {
        Task::Suites => Out::Suites(crate::clang_golden::run_suites(
            dir, suites, check, bin, host,
        )),
        Task::Fixture(fixture) => Out::Fixture(run_fixture(
            dir,
            fixture,
            check,
            bin,
            fx_path.expect("fx_tmp exists when fixtures non-empty"),
        )),
    });
    for item in done {
        match item {
            Out::Fixture(Err((c, err))) => {
                code = code.max(c);
                errors.push(err);
            }
            Out::Suites(Err((g_code, g_errs))) => {
                code = code.max(g_code);
                errors.extend(g_errs);
            }
            Out::Fixture(Ok(())) | Out::Suites(Ok(())) => {}
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err((code, errors))
    }
}

/// Generate (`check == false`) or byte-for-byte verify (`check == true`) all
/// fifteen committed `.ll` fixtures and all five committed `*_golden.tsv`
/// fixtures in `dir` using `clang_bin()`. Unconditionally fails closed if
/// pinned `Ubuntu clang version 21.1.8 (6ubuntu1)` is absent.
pub fn run(dir: &Path, check: bool) -> Result<(), (u8, Vec<String>)> {
    let bin = clang_bin();
    let host = probe_clang(&bin);
    run_selection(dir, &FIXTURES, &SUITES, check, &bin, &host)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clang_golden_suites::TABLES_SUITE;

    fn copy_fixture(dst: &Path, fixture: &Fixture) {
        let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/clang_c99");
        std::fs::copy(src_dir.join(fixture.src), dst.join(fixture.src)).expect("copy .c fixture");
        std::fs::copy(src_dir.join(fixture.out), dst.join(fixture.out)).expect("copy .ll fixture");
    }

    fn copy_suite(dst: &Path, suite: &GoldenSuite) {
        let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/clang_c99");
        for f in [suite.src, suite.inputs, suite.out] {
            std::fs::copy(src_dir.join(f), dst.join(f)).expect("copy golden fixture");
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
    fn missing_or_unpinned_clang_fails_closed_in_check_and_write_modes() {
        let committed_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/clang_c99");
        let absent = OsStr::new("/nonexistent-clang");
        let other = ClangHost::Other("clang version 22.0.0".into());

        for check in [true, false] {
            let (code, errs) = run_selection(
                &committed_dir,
                &FIXTURES,
                &SUITES,
                check,
                absent,
                &ClangHost::Missing,
            )
            .expect_err("missing clang must fail closed");
            assert_eq!(code, 2);
            assert!(
                errs.iter()
                    .any(|e| e.contains(PINNED_CLANG_VERSION) && e.contains("not installed")),
                "{errs:?}"
            );

            let (o_code, o_errs) =
                run_selection(&committed_dir, &FIXTURES, &SUITES, check, absent, &other)
                    .expect_err("other clang version must fail closed");
            assert_eq!(o_code, 2);
            assert!(
                o_errs
                    .iter()
                    .any(|e| e.contains(PINNED_CLANG_VERSION) && e.contains("clang version 22.0.0")),
                "{o_errs:?}"
            );
        }
    }

    #[test]
    fn pinned_clang_check_catches_source_ir_and_golden_drift() {
        let committed_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/clang_c99");
        let bin = clang_bin();
        assert_eq!(
            probe_clang(&bin),
            ClangHost::Pinned,
            "host must provide {PINNED_CLANG_VERSION}"
        );
        // Single complete generation check across all 13 .ll and 4 *_golden.tsv fixtures.
        assert_eq!(
            run_selection(
                &committed_dir,
                &FIXTURES,
                &SUITES,
                true,
                &bin,
                &ClangHost::Pinned
            ),
            Ok(()),
            "committed .ll and *_golden.tsv fixtures must pass live pinned --check"
        );

        // Scope each single-file mutation to its affected fixture or suite only (PLAYBOOK §15).
        let tmp = TempDir::new("unit-drift").expect("temp dir");
        let one_ir = &FIXTURES[..1];
        let one_suite = [&TABLES_SUITE];
        copy_fixture(tmp.path(), &FIXTURES[0]);
        copy_suite(tmp.path(), &TABLES_SUITE);
        let assert_drift =
            |fixtures: &[Fixture], suites: &[&GoldenSuite], file: &str, want: &str| {
                let (code, errs) =
                    run_selection(tmp.path(), fixtures, suites, true, &bin, &ClangHost::Pinned)
                        .expect_err(want);
                assert_eq!(code, 1);
                assert!(
                    errs.iter().any(|e| e.contains(file) && e.contains(want)),
                    "{errs:?}"
                );
            };

        // 1-byte edit to .c source fails --check on its affected .ll fixture only.
        let kernels_c = tmp.path().join("kernels.c");
        let orig_c = std::fs::read(&kernels_c).expect("read kernels.c");
        let mut edited_c = orig_c.clone();
        edited_c.push(b' ');
        std::fs::write(&kernels_c, &edited_c).expect("write edited kernels.c");
        assert_drift(one_ir, &[], "kernels_rv32im.ll", "sha256");
        std::fs::write(&kernels_c, &orig_c).expect("restore kernels.c");

        // 1-byte edit to .ll body, bad marker header, empty body, and forged digest.
        let ll_path = tmp.path().join("kernels_rv32im.ll");
        let orig_ll = std::fs::read_to_string(&ll_path).expect("read kernels_rv32im.ll");
        let tampered_ll = orig_ll.replacen(
            "source_filename = \"kernels.c\"",
            "source_filename = \"tampered.c\"",
            1,
        );
        assert_ne!(orig_ll, tampered_ll);
        std::fs::write(&ll_path, &tampered_ll).expect("write tampered ll");
        assert_drift(one_ir, &[], "kernels_rv32im.ll", "body_sha256");

        let bad_hdr = orig_ll.replacen("-march=rv32im)", "-march=rv32i)", 1);
        assert_ne!(orig_ll, bad_hdr);
        std::fs::write(&ll_path, &bad_hdr).expect("write bad marker ll");
        assert_drift(one_ir, &[], "kernels_rv32im.ll", "marker");

        let empty_marker = marker(&FIXTURES[0], &sha256_hex(&orig_c), &sha256_hex(b""));
        std::fs::write(&ll_path, &empty_marker).expect("write empty-body ll");
        assert_drift(one_ir, &[], "kernels_rv32im.ll", "empty IR body");

        let (_, tampered_body) = tampered_ll.split_once('\n').expect("body");
        let forged_ll = marker(
            &FIXTURES[0],
            &sha256_hex(&orig_c),
            &sha256_hex(tampered_body.as_bytes()),
        ) + tampered_body;
        std::fs::write(&ll_path, &forged_ll).expect("write forged ll");
        assert_drift(one_ir, &[], "kernels_rv32im.ll", "raw bytes drifted");

        // Tampered golden TSV body and bad golden marker fail end-to-end on their suite only.
        let golden_path = tmp.path().join("tables_golden.tsv");
        let orig_golden = std::fs::read_to_string(&golden_path).expect("read tables_golden.tsv");
        let tampered_golden = orig_golden.replacen("651f2550", "651f2551", 1);
        assert_ne!(orig_golden, tampered_golden);
        std::fs::write(&golden_path, &tampered_golden).expect("write tampered tables_golden.tsv");
        assert_drift(&[], &one_suite, "tables_golden.tsv", "body_sha256");

        let bad_golden_hdr = orig_golden.replacen("21.1.8", "21.1.9", 1);
        assert_ne!(orig_golden, bad_golden_hdr);
        std::fs::write(&golden_path, &bad_golden_hdr).expect("write bad golden marker");
        assert_drift(&[], &one_suite, "tables_golden.tsv", "marker");
    }
}
