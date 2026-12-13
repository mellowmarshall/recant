#![doc = "`recant doctor --project DIR` (#1658) on the real binary: the manifest's"]
#![doc = "`energy.lock`, `test.roots` and `[dependencies]` are required checks, in a"]
#![doc = "fixed order after `budgets` and `params`."]

use crate::doctor::{Dir, RECANT};
use crate::doctor_v2::{run, verify, write};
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

fn json(scratch: &Dir, dir: &Path, code: i32, script: &str) {
    let dir = dir.to_str().expect("UTF-8 path");
    let out = run(scratch, &["--project", dir, "--json"]);
    verify(&out, code, script, &[dir]);
}

fn passing(scratch: &Dir, dir: &Path, script: &str) {
    let dir = dir.to_str().expect("UTF-8 path");
    let out = run(scratch, &["--project", dir, "--json"]);
    verify(&out, out.status.code().unwrap_or(-1), script, &[dir]);
}

#[test]
fn doctor_project_validates_the_energy_lock() {
    let scratch = Dir::new();
    let dir = project(&scratch, "lock", "[energy]\nlock = 'energy/lock'\n");
    json(
        &scratch,
        &dir,
        1,
        r#"
assert doc["required"] == 9 and names[6:9] == ["manifest", "sources", "energy_lock"], names
c = checks["energy_lock"]
assert c["required"] and c["status"] == "missing" and c["path"] is None and c["version"] is None, c
assert "energy/lock is configured but missing" in c["hint"], c
assert c["hint"].endswith("Fix the energy lockfile that energy.lock names in recant.toml."), c
"#,
    );
    write(
        &dir,
        "energy/lock",
        "# one\nsrc/main.rc main 1 0 0 0 0 0 0\n",
    );
    passing(
        &scratch,
        &dir,
        r#"
c = checks["energy_lock"]
assert c["required"] and c["status"] == "ok" and c["version"] == "1 entry", c
assert c["path"] == sys.argv[1] + "/energy/lock", c
assert c["hint"] == "Fix the energy lockfile that energy.lock names in recant.toml.", c
"#,
    );
    write(
        &dir,
        "energy/lock",
        "# three\n\nsrc/main.rc main 1 2 3 4 5 6 7\n\
         src/main.rc loop unbounded a loop with no bound\n\
         src/main.rc lifted 1 2 3 4 5 6 7 contract 1 1 1 1 1 1 1\n",
    );
    passing(
        &scratch,
        &dir,
        r#"
c = checks["energy_lock"]
assert c["status"] == "ok" and c["version"] == "3 entries", c
"#,
    );
    for (text, expected) in [
        ("src/main.rc main 1 2 3\n", "energy.lock:1: not `PROGRAM"),
        ("src/main.rc main\n", "energy.lock:1: not `PROGRAM"),
        (
            "src/main.rc main 1 0 0 0 0 0 0\nsrc/main.rc main 2 0 0 0 0 0 0\n",
            "energy.lock:2: src/main.rc main twice",
        ),
    ] {
        write(&dir, "energy/lock", text);
        let out = run(
            &scratch,
            &["--json", "--project", dir.to_str().expect("UTF-8 path")],
        );
        verify(
            &out,
            1,
            r#"
c = checks["energy_lock"]
assert c["status"] == "mismatch" and c["path"] is None and c["version"] is None, c
assert sys.argv[1] in c["hint"] and "energy/lock" in c["hint"], c
assert c["hint"].endswith("Fix the energy lockfile that energy.lock names in recant.toml."), c
assert doc["status"] == "mismatch", doc
"#,
            &[expected],
        );
    }
    fs::write(dir.join("energy/lock"), [0xff, 0xfe, b'\n']).expect("write non-UTF-8 lock");
    json(
        &scratch,
        &dir,
        1,
        r#"
c = checks["energy_lock"]
assert c["status"] == "mismatch" and c["path"] is None and "UTF-8" in c["hint"], c
"#,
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
    write(&dir, "tests/a.rc", SOURCE);
    write(&dir, "tests/deep/b.rc", SOURCE);
    write(&dir, "tests/notes.txt", "notes\n");
    write(&dir, "extra/one.rc", SOURCE);
    passing(
        &scratch,
        &dir,
        r#"
assert doc["required"] == 9 and names[6:9] == ["manifest", "sources", "test_roots"], names
c = checks["test_roots"]
assert c["required"] and c["status"] == "ok" and c["version"] == "3 roots, 4 .rc files", c
assert c["path"] == sys.argv[1] and c["hint"] == "Fix test.roots in recant.toml.", c
"#,
    );
    write(
        &dir,
        "recant.toml",
        &format!("{PACKAGE}[test]\nroots = ['extra/one.rc']\n"),
    );
    passing(
        &scratch,
        &dir,
        r#"
c = checks["test_roots"]
assert c["status"] == "ok" and c["version"] == "1 root, 1 .rc file", c
"#,
    );
    fs::create_dir(dir.join("hollow")).expect("create empty root");
    write(
        &dir,
        "recant.toml",
        &format!("{PACKAGE}[test]\nroots = ['src', 'hollow']\n"),
    );
    passing(
        &scratch,
        &dir,
        r#"
c = checks["test_roots"]
assert c["status"] == "ok" and c["version"] == "2 roots, 1 .rc file", c
"#,
    );
    write(
        &dir,
        "recant.toml",
        &format!("{PACKAGE}[test]\nroots = ['src', 'src']\n"),
    );
    passing(
        &scratch,
        &dir,
        r#"
c = checks["test_roots"]
assert c["status"] == "ok" and c["version"] == "2 roots, 1 .rc file", c
"#,
    );
    write(&dir, "hollow/.hid/hidden.rc", SOURCE);
    for (roots, status, expected) in [
        ("'src', 'gone', 'also/gone'", "missing", "gone, also/gone"),
        ("'gone', 'hollow'", "missing", "missing test roots: gone."),
        ("'hollow'", "mismatch", "test.roots contains no .rc files."),
        (
            "'tests/notes.txt', 'src'",
            "mismatch",
            "tests/notes.txt is not a .rc file",
        ),
        (
            "'hollow', 'tests/notes.txt'",
            "mismatch",
            "tests/notes.txt is not a .rc file",
        ),
    ] {
        write(
            &dir,
            "recant.toml",
            &format!("{PACKAGE}[test]\nroots = [{roots}]\n"),
        );
        let out = run(
            &scratch,
            &["--project", dir.to_str().expect("UTF-8 path"), "--json"],
        );
        verify(
            &out,
            1,
            r#"
c = checks["test_roots"]
assert c["required"] and c["status"] == sys.argv[1], c
assert c["path"] is None and c["version"] is None, c
assert sys.argv[2] in c["hint"] and c["hint"].endswith(" Fix test.roots in recant.toml."), c
assert checks["manifest"]["status"] == "ok" and checks["sources"]["status"] == "ok", doc
"#,
            &[status, expected],
        );
    }
    write(
        &dir,
        "recant.toml",
        &format!("{PACKAGE}[test]\nroots = []\n"),
    );
    json(
        &scratch,
        &dir,
        1,
        r#"
c = checks["test_roots"]
assert checks["manifest"]["status"] == "ok", checks["manifest"]
assert c["status"] == "mismatch" and c["path"] is None and c["version"] is None, c
assert c["hint"] == "test.roots is empty. Fix test.roots in recant.toml.", c
assert doc["status"] == "mismatch", doc
"#,
    );
    #[cfg(unix)]
    {
        fs::create_dir(dir.join("links")).expect("create symlink root");
        std::os::unix::fs::symlink(dir.join("src/main.rc"), dir.join("links/linked.rc"))
            .expect("symlink .rc");
        write(
            &dir,
            "recant.toml",
            &format!("{PACKAGE}[test]\nroots = ['links']\n"),
        );
        passing(
            &scratch,
            &dir,
            r#"
c = checks["test_roots"]
assert c["status"] == "ok" and c["version"] == "1 root, 1 .rc file", c
"#,
        );
    }
    for template in ["minimal", "crypto", "dsp", "ecc"] {
        let proj = scratch.path().join(format!("init_{template}"));
        let init = Command::new(RECANT)
            .args([
                "init",
                proj.to_str().expect("UTF-8 path"),
                "--template",
                template,
            ])
            .output()
            .expect("run recant init");
        assert!(init.status.success(), "{template}: {init:?}");
        passing(
            &scratch,
            &proj,
            r#"
c = checks["test_roots"]
assert c["required"] and c["status"] == "ok", c
assert c["version"].startswith("2 roots, "), c
"#,
        );
    }
}

#[test]
fn doctor_project_validates_dependencies() {
    let scratch = Dir::new();
    let dir = project(
        &scratch,
        "deps",
        "[dependencies]\nzed = 'vendor/zed'\nalpha = { path = 'vendor/alpha' }\n",
    );
    write(&dir, "vendor/zed/lib.rc", SOURCE);
    write(&dir, "vendor/alpha/src/deep/lib.rc", SOURCE);
    passing(
        &scratch,
        &dir,
        r#"
assert doc["required"] == 9 and names[6:9] == ["manifest", "sources", "dependencies"], names
c = checks["dependencies"]
assert c["required"] and c["status"] == "ok" and c["version"] == "2 dependencies", c
assert c["path"] == sys.argv[1] and c["hint"] == "Fix [dependencies] in recant.toml.", c
"#,
    );
    write(
        &dir,
        "recant.toml",
        &format!("{PACKAGE}[dependencies]\nzed = 'vendor/zed'\n"),
    );
    passing(
        &scratch,
        &dir,
        r#"
c = checks["dependencies"]
assert c["status"] == "ok" and c["version"] == "1 dependency", c
"#,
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
            "zed = 'vendor/gone'\nalpha = 'vendor/hollow'\n",
            "missing",
            "missing dependencies: zed (vendor/gone).",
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
        (
            "zed = 'vendor/hollow'\nfile = 'vendor/file.rc'\n",
            "mismatch",
            "file (vendor/file.rc) is not a directory; zed (vendor/hollow) contains no .rc files.",
        ),
    ] {
        write(
            &dir,
            "recant.toml",
            &format!("{PACKAGE}[dependencies]\n{deps}"),
        );
        let out = run(
            &scratch,
            &["--project", dir.to_str().expect("UTF-8 path"), "--json"],
        );
        verify(
            &out,
            1,
            r#"
c = checks["dependencies"]
assert c["required"] and c["status"] == sys.argv[1], c
assert c["path"] is None and c["version"] is None, c
assert sys.argv[2] in c["hint"] and c["hint"].endswith(" Fix [dependencies] in recant.toml."), c
"#,
            &[status, expected],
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
    let order = r#"
project = ["manifest", "sources", "budgets", "params", "energy_lock", "test_roots", "dependencies"]
assert doc["required"] == 13 and doc["optional"] == 5 and names[6:13] == project, names
assert all(checks[n]["required"] for n in project), doc
"#;
    let base = run(&scratch, &["--json"]);
    let code = base.status.code().unwrap_or(-1);
    verify(
        &base,
        code,
        "assert doc['status'] == sys.argv[1] and doc['required'] == 6, doc",
        &["missing"],
    );
    let ok = run(&scratch, &["--project", path, "--json"]);
    verify(
        &ok,
        code,
        &format!(
            r#"{order}
assert all(checks[n]["status"] == "ok" for n in project), doc
assert doc["status"] == "missing" and doc["strict"] is False, doc
assert checks["energy_lock"]["version"] == "2 entries", checks["energy_lock"]
assert checks["test_roots"]["version"] == "2 roots, 2 .rc files", checks["test_roots"]
assert checks["dependencies"]["version"] == "2 dependencies", checks["dependencies"]
assert checks["sources"]["version"] == "3 .rc files", checks["sources"]
"#
        ),
        &[],
    );
    assert_eq!(
        ok.stdout,
        run(&scratch, &["--json", "--project", path]).stdout
    );
    let human = run(&scratch, &["--project", path]);
    assert_eq!(human.status.code(), Some(code), "{human:?}");
    let text = String::from_utf8(human.stdout).expect("UTF-8");
    for expected in [
        "(13 required, 5 optional)\n",
        "energy_lock  required ok       2 entries",
        "test_roots   required ok       2 roots, 2 .rc files",
        "dependencies required ok       2 dependencies",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    for name in ["energy_lock:", "test_roots:", "dependencies:"] {
        assert!(!text.contains(name), "{name}: {text}");
    }
    let strict = run(&scratch, &["--strict", "--project", path, "--json"]);
    verify(
        &strict,
        1,
        &format!(
            r#"{order}
assert doc["strict"] is True and doc["status"] != "ok", doc
assert all(checks[n]["status"] == "ok" for n in project), doc
"#
        ),
        &[],
    );
    let human = run(&scratch, &["--project", path, "--strict"]);
    let text = String::from_utf8(human.stdout).expect("UTF-8");
    assert!(text.contains("(13 required, 5 optional, strict)"), "{text}");

    write(&dir, "energy/lock", "src/main.rc main one\n");
    fs::remove_dir_all(dir.join("tests")).expect("remove a test root");
    fs::remove_dir_all(dir.join("vendor")).expect("remove a dependency");
    let bad = run(&scratch, &["--project", path, "--json"]);
    verify(
        &bad,
        1,
        &format!(
            r#"{order}
assert doc["status"] == "mismatch", doc
assert [checks[n]["status"] for n in project] == ["ok", "ok", "ok", "ok", "mismatch", "missing", "missing"], doc
assert all(checks[n]["path"] is None for n in project[4:]), doc
"#
        ),
        &[],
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

    json(
        &scratch,
        &file_proj,
        1,
        r#"
assert checks["manifest"]["status"] == "ok", checks["manifest"]
assert checks["sources"]["status"] == "ok" and checks["sources"]["version"] == "2 .rc files", checks["sources"]
assert checks["dependencies"]["status"] == "ok" and checks["dependencies"]["version"] == "2 dependencies", checks["dependencies"]
assert checks["test_roots"]["status"] == "mismatch", checks["test_roots"]
assert "bad test roots:" in checks["test_roots"]["hint"] and "dangling.rc" in checks["test_roots"]["hint"], checks["test_roots"]
"#,
    );
    fs::remove_file(file_proj.join("src/dangling.rc")).expect("remove dangling symlink");
    passing(
        &scratch,
        &file_proj,
        r#"
assert checks["sources"]["status"] == "ok" and checks["sources"]["version"] == "2 .rc files", checks["sources"]
assert checks["dependencies"]["status"] == "ok" and checks["dependencies"]["version"] == "2 dependencies", checks["dependencies"]
assert checks["test_roots"]["status"] == "ok" and checks["test_roots"]["version"] == "1 root, 1 .rc file", checks["test_roots"]
"#,
    );

    let dir_proj = scratch.path().join("symlink_dir");
    write(&dir_proj, "recant.toml", PACKAGE);
    std::os::unix::fs::symlink(shared.join("dep_dir"), dir_proj.join("src"))
        .expect("symlink project src dir");
    passing(
        &scratch,
        &dir_proj,
        r#"
assert checks["sources"]["status"] == "ok" and checks["sources"]["version"] == "1 .rc file", checks["sources"]
"#,
    );

    let deep_proj = scratch.path().join("deep_alias");
    write(&deep_proj, "recant.toml", PACKAGE);
    fs::create_dir_all(deep_proj.join("zsrc")).expect("create zsrc");
    std::os::unix::fs::symlink(shared.join("only.rc"), deep_proj.join("zsrc/main.rc"))
        .expect("symlink zsrc/main.rc");
    let hops = scratch.path().join("hops");
    fs::create_dir_all(&hops).expect("create hops");
    let mut prev = deep_proj.join("zsrc");
    for i in 0..39 {
        let next = hops.join(format!("hop_{i:02}"));
        std::os::unix::fs::symlink(&prev, &next).expect("create hop symlink");
        prev = next;
    }
    std::os::unix::fs::symlink(&prev, deep_proj.join("a_alias")).expect("create 40-hop alias");
    passing(
        &scratch,
        &deep_proj,
        r#"
assert checks["sources"]["status"] == "ok" and checks["sources"]["version"] == "1 .rc file", checks["sources"]
"#,
    );

    let chained_dep = scratch.path().join("chained_dep_proj");
    write(
        &chained_dep,
        "recant.toml",
        &format!("{PACKAGE}[dependencies]\nlib = 'vendor/lib'\n"),
    );
    write(&chained_dep, "src/main.rc", SOURCE);
    fs::create_dir_all(chained_dep.join("vendor")).expect("create vendor");
    std::os::unix::fs::symlink(shared.join("dep_dir"), chained_dep.join("vendor/lib"))
        .expect("symlink vendor/lib");
    let proj_hops = scratch.path().join("proj_hops");
    fs::create_dir_all(&proj_hops).expect("create proj_hops");
    let mut proj_prev = chained_dep;
    for i in 0..40 {
        let next = proj_hops.join(format!("proj_{i:02}"));
        std::os::unix::fs::symlink(&proj_prev, &next).expect("create project hop symlink");
        proj_prev = next;
    }
    passing(
        &scratch,
        &proj_prev,
        r#"
assert checks["sources"]["status"] == "ok" and checks["sources"]["version"] == "2 .rc files", checks["sources"]
assert checks["dependencies"]["status"] == "ok" and checks["dependencies"]["version"] == "1 dependency", checks["dependencies"]
"#,
    );
}

#[cfg(unix)]
#[test]
fn doctor_project_surfaces_test_roots_discovery_errors_when_no_files_found() {
    let scratch = Dir::new();
    let dir = project(&scratch, "broken_root", "[test]\nroots = ['broken']\n");
    fs::create_dir_all(dir.join("broken")).expect("create broken root");
    std::os::unix::fs::symlink(dir.join("missing.rc"), dir.join("broken/dangling.rc"))
        .expect("create broken rc symlink");
    json(
        &scratch,
        &dir,
        1,
        r#"
c = checks["test_roots"]
assert c["status"] == "mismatch" and c["path"] is None and c["version"] is None, c
assert "bad test roots:" in c["hint"] and "dangling.rc" in c["hint"], c
assert "contains no .rc files" not in c["hint"], c
assert c["hint"].endswith("Fix test.roots in recant.toml."), c
"#,
    );
}
