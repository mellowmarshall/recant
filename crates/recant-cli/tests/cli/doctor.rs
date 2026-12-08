use crate::tiers::root;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

pub(crate) const RECANT: &str = env!("CARGO_BIN_EXE_recant");
const COMPANIONS: [&str; 3] = ["recant-fmt", "recant-lsp", "recant-emu"];

static NEXT: AtomicUsize = AtomicUsize::new(0);

pub(crate) struct Dir(PathBuf);

impl Dir {
    pub(crate) fn new() -> Self {
        let base = std::env::temp_dir();
        loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = base.join(format!("recant-doctor-{}-{n}", std::process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("create {}: {e}", dir.display()),
            }
        }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.path());
    }
}

pub(crate) fn doctor(
    recant: &Path,
    cwd: &Path,
    path: &Path,
    tools: &Path,
    flags: &[&str],
) -> Output {
    Command::new(recant)
        .arg("doctor")
        .args(flags)
        .current_dir(cwd)
        .env("PATH", path)
        .env("RECANT_TOOLS", tools)
        .env_remove("RECANT_CLANG")
        .output()
        .expect("run recant doctor")
}

fn checked(command: &mut Command) -> Output {
    let out = command.output().expect("run command");
    assert!(out.status.success(), "{command:?}: {out:?}");
    out
}

fn report(output: Output, status: &str, script: &str, args: &[&Path]) {
    let code = if status == "ok" { 0 } else { 1 };
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let verify = format!(
        r##"
import json, pathlib, sys
doc = json.load(sys.stdin)
assert set(doc) == {{"status", "required", "optional", "strict", "checks"}}, doc
assert doc["strict"] is False, doc
assert doc["status"] == sys.argv[1], doc
assert (doc["required"], doc["optional"]) == (6, 5), doc
assert [c["name"] for c in doc["checks"]] == [
    "recant", "recant-fmt", "recant-lsp", "recant-emu", "stdlib", "z3",
    "bend", "clang", "rustc", "ngspice", "iverilog",
], doc
checks = {{c["name"]: c for c in doc["checks"]}}
for i, c in enumerate(checks.values()):
    assert set(c) == {{"name", "required", "status", "path", "version", "pin", "hint"}}, c
    assert c["required"] is (i < 6) and c["hint"], c
    assert c["status"] in ("ok", "missing", "mismatch"), c
pin = dict(line.split() for line in pathlib.Path("scripts/smt/z3.pin").read_text().splitlines()
           if line and not line.startswith("#"))
z3 = checks["z3"]
assert z3["pin"] == pin["binary_sha256"], z3
assert "smt/setup.sh" in z3["hint"] and "RECANT_TOOLS" in z3["hint"], z3
{script}
"##
    );
    let mut child = Command::new("python3")
        .args(["-c", &verify, status])
        .args(args)
        .current_dir(root())
        .stdin(Stdio::piped())
        .spawn()
        .expect("run JSON validator");
    child
        .stdin
        .take()
        .expect("validator stdin")
        .write_all(&output.stdout)
        .expect("write JSON");
    assert!(
        child.wait().expect("validator exit").success(),
        "{output:?}"
    );
}

