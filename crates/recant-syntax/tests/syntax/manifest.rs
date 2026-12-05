use crate::imports::TempDir;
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
            "requires only 'path'",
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
