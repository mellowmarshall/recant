//! Authoritative C99 input-vector parser, native-reference harness runner, and
//! committed golden TSV generator / drift checker (#883, #51, #53, PLAYBOOK §4).
//!
//! Reads each suite's single-source `<src>.c` and authoritative `<suite>_inputs.tsv`
//! under `crates/recant-lift/tests/data/clang_c99/`, compiles the single-source C99
//! reference harness from [`crate::clang_golden_suites`] natively with pinned
//! `Ubuntu clang version 21.1.8 (6ubuntu1)` (`-std=c99 -O0 -Wall -Werror`),
//! executes it on the inputs, and emits or byte-for-byte verifies
//! `<suite>_golden.tsv` with a line-1 Playbook §4 marker:
//!
//! `# GENERATED from crates/recant-lift/tests/data/clang_c99/<src> + crates/recant-lift/tests/data/clang_c99/<inputs> (sha256=<64-hex>, inputs_sha256=<64-hex>, harness_sha256=<64-hex>, body_sha256=<64-hex>, clang=Ubuntu clang version 21.1.8 (6ubuntu1)) by crates/recant-lift (recant-clang-ir); do not edit`

use crate::clang_golden_suites::{GoldenSuite, NATIVE_CLANG_FLAGS};
use crate::clang_ir::{
    ClangHost, PINNED_CLANG_VERSION, SOURCE_DIR, TempDir, require_pinned_clang, sha256_hex,
};
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// One authoritative input vector `(name, args, mem)` from `<suite>_inputs.tsv`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputRow {
    /// C kernel function name.
    pub name: String,
    /// Scalar input words passed to the kernel.
    pub args: Vec<u32>,
    /// Memory input words passed to the kernel.
    pub mem: Vec<u32>,
}

/// Parse `-` (empty) or comma-separated ASCII hex `u32` words.
pub fn parse_hex_words(s: &str) -> Result<Vec<u32>, String> {
    if s == "-" {
        return Ok(Vec::new());
    }
    if s.is_empty() {
        return Err("empty hex word list".into());
    }
    let mut out = Vec::new();
    for w in s.split(',') {
        if w.is_empty() || w.len() > 8 || !w.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("invalid hex word `{w}`"));
        }
        let v = u32::from_str_radix(w, 16).map_err(|e| format!("invalid hex word `{w}`: {e}"))?;
        out.push(v);
    }
    Ok(out)
}

fn format_words(words: &[u32]) -> String {
    if words.is_empty() {
        return "-".into();
    }
    let mut out = String::with_capacity(words.len() * 9 - 1);
    for (i, w) in words.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "{w:08x}");
    }
    out
}

/// Parse authoritative 3-column (`name\targs\tmem`) input TSV rows.
pub fn parse_inputs(tsv: &str, max_words: usize) -> Result<Vec<InputRow>, String> {
    let mut rows = Vec::new();
    for (idx, line) in tsv.lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let line_no = idx + 1;
        let parts: Vec<&str> = line.split('\t').collect();
        let [name, args_s, mem_s] = parts.as_slice() else {
            return Err(format!(
                "line {line_no}: expected 3 tab-separated columns, got {}",
                parts.len()
            ));
        };
        if name.is_empty()
            || name.len() > 63
            || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err(format!("line {line_no}: invalid kernel name `{name}`"));
        }
        let args = parse_hex_words(args_s).map_err(|e| format!("line {line_no} args: {e}"))?;
        let mem = parse_hex_words(mem_s).map_err(|e| format!("line {line_no} mem: {e}"))?;
        if args.len() + mem.len() > max_words {
            return Err(format!(
                "line {line_no}: {} input words exceed harness width {max_words}",
                args.len() + mem.len()
            ));
        }
        rows.push(InputRow {
            name: (*name).to_string(),
            args,
            mem,
        });
    }
    if rows.is_empty() {
        return Err("empty input vector table".into());
    }
    Ok(rows)
}

