use crate::check_harness::TempDir;
use recant_ast::contracts::Contracted;
use recant_ast::diag::{Code, Diagnostic};
use recant_syntax::contracts;
use recant_syntax::edition::DEFAULT_EDITION;
use recant_syntax::manifest::Manifest;
use std::fs;
use std::path::Path;

const PACKAGE: &str = "[package]\nname = \"example\"\nversion = '0.1.0'\n";

fn project(dir: &TempDir, rest: &str) {
    dir.write("recant.toml", &format!("{PACKAGE}{rest}"));
}

fn read(path: &Path) -> Result<Contracted, Vec<Diagnostic>> {
    let source = fs::read_to_string(path).unwrap();
    contracts::parse_file(path, &source)
}

#[test]
fn discovers_manifest_reads_all_tables_and_stops_at_git_boundary() {
    let dir = TempDir::new("manifest");
    let path = dir.write(
        "recant.toml",
        &format!(
            "{PACKAGE}edition = \"{DEFAULT_EDITION}\"\n\
             [dependencies]\n\
             math = {{ path = \"../math#local\" }} # keep the hash inside the string\n\
             fft = '/opt/fft'\n\
             [energy]\n\
             params = \"params/a.params\"\n\
             budgets = \"budgets\"\n\
             lock = \"energy.lock\"\n\
             [test]\n\
             roots = [\n  \"src\", # include both roots\n  'tests',\n]\n"
        )
        .replace('\n', "\r\n"),
    );
    let app = dir.write("src/deep/main.rc", "");
    let manifest = Manifest::discover(app.parent().unwrap()).unwrap().unwrap();
    assert_eq!(manifest.path(), path);
    assert_eq!(manifest.name, "example");
    assert_eq!(manifest.version, "0.1.0");
    assert_eq!(manifest.edition, Some(DEFAULT_EDITION));
    assert_eq!(manifest.dependencies["math"], Path::new("../math#local"));
    assert_eq!(manifest.dependencies["fft"], Path::new("/opt/fft"));
    assert_eq!(
        manifest.energy.params.unwrap(),
        Path::new("params/a.params")
    );
    assert_eq!(manifest.energy.budgets.unwrap(), Path::new("budgets"));
    assert_eq!(manifest.energy.lock.unwrap(), Path::new("energy.lock"));
    assert_eq!(
        manifest.test_roots.unwrap(),
        [Path::new("src"), Path::new("tests")]
    );
    let git = dir.write("nested/.git", "gitdir: ../worktrees/nested\n");
    assert!(Manifest::discover(git.parent().unwrap()).unwrap().is_none());
}

#[test]
fn rejects_invalid_manifests_with_path_and_line() {
    let dir = TempDir::new("manifest-errors");
    for (suffix, line, detail) in [
        ("edition = \"2010\"\n", 4, "unsupported edition"),
        ("name = 'again'\n", 4, "duplicate key"),
        ("[package]\n", 4, "duplicate table"),
        ("[enrgy]\n", 4, "unknown table"),
        ("[energy]\nlockfile = \"x\"\n", 5, "unknown key"),
        (
            "[dependencies]\nmath = { url = \"remote\" }\n",
            5,
            "url dependency requires 'sha256'",
        ),
        ("[dependencies]\nstd = 'local'\n", 5, "reserved"),
        (
            "[test]\nroots = ['src',\n 42]\n",
            6,
            "expected a quoted string",
        ),
        ("[test]\nroots = ['src'] extra\n", 5, "expected end of line"),
    ] {
        project(&dir, suffix);
        let app = dir.write("src/main.rc", "procedure main\n  skip\n");
        let error = Manifest::discover(app.parent().unwrap()).unwrap_err();
        assert_eq!(error.line, Some(line), "{error}");
        assert!(
            error.to_string().contains(&format!("recant.toml:{line}:")),
            "{error}"
        );
        assert!(error.message.contains(detail), "{error}");
        assert!(read(&app).err().unwrap()[0].message.contains(detail));
    }
}

#[test]
fn imports_real_standard_library_and_local_packages_through_a_diamond() {
    let dir = TempDir::new("manifest-diamond");
    project(
        &dir,
        "[dependencies]\nleft = 'left'\nright = { path = 'right' }\n",
    );
    dir.write(
        "left/recant.toml",
        &format!("{PACKAGE}[dependencies]\ncommon = '../shared'\n"),
    );
    dir.write(
        "right/recant.toml",
        &format!("{PACKAGE}[dependencies]\ncommon = '../shared'\n"),
    );
    dir.write("shared/math.rc", "const INCREMENT = 3\n");
    dir.write(
        "left/src/math.rc",
        "import \"common/math.rc\"\nconst LEFT = INCREMENT\n",
    );
    dir.write(
        "right/math.rc",
        "import \"common/math.rc\"\nconst RIGHT = INCREMENT\n",
    );
    dir.write("right/src/math.rc", "ignored invalid source\n");
    let checkout =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/examples/scoped/q16_sat.rc");
    dir.write(
        "spec/lang/examples/scoped/q16_sat.rc",
        &fs::read_to_string(checkout).unwrap(),
    );
    let app = dir.write(
        "src/main.rc",
        "import \"left/math.rc\"\nimport \"right/math.rc\"\nimport \"std/q16_sat.rc\"\n\
         struct Sat x\nprocedure main\n  x.val += LEFT + RIGHT\n",
    );
    let parsed = read(&app).unwrap();
    assert_eq!(parsed.program.vars[0].text, "x__val");
    assert_eq!(parsed.edition, DEFAULT_EDITION);
}

