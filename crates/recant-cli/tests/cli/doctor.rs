use crate::cli_json::{self, Json};
use crate::support::{TempDir, run_metered};
use crate::tiers::root;
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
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
    let mut cmd = Command::new(recant);
    cmd.arg("doctor")
        .args(flags)
        .current_dir(cwd)
        .env("PATH", path)
        .env("RECANT_TOOLS", tools)
        .env_remove("RECANT_CLANG");
    run_metered(&mut cmd, None)
}

fn checked(command: &mut Command) -> Output {
    let out = command.output().expect("run command");
    assert!(out.status.success(), "{command:?}: {out:?}");
    out
}

fn z3_pin() -> BTreeMap<String, String> {
    let text = fs::read_to_string(root().join("scripts/smt/z3.pin")).expect("read z3.pin");
    text.lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            let mut parts = line.split_whitespace();
            let key = parts.next().expect("pin key").to_owned();
            let val = parts.next().expect("pin value").to_owned();
            assert!(parts.next().is_none(), "extra token in z3.pin: {line}");
            (key, val)
        })
        .collect()
}

fn parse_report(output: &Output, expected_status: &str) -> BTreeMap<String, Json> {
    let code = if expected_status == "ok" { 0 } else { 1 };
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let stdout = std::str::from_utf8(&output.stdout).expect("UTF-8");
    let doc = cli_json::parse(stdout);
    assert_eq!(
        doc.keys(),
        ["checks", "optional", "required", "status", "strict"],
        "{doc:?}"
    );
    assert!(!doc.field("strict").as_bool(), "{doc:?}");
    assert_eq!(doc.field("status").as_str(), expected_status, "{doc:?}");
    assert_eq!(
        (
            doc.field("required").as_i64(),
            doc.field("optional").as_i64()
        ),
        (6, 5),
        "{doc:?}"
    );
    let items = doc.field("checks").as_arr();
    let names: Vec<&str> = items.iter().map(|c| c.field("name").as_str()).collect();
    assert_eq!(
        names,
        [
            "recant",
            "recant-fmt",
            "recant-lsp",
            "recant-emu",
            "stdlib",
            "z3",
            "bend",
            "clang",
            "rustc",
            "ngspice",
            "iverilog",
        ],
        "{doc:?}"
    );
    let mut checks = BTreeMap::new();
    for (i, c) in items.iter().enumerate() {
        assert_eq!(
            c.keys(),
            [
                "hint", "name", "path", "pin", "required", "status", "version"
            ],
            "{c:?}"
        );
        assert_eq!(c.field("required").as_bool(), i < 6, "{c:?}");
        assert!(!c.field("hint").as_str().is_empty(), "{c:?}");
        assert!(
            matches!(c.field("status").as_str(), "ok" | "missing" | "mismatch"),
            "{c:?}"
        );
        checks.insert(c.field("name").as_str().to_owned(), c.clone());
    }
    let pin = z3_pin();
    let z3 = &checks["z3"];
    assert_eq!(
        z3.field("pin").as_opt_str(),
        Some(pin["binary_sha256"].as_str()),
        "{z3:?}"
    );
    let hint = z3.field("hint").as_str();
    assert!(
        hint.contains("smt/setup.sh") && hint.contains("RECANT_TOOLS"),
        "{z3:?}"
    );
    checks
}

fn assert_check_ok(c: &Json, path: &Path) {
    assert_eq!(c.field("status").as_str(), "ok", "{c:?}");
    assert_eq!(c.field("path").as_opt_str(), path.to_str(), "{c:?}");
}

