use crate::support::{Ran, Temp, examples_dir, recant, recant_in};
use recant_cli::exit::Exit;
use recant_syntax::edition::DEFAULT_EDITION;
use recant_syntax::manifest::Manifest;
use std::fs;
use std::path::Path;
use std::process::Command;

struct Project(Temp);

impl Project {
    fn new() -> Self {
        Self(Temp::new("project"))
    }

    fn path(&self) -> &Path {
        self.0.path()
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn recant(&self, args: &[&str]) -> Ran {
        recant_in(self.path(), args)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.path());
    }
}

fn ok(result: Ran) -> String {
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    result.out
}

#[test]
fn init_check_test_build_and_refuse_to_overwrite() {
    let project = Project::new();
    let dest = project.path().to_str().unwrap();
    ok(recant(&["init", dest, "--name", "demo"]));
    let manifest = Manifest::discover(project.path()).unwrap().unwrap();
    assert_eq!(manifest.name, "demo");
    assert_eq!(manifest.version, "0.1.0");
    assert_eq!(manifest.edition, Some(DEFAULT_EDITION));
    assert_eq!(
        manifest.test_roots.as_deref().unwrap(),
        [Path::new("src"), Path::new("tests")]
    );
    let src = project.path().join("src/main.rc");
    let config = fs::read(manifest.path()).unwrap();
    let original = fs::read(&src).unwrap();

    ok(project.recant(&["check", "src/main.rc"]));
    assert!(ok(project.recant(&["test", "--engine", "both"])).contains("2/2 vectors passed"));
    ok(project.recant(&["build", "src/main.rc", "-o", "main.s"]));
    assert!(!fs::read(project.path().join("main.s")).unwrap().is_empty());
    assert_eq!(
        ok(project.recant(&["run", "src/main.rc", "--backward", "--store", "1"])),
        "[0]\n"
    );

    let refusal = recant(&["init", dest, "--name", "changed"]);
    assert_eq!(refusal.code, Exit::Io, "{refusal:?}");
    assert!(
        refusal.err.contains("recant.toml already exists"),
        "{refusal:?}"
    );
    assert_eq!(
        fs::read(project.path().join("recant.toml")).unwrap(),
        config
    );
    assert_eq!(fs::read(src).unwrap(), original);
}

#[test]
fn default_init_name_and_existing_source_refusal() {
    let project = Project::new();
    project.write("src/main.rc", "procedure main\n  skip\n");
    let refused = project.recant(&["init"]);
    assert_eq!(refused.code, Exit::Io, "{refused:?}");
    assert!(refused.err.contains("main.rc already exists"));
    assert!(!project.path().join("recant.toml").exists());
    assert_eq!(
        fs::read_to_string(project.path().join("src/main.rc")).unwrap(),
        "procedure main\n  skip\n"
    );
    ok(project.recant(&["init", "nested"]));
    let manifest = Manifest::discover(&project.path().join("nested"))
        .unwrap()
        .unwrap();
    assert_eq!(manifest.name, "nested");
}

#[test]
fn named_packages_and_standard_library_work_across_cli_commands() {
    let project = Project::new();
    project.write(
        "recant.toml",
        "[package]\nname = 'app'\nversion = '1'\n\
        [dependencies]\ncalc = { path = 'packages/calc' }\n[test]\nroots = ['src']\n",
    );
    project.write(
        "packages/calc/recant.toml",
        "[package]\nname = 'calc'\nversion = '1'\n\
        [dependencies]\nvalues = '../values'\n",
    );
    project.write("packages/values/core.rc", "const AMOUNT = 3\n");
    project.write(
        "packages/calc/src/math.rc",
        "import \"std/q16_sat.rc\"\nimport \"values/core.rc\"\n\
        procedure bump(struct Sat v)\n  v.val += AMOUNT\n",
    );
    let library = examples_dir().join("scoped/q16_sat.rc");
    project.write(
        "spec/lang/examples/scoped/q16_sat.rc",
        &fs::read_to_string(&library).unwrap(),
    );
    project.write(
        "src/main.rc",
        "import \"calc/math.rc\"\nimport \"std/q16_sat.rc\"\n\
        struct Sat v\nprocedure main\n  call bump(v)\n// run: [0, 0] -> [3, 0]\n",
    );
    project.write("excluded.rc", "procedure main\n  undeclared += 1\n");
    ok(project.recant(&["check", "src/main.rc"]));
    assert_eq!(ok(project.recant(&["run", "src/main.rc"])), "[3, 0]\n");
    assert!(!ok(project.recant(&["build", "src/main.rc"])).is_empty());
    let output = ok(recant_in(
        &project.path().join("src"),
        &["test", "--engine", "both"],
    ));
    assert!(output.contains("1/1 vectors passed"), "{output}");
    assert_eq!(
        project.recant(&["test", "excluded.rc"]).code,
        Exit::Diagnostics
    );

    let output = Command::new(env!("CARGO_BIN_EXE_recant"))
        .current_dir(project.path())
        .env("RECANT_STDLIB", project.path().join("missing-library"))
        .args(["check", "src/main.rc"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(Exit::Diagnostics as i32));
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        error.contains("std/q16_sat.rc") && error.contains("missing-library"),
        "{error}"
    );
}

#[test]
fn uses_manifest_energy_files_with_cli_overrides_and_project_lock() {
    let project = Project::new();
    project.write("recant.toml", "[package]\nname = 'app'\nversion = '1'\n\
        [energy]\nparams = 'energy/params'\nbudgets = 'energy/budgets'\nlock = 'energy/current.lock'\n\
        [test]\nroots = ['src']\n");
    project.write(
        "src/main.rc",
        "// run: [0] -> [1]\nx\nprocedure main\n  x += 1\n",
    );
    project.write(
        "energy/params",
        include_str!("../../../recant-energy/params/stage2_1mhz.params"),
    );
    project.write("energy/budgets", "src/main.rc main data<=20\n");
    project.write("energy/deny", "src/main.rc main data<=0\n");

    let inner = project.path().join("src");
    let run = |args: &[&str]| recant_in(&inner, args);
    let check = ok(run(&["check", "main.rc", "--json"]));
    assert!(
        check.contains("stage2-1MHz") && check.contains("src/main.rc"),
        "{check}"
    );
    assert!(ok(run(&["test", "--json"])).contains("stage2-1MHz"));
    assert!(ok(run(&["cost", "main.rc"])).contains("stage2-1MHz"));
    assert!(ok(run(&["profile", "main.rc", "--energy"])).contains("stage2-1MHz"));
    assert_eq!(
        run(&["check", "main.rc", "--params", "missing.params"]).code,
        Exit::Io
    );
    for cmd in ["check", "build", "cost", "test"] {
        let refused = run(&[cmd, "main.rc", "--budgets", "../energy/deny"]);
        assert_eq!(refused.code, Exit::Diagnostics, "{cmd}: {refused:?}");
    }
    ok(run(&["build", "main.rc"]));
    for args in [&[][..], &["--check"][..]] {
        let result = Command::new(env!("CARGO_BIN_EXE_recant-energy-lock"))
            .current_dir(&inner)
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
    }
    let lock = fs::read_to_string(project.path().join("energy/current.lock")).unwrap();
    let entries = recant_cli::energy_lock::parse(&lock).unwrap();
    assert!(entries.contains_key(&("src/main.rc".into(), "main".into())));
}
