//! `recant init --edition --template --json` (#1382): every template passes
//! check, test, fmt, lint and doc as written; the lib template's bindings
//! compile and run as C; bad flags are usage errors; and a refused init
//! leaves no file behind.

use crate::bindgen_native::compile;
use crate::support::{Ran, Temp, recant, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;
use std::process::Command;

struct Project(Temp);

impl Project {
    fn new() -> Self {
        Self(Temp::new("init-v2"))
    }

    fn path(&self) -> &Path {
        self.0.path()
    }

    fn init(&self, flags: &[&str]) -> Ran {
        let mut args = vec!["init", self.path().to_str().unwrap()];
        args.extend_from_slice(flags);
        recant(&args)
    }

    fn files(&self) -> Vec<String> {
        let mut out = Vec::new();
        for dir in ["", "src", "tests"] {
            let Ok(entries) = fs::read_dir(self.path().join(dir)) else {
                continue;
            };
            for entry in entries {
                let entry = entry.unwrap();
                if entry.file_type().unwrap().is_file() {
                    let name = entry.file_name().into_string().unwrap();
                    out.push(if dir.is_empty() {
                        name
                    } else {
                        format!("{dir}/{name}")
                    });
                }
            }
        }
        out.sort();
        out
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

fn python_json(text: &str, assertions: &str) {
    let file = Temp::with("init-v2.json", text);
    let parsed = Command::new("python3")
        .args([
            "-I",
            "-c",
            &format!("import json,sys\ns=json.load(sys.stdin)\n{assertions}"),
        ])
        .stdin(fs::File::open(file.path()).unwrap())
        .output()
        .unwrap();
    assert!(
        parsed.status.success(),
        "{text}\n{}",
        String::from_utf8_lossy(&parsed.stderr)
    );
}

const CASES: [(&[&str], &str, &str, &[&str]); 6] = [
    (&[], "2026", "minimal", &["recant.toml", "src/main.rc"]),
    (
        &["--edition", "2027"],
        "2027",
        "minimal",
        &["recant.toml", "src/main.rc"],
    ),
    (
        &["--template", "crypto"],
        "2027",
        "crypto",
        &["recant.toml", "src/main.rc"],
    ),
    (
        &["--template", "dsp", "--edition", "2027"],
        "2027",
        "dsp",
        &["recant.toml", "src/main.rc"],
    ),
    (
        &["--template", "ecc"],
        "2027",
        "ecc",
        &["recant.toml", "src/main.rc"],
    ),
    (
        &["--template", "lib"],
        "2027",
        "lib",
        &[
            "recant.toml",
            "src/lib.rc",
            "src/main.rc",
            "tests/roundtrip.rc",
        ],
    ),
];

fn check_project(project: &Project, files: &[&str]) {
    let vectors = files.iter().filter(|f| f.ends_with(".rc")).count();
    let docs = Temp::new("init-v2-docs");
    for file in files.iter().filter(|f| f.ends_with(".rc")) {
        ok(recant_in(project.path(), &["check", file]));
        let lint = ok(recant_in(project.path(), &["lint", file]));
        assert!(lint.contains("0 unfixed lints"), "{file}: {lint}");
        let out = docs.path().to_str().unwrap();
        ok(recant_in(project.path(), &["doc", file, "--out", out]));
    }
    let _ = fs::remove_dir_all(docs.path());
    ok(recant_in(project.path(), &["fmt", "--check"]));
    let test = ok(recant_in(
        project.path(),
        &["test", "--opt", "--engine", "both"],
    ));
    assert!(
        test.contains(&format!("PASS  {vectors} files (0 failed)")) && test.contains("(0 failed)"),
        "{test}"
    );
}

#[test]
fn init_v2_every_template_passes_check_test_fmt_lint_and_doc() {
    for (flags, edition, template, files) in CASES {
        let human = Project::new();
        let said = ok(human.init(flags));
        assert!(
            said.contains(&format!("(template {template}, edition {edition})")),
            "{said}"
        );
        assert_eq!(human.files(), files);
        let manifest = fs::read_to_string(human.path().join("recant.toml")).unwrap();
        assert!(manifest.contains(&format!("edition = \"{edition}\"")));
        assert!(human.path().join("tests").is_dir());
        check_project(&human, files);

        let machine = Project::new();
        let mut args = flags.to_vec();
        args.extend(["--json", "--name", "demo \"q\""]);
        let out = ok(machine.init(&args));
        let want: Vec<String> = files.iter().map(|f| format!("{f:?}")).collect();
        python_json(
            &out,
            &format!(
                "assert list(s)==['schema','ok','dir','name','edition','template','files'], s\n\
                 assert s['schema']=='recant.init.v1' and s['ok'] is True\n\
                 assert s['dir']=={:?} and s['name']=='demo \"q\"'\n\
                 assert s['edition']=='{edition}' and s['template']=='{template}'\n\
                 assert s['files']==[{}]",
                machine.path().to_str().unwrap(),
                want.join(",")
            ),
        );
        assert_eq!(machine.files(), files);
        for file in files.iter().filter(|f| f.ends_with(".rc")) {
            assert_eq!(
                fs::read(human.path().join(file)).unwrap(),
                fs::read(machine.path().join(file)).unwrap()
            );
        }
    }
}

#[test]
fn init_v2_templates_use_the_standard_library_and_2027_syntax() {
    for (template, import) in [
        ("crypto", "import \"std/crypto.rc\""),
        ("dsp", "import \"std/transform.rc\""),
        ("ecc", "import \"std/ecc.rc\""),
    ] {
        let project = Project::new();
        ok(project.init(&["--template", template]));
        let main = fs::read_to_string(project.path().join("src/main.rc")).unwrap();
        for part in [
            "edition \"2027\"",
            import,
            "#[budget(erased_bits <= 0)]",
            "///",
            "// run:",
        ] {
            assert!(main.contains(part), "{template}: missing {part}\n{main}");
        }
    }
    let legacy = Project::new();
    ok(legacy.init(&[]));
    assert_eq!(
        fs::read_to_string(legacy.path().join("src/main.rc")).unwrap(),
        "// run: [0] -> [1]\n// run: [4294967295] -> [0]\n\n\
         x\n\nprocedure main\n  ensures x == old(x) + 1\n  x += 1\n"
    );
}

#[test]
fn init_v2_lib_bindings_compile_and_run_as_c() {
    let project = Project::new();
    ok(project.init(&["--template", "lib"]));
    let header = ok(recant_in(
        project.path(),
        &["bindgen", "src/main.rc", "--lang", "c", "--name", "kernel"],
    ));
    compile(
        "c",
        &header,
        "KernelState s = {0};\n\
         s.count = 4294967295u;\n\
         assert(kernel_forward(&s) == 0);\n\
         assert(s.count == 6u);\n\
         assert(kernel_backward(&s) == 0);\n\
         assert(s.count == 4294967295u);\n",
    );
}

#[test]
fn init_v2_bad_flags_are_usage_errors_and_write_nothing() {
    for (flags, message) in [
        (&["--template", "rust"][..], "unknown template"),
        (&["--edition", "2028"], "unsupported edition"),
        (
            &["--edition", "2026", "--template", "crypto"],
            "requires edition",
        ),
        (
            &["--edition", "2026", "--template", "lib"],
            "requires edition",
        ),
        (&["--template", "ecc", "--template", "ecc"], "given twice"),
        (&["--edition", "2027", "--edition", "2027"], "given twice"),
        (&["--name", "a", "--name", "b"], "given twice"),
        (&["--json", "--json"], "given twice"),
        (&["--template"], "requires a value"),
        (&["--edition", "--json"], "requires a value"),
        (&["--force"], "no flag"),
    ] {
        let project = Project::new();
        let refused = project.init(flags);
        assert_eq!(refused.code, Exit::Usage, "{flags:?}: {refused:?}");
        assert!(refused.err.contains(message), "{flags:?}: {refused:?}");
        assert!(!project.path().exists(), "{flags:?}");
    }
}

#[test]
fn init_v2_refusals_roll_back_and_keep_existing_files() {
    for (template, existing) in [
        ("lib", "recant.toml"),
        ("lib", "src/main.rc"),
        ("lib", "src/lib.rc"),
        ("lib", "tests/roundtrip.rc"),
        ("crypto", "src/main.rc"),
        ("minimal", "recant.toml"),
    ] {
        let project = Project::new();
        let path = project.path().join(existing);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"keep me\n").unwrap();
        let refused = project.init(&["--template", template, "--json"]);
        assert_eq!(refused.code, Exit::Io, "{existing}: {refused:?}");
        assert!(
            refused.err.contains(&format!("{existing} already exists")),
            "{refused:?}"
        );
        assert!(refused.out.is_empty(), "{refused:?}");
        assert_eq!(fs::read(&path).unwrap(), b"keep me\n");
        assert_eq!(project.files(), [existing]);
    }
    let blocker = Project::new();
    fs::create_dir_all(blocker.path()).unwrap();
    let file = blocker.path().join("file");
    fs::write(&file, b"not a dir\n").unwrap();
    let nested = file.join("nested");
    let refused = recant(&["init", nested.to_str().unwrap()]);
    assert_eq!(refused.code, Exit::Io, "{refused:?}");
    assert!(
        refused
            .err
            .contains(&format!("{}: not a directory", file.display())),
        "{refused:?}"
    );
    assert_eq!(fs::read(&file).unwrap(), b"not a dir\n");
    #[cfg(unix)]
    {
        let project = Project::new();
        let outside = Project::new();
        fs::create_dir_all(project.path()).unwrap();
        fs::create_dir_all(outside.path()).unwrap();
        std::os::unix::fs::symlink(outside.path(), project.path().join("src")).unwrap();
        let refused = project.init(&["--template", "minimal"]);
        assert_eq!(refused.code, Exit::Io, "{refused:?}");
        assert!(refused.err.contains("not a directory"), "{refused:?}");
        assert!(!outside.path().join("main.rc").exists());
        assert!(!project.path().join("recant.toml").exists());
    }
}

#[test]
fn init_v2_flags_appear_in_help_man_and_completions() {
    let words = [
        "--edition",
        "--template",
        "--json",
        "minimal",
        "crypto",
        "dsp",
        "ecc",
        "lib",
    ];
    for args in [
        vec!["--help"],
        vec!["init", "--help"],
        vec!["man", "recant"],
    ] {
        let out = ok(recant(&args)).replace("\\-", "-");
        for word in words {
            assert!(out.contains(word), "{args:?}: missing {word}");
        }
    }
    for shell in ["bash", "zsh", "fish"] {
        let out = ok(recant(&["completions", shell]));
        let flags = words[..3].iter().map(|w| w.trim_start_matches('-'));
        for word in flags
            .chain(words[3..].iter().copied())
            .chain(["2026", "2027"])
        {
            assert!(out.contains(word), "{shell}: missing {word}");
        }
    }
}