#[test]
fn doctor_reports_missing_tools_and_rejects_invalid_flags() {
    let empty = Dir::new();
    let p = empty.path();
    let recant = Path::new(RECANT);
    let human = doctor(recant, &root(), p, p, &[]);
    assert_eq!(human.status.code(), Some(1), "{human:?}");
    let text = String::from_utf8(human.stdout).expect("UTF-8");
    for expected in [
        "Check",
        "Version",
        "Toolchain: missing",
        "z3 pin",
        "required",
        "optional",
        "scripts/smt/setup.sh",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    let json = doctor(recant, &root(), p, p, &["--json"]);
    assert_eq!(
        json.stdout,
        doctor(recant, &root(), p, p, &["--json"]).stdout
    );
    report(
        json,
        "missing",
        r#"
assert checks["recant"]["status"] == "ok" and checks["recant"]["version"]
assert checks["stdlib"]["status"] == "ok" and checks["stdlib"]["path"].endswith("/spec/lang/examples/scoped")
assert z3["status"] == "missing" and z3["version"] is None
assert z3["path"] == str(pathlib.Path(sys.argv[2]) / ("z3-" + pin["version"]) / "bin/z3")
assert all(c["status"] == "missing" and c["path"] is None for c in checks.values() if not c["required"])
"#,
        &[p],
    );
    let failed = doctor(recant, &root(), p, p, &["--json", "--json"]);
    assert_eq!(failed.status.code(), Some(2), "{failed:?}");
    assert!(failed.stdout.is_empty(), "{failed:?}");
    assert!(String::from_utf8_lossy(&failed.stderr).contains("recant doctor [--json]"));
}

#[test]
fn doctor_reports_real_optional_rustc_and_wrong_z3_hash() {
    let scratch = Dir::new();
    let p = scratch.path();
    let sysroot = checked(Command::new("rustc").args(["--print", "sysroot"]));
    let sysroot = String::from_utf8(sysroot.stdout).expect("UTF-8");
    symlink(Path::new(sysroot.trim()).join("bin/rustc"), p.join("rustc")).expect("link real rustc");
    let z3 = p.join(format!("z3-{}/bin/z3", recant_smt::solver::version()));
    fs::create_dir_all(z3.parent().expect("Z3 directory")).expect("create Z3 directory");
    fs::copy(RECANT, &z3).expect("copy the real compiler to the wrong Z3 path");
    report(
        doctor(Path::new(RECANT), &root(), p, p, &["--json"]),
        "mismatch",
        r#"
assert z3["status"] == "mismatch" and z3["version"] is None and "SHA-256" in z3["hint"], z3
rustc = checks["rustc"]
assert rustc["status"] == "ok" and rustc["version"].startswith("rustc "), rustc
assert rustc["path"] == str(pathlib.Path(sys.argv[2]) / "rustc"), rustc
assert all(checks[n]["status"] == "missing" for n in ("bend", "clang", "ngspice", "iverilog"))
"#,
        &[p],
    );
}

#[test]
fn doctor_ignores_empty_path_entries_and_never_executes_cwd() {
    let scratch = Dir::new();
    let p = scratch.path();
    let bin = p.join("bin");
    let cwd = p.join("cwd");
    fs::create_dir(&bin).expect("create bin dir");
    fs::create_dir(&cwd).expect("create cwd dir");
    let standalone = bin.join("recant");
    checked(Command::new("cp").arg(RECANT).arg(&standalone));
    let marker = p.join("ran");
    for name in ["recant-fmt", "clang"] {
        let script = cwd.join(name);
        fs::write(
            &script,
            format!(
                "#!/bin/sh\necho hit > \"{}\"\necho \"fake 1.0\"\n",
                marker.display()
            ),
        )
        .expect("write cwd trap");
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod trap");
    }
    let empty_tools = p.join("tools");
    fs::create_dir(&empty_tools).expect("create tools dir");
    for path_val in [
        Path::new(""),
        Path::new(":/nonexistent/recant-doctor-empty:"),
    ] {
        report(
            doctor(&standalone, &cwd, path_val, &empty_tools, &["--json"]),
            "missing",
            r#"
assert checks["recant-fmt"]["status"] == "missing" and checks["recant-fmt"]["path"] is None, checks["recant-fmt"]
assert checks["clang"]["status"] == "missing" and checks["clang"]["path"] is None, checks["clang"]
"#,
            &[],
        );
    }
    assert!(!marker.exists(), "doctor executed a binary from CWD");
}

#[test]
fn doctor_checks_extracted_release_bundle_and_path_fallback() {
    let recant = Path::new(RECANT);
    let bin_dir = recant.parent().expect("built binary directory");
    let missing: Vec<_> = COMPANIONS
        .iter()
        .copied()
        .filter(|name| !bin_dir.join(name).is_file())
        .collect();
    if !missing.is_empty() {
        let target_dir = bin_dir
            .parent()
            .expect("Cargo target directory above binary directory");
        let mut build = Command::new("cargo");
        build
            .args(["build", "--locked", "--target-dir"])
            .arg(target_dir);
        for name in &missing {
            build.args(["-p", name, "--bin", name]);
        }
        if bin_dir.file_name().is_some_and(|n| n == "release") {
            build.arg("--release");
        }
        checked(build.current_dir(root()));
    }
    for name in COMPANIONS {
        assert!(
            bin_dir.join(name).is_file(),
            "missing companion binary {name} in {}",
            bin_dir.display()
        );
    }
    let scratch = Dir::new();
    let p = scratch.path();
    let dist = p.join("release output");
    let out = checked(
        Command::new("bash")
            .args(["scripts/release/package.sh", "--bin-dir"])
            .arg(bin_dir)
            .args(["--version", "0.1.0-test", "--out"])
            .arg(&dist)
            .current_dir(root()),
    );
    let printed = String::from_utf8(out.stdout).expect("UTF-8");
    let (sum, archive) = printed
        .trim_end()
        .split_once("  ")
        .expect("archive checksum and path");
    assert_eq!(sum.len(), 64);
    let archive = Path::new(archive);
    assert_eq!(archive.parent(), Some(dist.as_path()));
    let name = archive
        .file_name()
        .and_then(|name| name.to_str())
        .expect("archive name");
    assert!(name.starts_with("recant-0.1.0-test-") && name.ends_with(".tar.gz"));
    assert_eq!(fs::read_dir(&dist).expect("output directory").count(), 1);
    assert_eq!(
        checked(Command::new("sha256sum").arg(archive)).stdout,
        printed.as_bytes()
    );

    checked(
        Command::new("tar")
            .arg("-xzf")
            .arg(archive)
            .arg("-C")
            .arg(p),
    );
    let installed = p.join(name.trim_end_matches(".tar.gz"));
    checked(
        Command::new("sha256sum")
            .args(["-c", "SHA256SUMS"])
            .current_dir(&installed),
    );
    assert!(installed.join("README.md").is_file());
    let extracted_stdlib = installed.join("share/recant/stdlib");
    let extracted = extracted_stdlib.join("popcount.rc");
    let popcount = checked(
        Command::new("git")
            .args(["show", "HEAD:spec/lang/examples/scoped/popcount.rc"])
            .current_dir(root()),
    );
    assert_eq!(
        fs::read(&extracted).expect("extracted popcount"),
        popcount.stdout
    );

    let installed_bin = installed.join("bin");
    let installed_recant = installed_bin.join("recant");
    let empty = p.join("empty");
    fs::create_dir(&empty).expect("empty dir for tools and PATH");
    let real_tools = recant_smt::solver::tools_dir();
    let real_tools = real_tools.canonicalize().unwrap_or(real_tools);
    let has_z3 = recant_smt::solver::binary_path().is_file();
    let status = if has_z3 { "ok" } else { "missing" };
    if !has_z3 {
        eprintln!("Install the pinned Z3 to exercise a successful doctor exit.");
    }
    report(
        doctor(&installed_recant, p, &empty, &real_tools, &["--json"]),
        status,
        r#"
bin_dir, stdlib = map(pathlib.Path, sys.argv[2:4])
for n in ("recant", "recant-fmt", "recant-lsp", "recant-emu"):
    c = checks[n]
    assert c["status"] == "ok" and c["path"] == str(bin_dir / n) and c["version"] == checks["recant"]["version"], c
assert checks["stdlib"]["status"] == "ok" and checks["stdlib"]["path"] == str(stdlib)
assert all(c["status"] == "missing" for c in checks.values() if not c["required"])
assert z3["status"] == sys.argv[1], z3
if z3["status"] == "ok":
    assert z3["version"].startswith(f'Z3 version {pin["version"]} '), z3
"#,
        &[&installed_bin, &extracted_stdlib],
    );
    let standalone = p.join("recant");
    fs::hard_link(&installed_recant, &standalone)
        .expect("link extracted executable outside its bundle");
    report(
        doctor(&standalone, p, &installed_bin, &empty, &["--json"]),
        "missing",
        r#"
assert checks["stdlib"]["status"] == "missing"
for n in ("recant-fmt", "recant-lsp", "recant-emu"):
    assert checks[n]["status"] == "ok" and checks[n]["path"] == str(pathlib.Path(sys.argv[2]) / n), checks[n]
"#,
        &[&installed_bin],
    );
    checked(
        Command::new(installed_recant)
            .arg("check")
            .arg(extracted)
            .current_dir(p),
    );
}