fn assert_bundle_and_fallback(
    p: &Path,
    bin_dir: &Path,
    stdlib_dir: &Path,
    tools: &Path,
    expected_status: &str,
) {
    let installed_recant = bin_dir.join("recant");
    let empty = p.join("empty");
    fs::create_dir_all(&empty).expect("empty dir for tools and PATH");
    let checks = parse_report(
        &doctor(&installed_recant, p, &empty, tools, &["--json"]),
        expected_status,
    );
    let recant_ver = checks["recant"].field("version").as_opt_str();
    assert!(recant_ver.is_some_and(|v| !v.is_empty()), "{checks:?}");
    for n in ["recant", "recant-fmt", "recant-lsp", "recant-emu"] {
        let c = &checks[n];
        assert_check_ok(c, &bin_dir.join(n));
        assert_eq!(c.field("version").as_opt_str(), recant_ver, "{c:?}");
    }
    assert_check_ok(&checks["stdlib"], stdlib_dir);
    for c in checks.values().filter(|c| !c.field("required").as_bool()) {
        assert_eq!(c.field("status").as_str(), "missing", "{c:?}");
    }
    let z3 = &checks["z3"];
    assert_eq!(z3.field("status").as_str(), expected_status, "{z3:?}");
    if expected_status == "ok" {
        let prefix = format!("Z3 version {} ", z3_pin()["version"]);
        assert!(
            z3.field("version")
                .as_opt_str()
                .is_some_and(|v| v.starts_with(&prefix)),
            "{z3:?}"
        );
    }
    let standalone = p.join("recant");
    fs::hard_link(&installed_recant, &standalone)
        .expect("link extracted executable outside its bundle");
    let fallback = parse_report(
        &doctor(&standalone, p, bin_dir, &empty, &["--json"]),
        "missing",
    );
    assert_eq!(
        fallback["stdlib"].field("status").as_str(),
        "missing",
        "{fallback:?}"
    );
    for n in COMPANIONS {
        assert_check_ok(&fallback[n], &bin_dir.join(n));
    }
}

#[test]
fn doctor_reports_missing_tools_and_rejects_invalid_flags() {
    let empty = TempDir::new("doctor-missing");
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
    let checks = parse_report(&json, "missing");
    let recant_check = &checks["recant"];
    assert_eq!(recant_check.field("status").as_str(), "ok");
    assert!(
        recant_check
            .field("version")
            .as_opt_str()
            .is_some_and(|v| !v.is_empty()),
        "{recant_check:?}"
    );
    let stdlib = &checks["stdlib"];
    assert_eq!(stdlib.field("status").as_str(), "ok");
    assert!(
        stdlib
            .field("path")
            .as_opt_str()
            .is_some_and(|s| s.ends_with("/spec/lang/examples/scoped")),
        "{stdlib:?}"
    );
    let pin = z3_pin();
    let z3 = &checks["z3"];
    assert_eq!(z3.field("status").as_str(), "missing", "{z3:?}");
    assert_eq!(z3.field("version").as_opt_str(), None, "{z3:?}");
    let expected_z3 = p.join(format!("z3-{}/bin/z3", pin["version"]));
    assert_eq!(
        z3.field("path").as_opt_str(),
        expected_z3.to_str(),
        "{z3:?}"
    );
    for c in checks.values() {
        if !c.field("required").as_bool() {
            assert_eq!(c.field("status").as_str(), "missing", "{c:?}");
            assert_eq!(c.field("path").as_opt_str(), None, "{c:?}");
        }
    }
    let failed = doctor(recant, &root(), p, p, &["--json", "--json"]);
    assert_eq!(failed.status.code(), Some(2), "{failed:?}");
    assert!(failed.stdout.is_empty(), "{failed:?}");
    assert!(String::from_utf8_lossy(&failed.stderr).contains("recant doctor [--json]"));
}