/// Compile `suite`'s single-source C99 native harness against `src_dir/<src>.c`
/// inside `work_dir` using `bin` and [`NATIVE_CLANG_FLAGS`].
pub fn compile_harness(
    bin: &OsStr,
    src_dir: &Path,
    suite: &GoldenSuite,
    work_dir: &Path,
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(work_dir).map_err(|e| format!("{}: {e}", work_dir.display()))?;
    let src_path = src_dir.join(suite.src);
    let src_bytes = std::fs::read(&src_path).map_err(|e| format!("{}: {e}", src_path.display()))?;
    let staged_src = work_dir.join(suite.src);
    std::fs::write(&staged_src, src_bytes).map_err(|e| format!("{}: {e}", staged_src.display()))?;
    let harness_c = work_dir.join("harness.c");
    std::fs::write(&harness_c, suite.harness)
        .map_err(|e| format!("{}: {e}", harness_c.display()))?;
    let exe = work_dir.join("harness");
    let output = Command::new(bin)
        .current_dir(work_dir)
        .args(NATIVE_CLANG_FLAGS)
        .arg("harness.c")
        .arg("-o")
        .arg(&exe)
        .output()
        .map_err(|e| format!("{}: {e}", Path::new(bin).display()))?;
    if !output.status.success() {
        return Err(format!(
            "clang native harness failed on {}: {}",
            suite.src,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(exe)
}

/// Execute compiled native harness `exe` on `rows` (each padded to `width` hex
/// words) and return validated `(rets_tsv, stored_tsv)` column pairs.
pub fn exec_harness(
    exe: &Path,
    rows: &[InputRow],
    width: usize,
) -> Result<Vec<(String, String)>, String> {
    let mut input = String::new();
    for row in rows {
        if row.args.len() + row.mem.len() > width {
            return Err(format!(
                "{}: {} words exceed harness width {width}",
                row.name,
                row.args.len() + row.mem.len()
            ));
        }
        input.push_str(&row.name);
        let pad = width - row.args.len() - row.mem.len();
        for &v in row.args.iter().chain(&row.mem) {
            let _ = write!(input, " {v:x}");
        }
        for _ in 0..pad {
            input.push_str(" 0");
        }
        input.push('\n');
    }
    let in_dir = TempDir::new("golden-in")?;
    let in_path = in_dir.path().join("stdin.txt");
    std::fs::write(&in_path, input.as_bytes())
        .map_err(|e| format!("{}: {e}", in_path.display()))?;
    let in_file =
        std::fs::File::open(&in_path).map_err(|e| format!("{}: {e}", in_path.display()))?;
    let out = Command::new(exe)
        .stdin(Stdio::from(in_file))
        .output()
        .map_err(|e| format!("{}: {e}", exe.display()))?;
    if !out.status.success() {
        return Err(format!(
            "native harness {} failed: {}",
            exe.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let stdout =
        String::from_utf8(out.stdout).map_err(|e| format!("non-utf8 harness output: {e}"))?;
    let lines: Vec<&str> = stdout.lines().collect();
    if lines.len() != rows.len() {
        return Err(format!(
            "harness produced {} output lines for {} input rows",
            lines.len(),
            rows.len()
        ));
    }
    let mut parsed = Vec::with_capacity(lines.len());
    for (idx, line) in lines.into_iter().enumerate() {
        let parts: Vec<&str> = line.split('\t').collect();
        let [rets, stored] = parts.as_slice() else {
            return Err(format!(
                "harness output line {}: expected 2 columns, got {}",
                idx + 1,
                parts.len()
            ));
        };
        let _ = parse_hex_words(rets)
            .map_err(|e| format!("harness output line {} rets: {e}", idx + 1))?;
        let _ = parse_hex_words(stored)
            .map_err(|e| format!("harness output line {} stored: {e}", idx + 1))?;
        parsed.push(((*rets).to_string(), (*stored).to_string()));
    }
    Ok(parsed)
}

fn generate_body(
    bin: &OsStr,
    dir: &Path,
    suite: &GoldenSuite,
    inputs_text: &str,
    tmp: &Path,
) -> Result<String, String> {
    let rows = parse_inputs(inputs_text, suite.width)
        .map_err(|e| format!("{}: {e}", dir.join(suite.inputs).display()))?;
    let exe = compile_harness(bin, dir, suite, &tmp.join(suite.name))?;
    let outputs = exec_harness(&exe, &rows, suite.width)?;
    let mut body = String::new();
    for (row, (rets, stored)) in rows.iter().zip(outputs) {
        let _ = writeln!(
            body,
            "{}\t{}\t{}\t{rets}\t{stored}",
            row.name,
            format_words(&row.args),
            format_words(&row.mem)
        );
    }
    Ok(body)
}

fn marker(suite: &GoldenSuite, src_sha256: &str, inputs_sha256: &str, body_sha256: &str) -> String {
    let harness_sha256 = sha256_hex(suite.harness.as_bytes());
    format!(
        "# GENERATED from {SOURCE_DIR}/{} + {SOURCE_DIR}/{} (sha256={src_sha256}, inputs_sha256={inputs_sha256}, harness_sha256={harness_sha256}, body_sha256={body_sha256}, clang={PINNED_CLANG_VERSION}) by crates/recant-lift (recant-clang-ir); do not edit\n",
        suite.src, suite.inputs
    )
}

fn check_marker_and_body(
    committed: &str,
    suite: &GoldenSuite,
    src_sha256: &str,
    inputs_sha256: &str,
) -> Result<(), &'static str> {
    let Some((first, body)) = committed.split_once('\n') else {
        return Err("missing marker or empty golden TSV body");
    };
    if body.trim().is_empty() {
        return Err("empty golden TSV body");
    }
    let expected = marker(
        suite,
        src_sha256,
        inputs_sha256,
        &sha256_hex(body.as_bytes()),
    );
    if first != expected.trim_end_matches('\n') {
        return Err("marker/sha256/inputs_sha256/harness_sha256/body_sha256/clang mismatch");
    }
    Ok(())
}

fn stale(out_path: &Path, why: impl std::fmt::Display) -> (u8, String) {
    (
        1,
        format!(
            "{} is stale ({why}): run scripts/generate/all.sh",
            out_path.display()
        ),
    )
}

fn run_suite(
    dir: &Path,
    suite: &GoldenSuite,
    check: bool,
    bin: &OsStr,
    tmp: &Path,
) -> Result<(), (u8, String)> {
    let src_path = dir.join(suite.src);
    let inputs_path = dir.join(suite.inputs);
    let out_path = dir.join(suite.out);
    let src_bytes =
        std::fs::read(&src_path).map_err(|e| (2, format!("{}: {e}", src_path.display())))?;
    let inputs_text = std::fs::read_to_string(&inputs_path)
        .map_err(|e| (2, format!("{}: {e}", inputs_path.display())))?;
    let src_sha = sha256_hex(&src_bytes);
    let inputs_sha = sha256_hex(inputs_text.as_bytes());
    let committed = if check {
        let s = std::fs::read_to_string(&out_path).map_err(|e| stale(&out_path, e))?;
        check_marker_and_body(&s, suite, &src_sha, &inputs_sha)
            .map_err(|why| stale(&out_path, why))?;
        Some(s)
    } else {
        None
    };
    let body = generate_body(bin, dir, suite, &inputs_text, tmp).map_err(|e| (2, e))?;
    let expected = marker(suite, &src_sha, &inputs_sha, &sha256_hex(body.as_bytes())) + &body;
    if let Some(committed) = committed {
        if committed != expected {
            return Err(stale(
                &out_path,
                format_args!("raw bytes drifted from {PINNED_CLANG_VERSION}"),
            ));
        }
    } else {
        std::fs::write(&out_path, expected)
            .map_err(|e| (2, format!("{}: {e}", out_path.display())))?;
    }
    Ok(())
}

/// Generate (`check == false`) or byte-for-byte verify (`check == true`) the
/// selected C99 native golden TSV `suites` in `dir`. Unconditionally requires
/// pinned [`PINNED_CLANG_VERSION`] (fails closed on missing or other versions).
pub(crate) fn run_suites(
    dir: &Path,
    suites: &[&GoldenSuite],
    check: bool,
    bin: &OsStr,
    host: &ClangHost,
) -> Result<(), (u8, Vec<String>)> {
    require_pinned_clang(bin, host)?;
    if suites.is_empty() {
        return Ok(());
    }
    let tmp = TempDir::new(if check {
        "golden-check"
    } else {
        "golden-write"
    })
    .map_err(|e| (2u8, vec![e]))?;
    let mut errors = Vec::new();
    let mut code = 1u8;

    let results: Vec<Result<(), (u8, String)>> = recant_meter::par::each(suites, |&suite| {
        run_suite(dir, suite, check, bin, tmp.path())
    });
    for res in results {
        if let Err((s_code, err)) = res {
            code = code.max(s_code);
            errors.push(err);
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err((code, errors))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clang::clang_bin;
    use crate::clang_golden_suites::ARRAYS_SUITE;
    use crate::clang_ir::probe_clang;

    fn copy_suite(dst: &Path, suite: &GoldenSuite) {
        let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/clang_c99");
        for f in [suite.src, suite.inputs, suite.out] {
            std::fs::copy(src_dir.join(f), dst.join(f)).expect("copy golden fixture");
        }
    }

    #[test]
    fn parse_inputs_rejects_malformed_rows() {
        assert!(parse_inputs("# comment only\n\n", 9).is_err());
        assert!(parse_inputs("dot4\t-\n", 9).is_err());
        assert!(parse_inputs("dot4\t-\t1,2\textra\n", 9).is_err());
        assert!(parse_inputs("dot4\t+1\t-\n", 9).is_err());
        assert!(parse_inputs("dot4\t-\t1,2,3,4\n", 3).is_err());
        let ok = parse_inputs("# hdr\ndot4\t-\t00000001,deadbeef\n", 9).expect("valid");
        assert_eq!(ok.len(), 1);
        assert_eq!(ok[0].mem, vec![1, 0xdead_beef]);
    }

    #[test]
    fn offline_marker_check_catches_tampered_body_inputs_and_marker() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/clang_c99");
        let src_sha = sha256_hex(&std::fs::read(dir.join(ARRAYS_SUITE.src)).expect("src"));
        let inp_bytes = std::fs::read(dir.join(ARRAYS_SUITE.inputs)).expect("inputs");
        let inp_sha = sha256_hex(&inp_bytes);
        let committed = std::fs::read_to_string(dir.join(ARRAYS_SUITE.out)).expect("golden");
        assert_eq!(
            check_marker_and_body(&committed, &ARRAYS_SUITE, &src_sha, &inp_sha),
            Ok(())
        );
        let (first, body) = committed.split_once('\n').expect("lines");
        let tampered_body = format!("{first}\n{}", body.replacen("18a2c2bb", "18a2c2bc", 1));
        assert!(check_marker_and_body(&tampered_body, &ARRAYS_SUITE, &src_sha, &inp_sha).is_err());
        let mut edited_inp = inp_bytes;
        edited_inp.push(b' ');
        assert!(
            check_marker_and_body(
                &committed,
                &ARRAYS_SUITE,
                &src_sha,
                &sha256_hex(&edited_inp)
            )
            .is_err()
        );
        assert!(
            check_marker_and_body(
                &committed.replacen("21.1.8", "21.1.9", 1),
                &ARRAYS_SUITE,
                &src_sha,
                &inp_sha
            )
            .is_err()
        );
        let empty = marker(&ARRAYS_SUITE, &src_sha, &inp_sha, &sha256_hex(b""));
        assert_eq!(
            check_marker_and_body(&empty, &ARRAYS_SUITE, &src_sha, &inp_sha),
            Err("empty golden TSV body")
        );
    }

    #[test]
    fn exec_harness_handles_large_io_without_pipe_deadlock() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/clang_c99");
        let bin = clang_bin();
        assert_eq!(probe_clang(&bin), ClangHost::Pinned);
        let tmp = TempDir::new("golden-large-io").expect("temp dir");
        let exe = compile_harness(&bin, &dir, &ARRAYS_SUITE, tmp.path()).expect("compile");
        const COUNT: u32 = 4096;
        let rows: Vec<InputRow> = (0..COUNT)
            .map(|i| InputRow {
                name: "rev4".into(),
                args: Vec::new(),
                mem: vec![
                    0x1000_0000 | i,
                    0x2000_0000 | i,
                    0x3000_0000 | i,
                    0x4000_0000 | i,
                ],
            })
            .collect();
        // 4,096 rev4 rows exceed 200 KiB stdin and 150 KiB stdout (>2x Linux 64 KiB pipe buffer).
        let out = exec_harness(&exe, &rows, ARRAYS_SUITE.width).expect("exec large table");
        assert_eq!(out.len(), COUNT as usize);
        let out_bytes: usize = out.iter().map(|(r, s)| r.len() + s.len() + 2).sum();
        assert!(out_bytes > 128 * 1024, "stdout {out_bytes} <= 128 KiB");
        for (i, (rets, stored)) in out.iter().enumerate() {
            let w = i as u32;
            assert_eq!(rets, "-");
            assert_eq!(
                stored,
                &format!(
                    "{:08x},{:08x},{:08x},{:08x}",
                    0x4000_0000 | w,
                    0x3000_0000 | w,
                    0x2000_0000 | w,
                    0x1000_0000 | w
                )
            );
        }
    }

    #[test]
    fn unpinned_clang_fails_closed_and_live_clang_catches_tampering() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/clang_c99");
        let absent = OsStr::new("/nonexistent-clang");
        let other = ClangHost::Other("clang version 22.0.0".into());
        let suite = [&ARRAYS_SUITE];
        for (check, host) in [
            (true, &ClangHost::Missing),
            (false, &ClangHost::Missing),
            (true, &other),
            (false, &other),
        ] {
            let (code, errs) =
                run_suites(&dir, &suite, check, absent, host).expect_err("must fail closed");
            assert_eq!(code, 2, "{errs:?}");
        }

        let bin = clang_bin();
        assert_eq!(probe_clang(&bin), ClangHost::Pinned);
        let tmp = TempDir::new("golden-live-unit").expect("temp dir");
        copy_suite(tmp.path(), &ARRAYS_SUITE);

        let assert_drift = |want: &str| {
            let (code, errs) =
                run_suites(tmp.path(), &suite, true, &bin, &ClangHost::Pinned).expect_err(want);
            assert_eq!(code, 1);
            assert!(
                errs.iter()
                    .any(|e| e.contains("arrays_golden.tsv") && e.contains(want)),
                "{errs:?}"
            );
        };

        let out_path = tmp.path().join(ARRAYS_SUITE.out);
        let orig_out = std::fs::read_to_string(&out_path).expect("read out");
        let tampered = orig_out.replacen("18a2c2bb", "18a2c2bc", 1);
        assert_ne!(orig_out, tampered);
        std::fs::write(&out_path, &tampered).expect("write tampered");
        assert_drift("body_sha256");

        // Forged body + forged matching body_sha256 still fails live native clang!
        let src_sha = sha256_hex(&std::fs::read(tmp.path().join(ARRAYS_SUITE.src)).expect("src"));
        let inp_sha =
            sha256_hex(&std::fs::read(tmp.path().join(ARRAYS_SUITE.inputs)).expect("inputs"));
        let (_, tampered_body) = tampered.split_once('\n').expect("body");
        let forged = marker(
            &ARRAYS_SUITE,
            &src_sha,
            &inp_sha,
            &sha256_hex(tampered_body.as_bytes()),
        ) + tampered_body;
        std::fs::write(&out_path, &forged).expect("write forged");
        assert_drift("raw bytes drifted");

        std::fs::write(&out_path, orig_out.replacen("21.1.8", "21.1.9", 1)).expect("bad marker");
        assert_drift("marker");
        std::fs::write(&out_path, &orig_out).expect("restore out");

        let inp_path = tmp.path().join(ARRAYS_SUITE.inputs);
        let orig_inp = std::fs::read(&inp_path).expect("read inputs");
        let mut edited_inp = orig_inp.clone();
        edited_inp.push(b' ');
        std::fs::write(&inp_path, &edited_inp).expect("write edited inputs");
        assert_drift("inputs_sha256");
        std::fs::write(&inp_path, &orig_inp).expect("restore inputs");

        std::fs::write(&out_path, "stale\n").expect("corrupt out");
        assert_eq!(
            run_suites(tmp.path(), &suite, false, &bin, &ClangHost::Pinned),
            Ok(())
        );
        assert_eq!(std::fs::read_to_string(&out_path).expect("read"), orig_out);
    }
}
