#![doc = "`recant doctor --project DIR` (#1658) on the real binary: the manifest's"]
#![doc = "`energy.lock`, `test.roots` and `[dependencies]` are required checks, in a"]
#![doc = "fixed order after `budgets` and `params`."]

use crate::doctor::{Dir, RECANT};
use crate::doctor_v2::{DoctorDoc, parse_doctor, run, write};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const PARAMS: &str = include_str!("../../../recant-energy/params/stage2_1mhz.params");
const PACKAGE: &str = "[package]\nname = 'app'\nversion = '1'\n";
const SOURCE: &str = "x\nprocedure main\n  x += 1\n";

fn project(scratch: &Dir, name: &str, manifest: &str) -> PathBuf {
    let dir = scratch.path().join(name);
    write(&dir, "recant.toml", &format!("{PACKAGE}{manifest}"));
    write(&dir, "src/main.rc", SOURCE);
    dir
}

fn json(scratch: &Dir, dir: &Path, code: i32) -> DoctorDoc {
    let dir = dir.to_str().expect("UTF-8 path");
    parse_doctor(&run(scratch, &["--project", dir, "--json"]), code)
}

fn passing(scratch: &Dir, dir: &Path) -> DoctorDoc {
    let dir = dir.to_str().expect("UTF-8 path");
    let out = run(scratch, &["--project", dir, "--json"]);
    parse_doctor(&out, out.status.code().unwrap_or(-1))
}

#[test]
fn doctor_project_validates_the_energy_lock() {
    let scratch = Dir::new();
    let dir = project(&scratch, "lock", "[energy]\nlock = 'energy/lock'\n");
    let dir_s = dir.to_str().expect("UTF-8 path");
    let d = json(&scratch, &dir, 1);
    assert_eq!(d.doc.field("required").as_i64(), 9);
    assert_eq!(&d.names[6..9], ["manifest", "sources", "energy_lock"]);
    let c = d.check("energy_lock");
    assert!(
        c.field("required").as_bool()
            && c.field("status").as_str() == "missing"
            && c.field("path").is_null()
            && c.field("version").is_null()
            && c.field("hint")
                .as_str()
                .contains("energy/lock is configured but missing")
            && c.field("hint")
                .as_str()
                .ends_with("Fix the energy lockfile that energy.lock names in recant.toml.")
    );

    write(
        &dir,
        "energy/lock",
        "# one\nsrc/main.rc main 1 0 0 0 0 0 0\n",
    );
    let d = passing(&scratch, &dir);
    let c = d.check("energy_lock");
    assert!(
        c.field("required").as_bool()
            && c.field("status").as_str() == "ok"
            && c.field("version").as_str() == "1 entry"
            && c.field("path").as_str() == format!("{dir_s}/energy/lock")
            && c.field("hint").as_str()
                == "Fix the energy lockfile that energy.lock names in recant.toml."
    );

    write(
        &dir,
        "energy/lock",
        "# three\n\nsrc/main.rc main 1 2 3 4 5 6 7\n\
         src/main.rc loop unbounded a loop with no bound\n\
         src/main.rc lifted 1 2 3 4 5 6 7 contract 1 1 1 1 1 1 1\n",
    );
    let d = passing(&scratch, &dir);
    assert_eq!(
        d.check("energy_lock").field("version").as_str(),
        "3 entries"
    );

    for (text, expected) in [
        ("src/main.rc main 1 2 3\n", "energy.lock:1: not `PROGRAM"),
        (
            "src/main.rc main 1 0 0 0 0 0 0\nsrc/main.rc main 2 0 0 0 0 0 0\n",
            "energy.lock:2: src/main.rc main twice",
        ),
    ] {
        write(&dir, "energy/lock", text);
        let d = json(&scratch, &dir, 1);
        let c = d.check("energy_lock");
        let hint = c.field("hint").as_str();
        assert!(
            c.field("status").as_str() == "mismatch"
                && c.field("path").is_null()
                && c.field("version").is_null()
                && hint.contains(expected)
                && hint.contains("energy/lock")
                && hint.ends_with("Fix the energy lockfile that energy.lock names in recant.toml.")
        );
        assert_eq!(d.doc.field("status").as_str(), "mismatch");
    }

    fs::write(dir.join("energy/lock"), [0xff, 0xfe, b'\n']).expect("write non-UTF-8 lock");
    let d = json(&scratch, &dir, 1);
    let c = d.check("energy_lock");
    assert!(
        c.field("status").as_str() == "mismatch"
            && c.field("path").is_null()
            && c.field("hint").as_str().contains("UTF-8")
    );
}