#[test]
fn doctor_reports_real_optional_rustc_and_wrong_z3_hash() {
    let scratch = TempDir::new("doctor-rustc-z3");
    let p = scratch.path();
    let sysroot = checked(Command::new("rustc").args(["--print", "sysroot"]));
    let sysroot = String::from_utf8(sysroot.stdout).expect("UTF-8");
    symlink(Path::new(sysroot.trim()).join("bin/rustc"), p.join("rustc")).expect("link real rustc");
    let z3 = p.join(format!("z3-{}/bin/z3", recant_smt::solver::version()));
    fs::create_dir_all(z3.parent().expect("Z3 directory")).expect("create Z3 directory");
    fs::copy(RECANT, &z3).expect("copy the real compiler to the wrong Z3 path");
    let checks = parse_report(
        &doctor(Path::new(RECANT), &root(), p, p, &["--json"]),
        "mismatch",
    );
    let z3 = &checks["z3"];
    assert_eq!(z3.field("status").as_str(), "mismatch", "{z3:?}");
    assert_eq!(z3.field("version").as_opt_str(), None, "{z3:?}");
    assert!(z3.field("hint").as_str().contains("SHA-256"), "{z3:?}");
    let rustc = &checks["rustc"];
    assert_eq!(rustc.field("status").as_str(), "ok", "{rustc:?}");
    assert!(
        rustc
            .field("version")
            .as_opt_str()
            .is_some_and(|v| v.starts_with("rustc ")),
        "{rustc:?}"
    );
    assert_eq!(
        rustc.field("path").as_opt_str(),
        p.join("rustc").to_str(),
        "{rustc:?}"
    );
    for n in ["bend", "clang", "ngspice", "iverilog"] {
        assert_eq!(checks[n].field("status").as_str(), "missing", "{n}");
    }
}

#[test]
fn doctor_ignores_empty_path_entries_and_never_executes_cwd() {
    let scratch = TempDir::new("doctor-cwd-trap");
    let p = scratch.path();
    let bin = p.join("bin");
    let cwd = p.join("cwd");
    fs::create_dir(&bin).expect("create bin dir");
    fs::create_dir(&cwd).expect("create cwd dir");
    let standalone = bin.join("recant");
    fs::copy(RECANT, &standalone).expect("copy recant binary");
    fs::set_permissions(&standalone, fs::Permissions::from_mode(0o755))
        .expect("chmod recant binary");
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
        let checks = parse_report(
            &doctor(&standalone, &cwd, path_val, &empty_tools, &["--json"]),
            "missing",
        );
        for name in ["recant-fmt", "clang"] {
            let c = &checks[name];
            assert_eq!(c.field("status").as_str(), "missing", "{c:?}");
            assert_eq!(c.field("path").as_opt_str(), None, "{c:?}");
        }
    }
    assert!(!marker.exists(), "doctor executed a binary from CWD");
}

#[test]
fn doctor_bundle_layout_and_path_fallback() {
    let scratch = TempDir::in_system_tmp("doctor-bundle-stub");
    let p = scratch.path();
    let bin_dir = p.join("bundle/bin");
    fs::create_dir_all(&bin_dir).expect("create stub bin dir");
    let installed_recant = bin_dir.join("recant");
    fs::copy(RECANT, &installed_recant).expect("copy recant binary");
    fs::set_permissions(&installed_recant, fs::Permissions::from_mode(0o755))
        .expect("chmod recant binary");
    for name in COMPANIONS {
        let stub = scratch.write(
            &format!("bundle/bin/{name}"),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' '{name} {}'\n",
                env!("CARGO_PKG_VERSION")
            ),
        );
        fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).expect("chmod stub");
    }
    scratch.write(
        "bundle/share/recant/stdlib/popcount.rc",
        "x\nprocedure main\n  x += 1\n",
    );
    let empty = p.join("empty");
    fs::create_dir(&empty).expect("create empty dir");
    assert_bundle_and_fallback(
        p,
        &bin_dir,
        &p.join("bundle/share/recant/stdlib"),
        &empty,
        "missing",
    );
}

#[test]
#[ignore = "tier2"]
fn tier2_doctor_checks_extracted_release_bundle_and_path_fallback() {
    let _budget = recant_meter_budgets::budget!();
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
    let scratch = TempDir::in_system_tmp("doctor-release");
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
    let real_tools = recant_smt::solver::tools_dir();
    let real_tools = real_tools.canonicalize().unwrap_or(real_tools);
    let has_z3 = recant_smt::solver::binary_path().is_file();
    let status = if has_z3 { "ok" } else { "missing" };
    if !has_z3 {
        eprintln!("Install the pinned Z3 to exercise a successful doctor exit.");
    }
    assert_bundle_and_fallback(p, &installed_bin, &extracted_stdlib, &real_tools, status);
    let mut check = Command::new(installed_recant);
    check.arg("check").arg(extracted).current_dir(p);
    let check_out = run_metered(&mut check, None);
    assert!(check_out.status.success(), "{check:?}: {check_out:?}");
}