#[test]
fn reports_named_cycles_and_rejects_traversal_even_if_the_target_exists() {
    let dir = TempDir::new("manifest-cycle");
    project(&dir, "[dependencies]\nmath = 'lib'\n");
    dir.write("lib/a.rc", "import \"math/b.rc\"\n");
    dir.write("lib/b.rc", "import \"./a.rc\"\n");
    let app = dir.write(
        "src/main.rc",
        "import \"math/a.rc\"\nprocedure main\n  skip\n",
    );
    let errors = read(&app).err().unwrap();
    assert!(
        errors.iter().any(|d| d.code == Code::Import
            && d.message
                .contains("import cycle: math/a.rc -> math/b.rc -> ")),
        "{errors:?}"
    );
    dir.write("outside.rc", "const ESCAPED = 8\n");
    let test = |path: &str, detail: &str| {
        let app = dir.write(
            "src/main.rc",
            &format!("import \"{path}\"\nprocedure main\n  skip\n"),
        );
        let errors = read(&app).err().unwrap();
        assert!(
            errors
                .iter()
                .any(|d| d.code == Code::Import && d.message.contains(detail)),
            "{errors:?}"
        );
    };
    test("math/../outside.rc", "path inside its module root");
    test("missing/outside.rc", "unknown dependency");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("../outside.rc", app.with_file_name("../lib/link.rc")).unwrap();
        test("math/link.rc", "escapes its module root");
    }
}

#[test]
fn checks_imported_source_editions_and_contracts_with_import_diagnostics() {
    let dir = TempDir::new("manifest-edition");
    project(
        &dir,
        &format!("edition = \"{DEFAULT_EDITION}\"\n[dependencies]\nmath = 'lib'\n"),
    );
    let app = dir.write(
        "src/main.rc",
        "import \"math/a.rc\"\nx\nprocedure main\n  call bump(x)\n",
    );
    dir.write(
        "lib/a.rc",
        "edition \"2010\"\nprocedure bump(v)\n  v += 1\n",
    );
    let errors = read(&app).err().unwrap();
    assert_eq!(errors[0].code, Code::UnknownEdition);
    assert!(errors[0].message.contains("math/a.rc"));
    dir.write("lib/a.rc", &format!(
        "edition \"{DEFAULT_EDITION}\"\nprocedure bump(v)\n  ensures missing == old(v)\n  v += 1\n"
    ));
    let errors = read(&app).err().unwrap();
    assert!(
        errors
            .iter()
            .any(|d| d.code == Code::ContractScope && d.message.contains("math/a.rc")),
        "{errors:?}"
    );
}

#[test]
fn malformed_and_absent_dependency_manifests_are_cached_per_parse() {
    let dir = TempDir::new("manifest-cache-errors");
    project(
        &dir,
        "edition = \"2027\"\n[dependencies]\ndep = { path = \"vendor/dep\" }\n",
    );
    let dep_manifest = dir.write("vendor/dep/recant.toml", "[first]\n");
    dir.write(
        "vendor/dep/src/a.rc",
        "edition \"2027\"\nconst A: u32 = 1\n",
    );
    dir.write(
        "vendor/dep/src/b.rc",
        "edition \"2027\"\nconst B: u32 = 2\n",
    );
    let main_src = "edition \"2027\"\nimport \"dep/a.rc\" as a\nimport \"dep/b.rc\" as b\nx: u32\nfn main() {\n  x += a::A + b::B\n}\n";
    let app = dir.write("main.rc", main_src);

    let errors = recant_syntax::contracts::parse_file_with(&app, main_src, &|path| {
        if path.ends_with("b.rc") {
            std::fs::write(&dep_manifest, "[second]\n")?;
        }
        std::fs::read_to_string(path)
    })
    .expect_err("malformed dependency manifest must fail");
    let import_errors: Vec<&str> = errors
        .iter()
        .filter(|d| d.code == Code::Import)
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(import_errors.len(), 2, "{errors:?}");
    for msg in &import_errors {
        assert!(msg.contains("first"), "{msg}");
        assert!(!msg.contains("second"), "{msg}");
    }

    std::fs::remove_file(&dep_manifest).expect("remove malformed manifest");
    let ok = recant_syntax::contracts::parse_file_with(&app, main_src, &|path| {
        if path.ends_with("b.rc") {
            std::fs::write(&dep_manifest, "[second]\n")?;
        }
        std::fs::read_to_string(path)
    });
    assert!(ok.is_ok(), "absent manifest cache missed: {ok:?}");

    let sub_dir = TempDir::new("manifest-root-absent");
    project(&sub_dir, "edition = \"2027\"\n");
    sub_dir.write("src/a.rc", "edition \"2027\"\nconst A: u32 = 1\n");
    sub_dir.write("src/b.rc", "edition \"2027\"\nconst B: u32 = 2\n");
    let sub_main = "edition \"2027\"\nimport \"a.rc\" as a\nimport \"b.rc\" as b\nx: u32\nfn main() {\n  x += a::A + b::B\n}\n";
    let sub_app = sub_dir.write("src/main.rc", sub_main);
    let sub_manifest = sub_app.with_file_name("recant.toml");
    let root_cached = recant_syntax::contracts::parse_file_with(&sub_app, sub_main, &|path| {
        if path.ends_with("a.rc") {
            std::fs::write(&sub_manifest, "[second]\n")?;
        }
        std::fs::read_to_string(path)
    });
    assert!(
        root_cached.is_ok(),
        "root discovery absent manifest must stay cached during imports: {root_cached:?}"
    );
}