#[test]
fn doctor_project_validates_test_roots() {
    let scratch = Dir::new();
    let dir = project(
        &scratch,
        "roots",
        "[test]\nroots = ['src', 'tests', 'extra/one.rc']\n",
    );
    let dir_s = dir.to_str().expect("UTF-8 path");
    write(&dir, "tests/a.rc", SOURCE);
    write(&dir, "tests/deep/b.rc", SOURCE);
    write(&dir, "tests/notes.txt", "notes\n");
    write(&dir, "extra/one.rc", SOURCE);
    let d = passing(&scratch, &dir);
    assert_eq!(d.doc.field("required").as_i64(), 9);
    assert_eq!(&d.names[6..9], ["manifest", "sources", "test_roots"]);
    let c = d.check("test_roots");
    assert!(
        c.field("required").as_bool()
            && c.field("status").as_str() == "ok"
            && c.field("version").as_str() == "3 roots, 4 .rc files"
            && c.field("path").as_str() == dir_s
            && c.field("hint").as_str() == "Fix test.roots in recant.toml."
    );

    fs::create_dir(dir.join("hollow")).expect("create empty root");
    write(&dir, "hollow/.hid/hidden.rc", SOURCE);
    for (roots, status, expected) in [
        ("'src', 'gone', 'also/gone'", "missing", "gone, also/gone"),
        ("'hollow'", "mismatch", "test.roots contains no .rc files."),
        (
            "'tests/notes.txt', 'src'",
            "mismatch",
            "tests/notes.txt is not a .rc file",
        ),
    ] {
        write(
            &dir,
            "recant.toml",
            &format!("{PACKAGE}[test]\nroots = [{roots}]\n"),
        );
        let d = json(&scratch, &dir, 1);
        let c = d.check("test_roots");
        let hint = c.field("hint").as_str();
        assert!(
            c.field("required").as_bool()
                && c.field("status").as_str() == status
                && c.field("path").is_null()
                && c.field("version").is_null()
                && hint.contains(expected)
                && hint.ends_with(" Fix test.roots in recant.toml.")
        );
        assert_eq!(d.check("manifest").field("status").as_str(), "ok");
        assert_eq!(d.check("sources").field("status").as_str(), "ok");
    }

    write(
        &dir,
        "recant.toml",
        &format!("{PACKAGE}[test]\nroots = []\n"),
    );
    let d = json(&scratch, &dir, 1);
    let c = d.check("test_roots");
    assert_eq!(c.field("status").as_str(), "mismatch");
    assert_eq!(
        c.field("hint").as_str(),
        "test.roots is empty. Fix test.roots in recant.toml."
    );
    assert_eq!(d.doc.field("status").as_str(), "mismatch");

    let proj = scratch.path().join("init_minimal");
    let init = Command::new(RECANT)
        .args([
            "init",
            proj.to_str().expect("UTF-8 path"),
            "--template",
            "minimal",
        ])
        .output()
        .expect("run recant init");
    assert!(init.status.success(), "{init:?}");
    let d = passing(&scratch, &proj);
    let c = d.check("test_roots");
    assert!(
        c.field("required").as_bool()
            && c.field("status").as_str() == "ok"
            && c.field("version").as_str().starts_with("2 roots, ")
    );
}

#[test]
fn doctor_project_validates_dependencies() {
    let scratch = Dir::new();
    let dir = project(
        &scratch,
        "deps",
        "[dependencies]\nzed = 'vendor/zed'\nalpha = { path = 'vendor/alpha' }\n",
    );
    let dir_s = dir.to_str().expect("UTF-8 path");
    write(&dir, "vendor/zed/lib.rc", SOURCE);
    write(&dir, "vendor/alpha/src/deep/lib.rc", SOURCE);
    let d = passing(&scratch, &dir);
    assert_eq!(d.doc.field("required").as_i64(), 9);
    assert_eq!(&d.names[6..9], ["manifest", "sources", "dependencies"]);
    let c = d.check("dependencies");
    assert!(
        c.field("required").as_bool()
            && c.field("status").as_str() == "ok"
            && c.field("version").as_str() == "2 dependencies"
            && c.field("path").as_str() == dir_s
            && c.field("hint").as_str() == "Fix [dependencies] in recant.toml."
    );

    fs::create_dir(dir.join("vendor/hollow")).expect("create empty dependency");
    write(&dir, "vendor/file.rc", SOURCE);
    for (deps, status, expected) in [
        (
            "zed = 'vendor/gone'\nalpha = 'vendor/lost'\n",
            "missing",
            "missing dependencies: alpha (vendor/lost), zed (vendor/gone).",
        ),
        (
            "zed = 'vendor/zed'\nfile = 'vendor/file.rc'\n",
            "mismatch",
            "bad dependencies: file (vendor/file.rc) is not a directory.",
        ),
        (
            "zed = 'vendor/hollow'\nalpha = 'vendor/alpha'\n",
            "mismatch",
            "bad dependencies: zed (vendor/hollow) contains no .rc files.",
        ),
    ] {
        write(
            &dir,
            "recant.toml",
            &format!("{PACKAGE}[dependencies]\n{deps}"),
        );
        let d = json(&scratch, &dir, 1);
        let c = d.check("dependencies");
        let hint = c.field("hint").as_str();
        assert!(
            c.field("required").as_bool()
                && c.field("status").as_str() == status
                && c.field("path").is_null()
                && c.field("version").is_null()
                && hint.contains(expected)
                && hint.ends_with(" Fix [dependencies] in recant.toml.")
        );
    }
}

#[test]
fn doctor_project_runs_all_configured_checks_in_order() {
    let scratch = Dir::new();
    let dir = project(
        &scratch,
        "full",
        "[test]\nroots = ['src', 'tests']\n\
         [dependencies]\nutil = { path = 'vendor/util' }\ncore = '../shared'\n\
         [energy]\nlock = 'energy/lock'\nparams = 'energy/params'\nbudgets = 'energy/budgets'\n",
    );
    write(&dir, "tests/a.rc", SOURCE);
    write(&dir, "vendor/util/u.rc", SOURCE);
    write(scratch.path(), "shared/s.rc", SOURCE);
    write(&dir, "energy/params", PARAMS);
    write(&dir, "energy/budgets", "src/main.rc main data<=20\n");
    write(
        &dir,
        "energy/lock",
        "src/main.rc main 1 0 0 0 0 0 0\nsrc/main.rc aux 2 0 0 0 0 0 0\n",
    );
    let path = dir.to_str().expect("UTF-8 path");
    let order = [
        "manifest",
        "sources",
        "budgets",
        "params",
        "energy_lock",
        "test_roots",
        "dependencies",
    ];
    let check_order = |d: &DoctorDoc| {
        assert_eq!(d.doc.field("required").as_i64(), 13);
        assert_eq!(d.doc.field("optional").as_i64(), 5);
        assert_eq!(&d.names[6..13], order);
        assert!(order.iter().all(|n| d.check(n).field("required").as_bool()));
    };

    let base = run(&scratch, &["--json"]);
    let code = base.status.code().unwrap_or(-1);
    let bd = parse_doctor(&base, code);
    assert_eq!(bd.doc.field("status").as_str(), "missing");
    assert_eq!(bd.doc.field("required").as_i64(), 6);

    let ok = run(&scratch, &["--project", path, "--json"]);
    let d = parse_doctor(&ok, code);
    check_order(&d);
    assert!(
        order
            .iter()
            .all(|n| d.check(n).field("status").as_str() == "ok")
    );
    assert_eq!(d.doc.field("status").as_str(), "missing");
    assert!(!d.doc.field("strict").as_bool());
    assert_eq!(
        d.check("energy_lock").field("version").as_str(),
        "2 entries"
    );
    assert_eq!(
        d.check("test_roots").field("version").as_str(),
        "2 roots, 2 .rc files"
    );
    assert_eq!(
        d.check("dependencies").field("version").as_str(),
        "2 dependencies"
    );
    assert_eq!(d.check("sources").field("version").as_str(), "3 .rc files");
    assert_eq!(
        ok.stdout,
        run(&scratch, &["--json", "--project", path]).stdout
    );

    let strict = parse_doctor(
        &run(&scratch, &["--strict", "--project", path, "--json"]),
        1,
    );
    check_order(&strict);
    assert!(strict.doc.field("strict").as_bool());
    assert_ne!(strict.doc.field("status").as_str(), "ok");

    write(&dir, "energy/lock", "src/main.rc main one\n");
    fs::remove_dir_all(dir.join("tests")).expect("remove a test root");
    fs::remove_dir_all(dir.join("vendor")).expect("remove a dependency");
    let bad = json(&scratch, &dir, 1);
    check_order(&bad);
    assert_eq!(bad.doc.field("status").as_str(), "mismatch");
    let statuses: Vec<&str> = order
        .iter()
        .map(|n| bad.check(n).field("status").as_str())
        .collect();
    assert_eq!(
        statuses,
        ["ok", "ok", "ok", "ok", "mismatch", "missing", "missing"]
    );
    assert!(
        order[4..]
            .iter()
            .all(|n| bad.check(n).field("path").is_null())
    );

    let human = run(&scratch, &["--project", path]);
    assert_eq!(human.status.code(), Some(1), "{human:?}");
    let text = String::from_utf8(human.stdout).expect("UTF-8");
    for expected in [
        "Toolchain: mismatch (13 required, 5 optional)",
        "energy_lock  required mismatch",
        "energy.lock:1: not `PROGRAM",
        "test_roots: missing test roots: tests. Fix test.roots in recant.toml.",
        "dependencies: missing dependencies: util (vendor/util). Fix [dependencies] in recant.toml.",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
}

#[cfg(unix)]
#[test]
fn doctor_project_follows_symlinked_sources_and_dependencies_with_cycle_safety() {
    let scratch = Dir::new();
    let shared = scratch.path().join("shared");
    write(&shared, "only.rc", SOURCE);
    write(&shared, "dep_dir/mod.rc", SOURCE);
    write(&shared, "skip_target/hidden.rc", SOURCE);

    let file_proj = scratch.path().join("symlink_file");
    write(
        &file_proj,
        "recant.toml",
        &format!(
            "{PACKAGE}[test]\nroots = ['src']\n[dependencies]\n\
             linked_file = 'vendor/file_dep'\nlinked_dir = 'vendor/dir_dep'\n"
        ),
    );
    fs::create_dir_all(file_proj.join("src")).expect("create src");
    std::os::unix::fs::symlink(shared.join("only.rc"), file_proj.join("src/main.rc"))
        .expect("symlink main.rc");
    std::os::unix::fs::symlink(shared.join("only.rc"), file_proj.join("src/alias.rc"))
        .expect("symlink alias.rc");
    std::os::unix::fs::symlink(file_proj.clone(), file_proj.join("src/loop_self"))
        .expect("symlink cycle");
    std::os::unix::fs::symlink(shared.join("missing.rc"), file_proj.join("src/dangling.rc"))
        .expect("dangling rc symlink");
    std::os::unix::fs::symlink(shared.join("skip_target"), file_proj.join("target"))
        .expect("symlink target dir");
    std::os::unix::fs::symlink(shared.join("skip_target"), file_proj.join(".hidden"))
        .expect("symlink hidden dir");

    fs::create_dir_all(file_proj.join("vendor/file_dep")).expect("create file_dep");
    std::os::unix::fs::symlink(
        shared.join("only.rc"),
        file_proj.join("vendor/file_dep/lib.rc"),
    )
    .expect("symlink dep file");
    std::os::unix::fs::symlink(
        file_proj.join("vendor/file_dep"),
        file_proj.join("vendor/file_dep/cycle"),
    )
    .expect("symlink dep cycle");

    fs::create_dir_all(file_proj.join("vendor/dir_dep")).expect("create dir_dep");
    std::os::unix::fs::symlink(shared.join("dep_dir"), file_proj.join("vendor/dir_dep/src"))
        .expect("symlink dep subdir");

    let d = json(&scratch, &file_proj, 1);
    assert_eq!(d.check("manifest").field("status").as_str(), "ok");
    assert_eq!(d.check("sources").field("version").as_str(), "2 .rc files");
    assert_eq!(
        d.check("dependencies").field("version").as_str(),
        "2 dependencies"
    );
    let tr = d.check("test_roots");
    assert_eq!(tr.field("status").as_str(), "mismatch");
    assert!(
        tr.field("hint").as_str().contains("bad test roots:")
            && tr.field("hint").as_str().contains("dangling.rc")
    );

    fs::remove_file(file_proj.join("src/dangling.rc")).expect("remove dangling symlink");
    let d = passing(&scratch, &file_proj);
    assert_eq!(d.check("sources").field("version").as_str(), "2 .rc files");
    assert_eq!(
        d.check("dependencies").field("version").as_str(),
        "2 dependencies"
    );
    assert_eq!(
        d.check("test_roots").field("version").as_str(),
        "1 root, 1 .rc file"
    );

    let dir_proj = scratch.path().join("symlink_dir");
    write(&dir_proj, "recant.toml", PACKAGE);
    std::os::unix::fs::symlink(shared.join("dep_dir"), dir_proj.join("src"))
        .expect("symlink project src dir");
    let d = passing(&scratch, &dir_proj);
    assert_eq!(d.check("sources").field("version").as_str(), "1 .rc file");
}

#[cfg(unix)]
#[test]
fn doctor_project_surfaces_test_roots_discovery_errors_when_no_files_found() {
    let scratch = Dir::new();
    let dir = project(&scratch, "broken_root", "[test]\nroots = ['broken']\n");
    fs::create_dir_all(dir.join("broken")).expect("create broken root");
    std::os::unix::fs::symlink(dir.join("missing.rc"), dir.join("broken/dangling.rc"))
        .expect("create broken rc symlink");
    let d = json(&scratch, &dir, 1);
    let c = d.check("test_roots");
    let hint = c.field("hint").as_str();
    assert_eq!(c.field("status").as_str(), "mismatch");
    assert!(c.field("path").is_null() && c.field("version").is_null());
    assert!(hint.contains("bad test roots:") && hint.contains("dangling.rc"));
    assert!(!hint.contains("contains no .rc files"));
    assert!(hint.ends_with("Fix test.roots in recant.toml."));
}
