use crate::support::{Temp, recant, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

const RAW: &str = "edition \"2027\"\nx:u32\nfn main(){x+=1}\n";
const FORMATTED: &str = "edition \"2027\"\n\nx: u32\nfn main() {\n  x += 1\n}\n";

struct Directory(Temp);

impl Directory {
    fn new() -> Self {
        let temp = Temp::new("fmt-project");
        fs::create_dir_all(temp.path()).unwrap();
        Self(temp)
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.0.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        fs::remove_dir_all(self.0.path()).unwrap();
    }
}

fn stdin(args: &[&str], source: &str) -> std::process::Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(source.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn fmt_stdout_stdin_and_check() {
    let file = Temp::with("fmt.rc", RAW);
    let path = file.path().to_str().unwrap();
    let result = recant(&["fmt", path]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert_eq!(result.out, FORMATTED);
    assert_eq!(fs::read_to_string(file.path()).unwrap(), RAW);
    let result = stdin(&["fmt", "-"], RAW);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, FORMATTED.as_bytes());
    for (text, code) in [(RAW, 1), (FORMATTED, 0)] {
        let result = stdin(&["fmt", "--check", "-"], text);
        assert_eq!(result.status.code(), Some(code), "{result:?}");
    }
    let result = recant(&["fmt", "--check", path]);
    assert_eq!(result.code, Exit::Diagnostics);
    assert_eq!(result.out, format!("{path}\n"));
    assert_eq!(fs::read_to_string(file.path()).unwrap(), RAW);
}

#[test]
fn fmt_write_is_idempotent_and_discovery_is_sorted() {
    let dir = Directory::new();
    for path in [
        "z.rc",
        "a/b.rc",
        ".hidden/no.rc",
        "target/no.rc",
        "skip.txt",
    ] {
        dir.write(path, RAW);
    }
    let root = dir.0.path();
    let result = recant_in(root, &["fmt", "--check", "."]);
    assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
    assert_eq!(result.out, "./a/b.rc\n./z.rc\n");
    let result = recant_in(root, &["fmt", "--check", "z.rc", "a/b.rc", "z.rc"]);
    assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
    assert_eq!(result.out, "a/b.rc\nz.rc\n");
    assert_eq!(recant_in(root, &["fmt", "--write"]).code, Exit::Ok);
    let modified = fs::metadata(root.join("z.rc")).unwrap().modified().unwrap();
    assert_eq!(
        recant_in(root, &["fmt", "--write", "z.rc", "a/b.rc"]).code,
        Exit::Ok
    );
    assert_eq!(
        fs::metadata(root.join("z.rc")).unwrap().modified().unwrap(),
        modified
    );
    assert_eq!(recant_in(root, &["fmt", "--check"]).code, Exit::Ok);
    for path in ["z.rc", "a/b.rc"] {
        assert_eq!(fs::read_to_string(root.join(path)).unwrap(), FORMATTED);
    }
    for path in [".hidden/no.rc", "target/no.rc", "skip.txt"] {
        assert_eq!(fs::read_to_string(root.join(path)).unwrap(), RAW);
    }
}

#[test]
fn fmt_uses_manifest_roots_from_subdirectories() {
    let dir = Directory::new();
    dir.write("recant.toml", "[package]\nname = \"format\"\nversion = \"0.1.0\"\nedition = \"2027\"\n[test]\nroots = [\"src\"]\n");
    dir.write("src/main.rc", RAW);
    dir.write("outside.rc", RAW);
    let root = dir.0.path();
    assert_eq!(
        recant_in(&root.join("src"), &["fmt", "--check"]).code,
        Exit::Diagnostics
    );
    let result = recant_in(&root.join("src"), &["fmt", "--write"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert_eq!(recant_in(root, &["fmt", "--check"]).code, Exit::Ok);
    assert_eq!(fs::read_to_string(root.join("outside.rc")).unwrap(), RAW);
}

#[test]
fn fmt_rejects_invalid_usage_and_never_writes_on_parse_failure() {
    let dir = Directory::new();
    dir.write("good.rc", RAW);
    dir.write("zbad.rc", "fn main( {");
    for (args, expected) in [
        (vec!["fmt"], Exit::Usage),
        (vec!["fmt", "."], Exit::Usage),
        (vec!["fmt", "good.rc", "zbad.rc"], Exit::Usage),
        (vec!["fmt", "--check", "--write"], Exit::Usage),
        (vec!["fmt", "--write", "-"], Exit::Usage),
        (vec!["fmt", "--check", "--check"], Exit::Usage),
        (vec!["fmt", "--unknown"], Exit::Usage),
        (vec!["fmt", "--check", "-", "-"], Exit::Usage),
        (vec!["fmt", "missing.rc"], Exit::Io),
        (vec!["fmt", "--write", "missing.rc"], Exit::Io),
        (vec!["fmt", "--check", "missing.rc"], Exit::Io),
        (vec!["fmt", "zbad.rc"], Exit::Diagnostics),
        (vec!["fmt", "--check", "zbad.rc"], Exit::Diagnostics),
        (
            vec!["fmt", "--write", "good.rc", "zbad.rc"],
            Exit::Diagnostics,
        ),
    ] {
        let result = recant_in(dir.0.path(), &args);
        assert_eq!(result.code, expected, "{args:?}: {result:?}");
        assert!(!result.err.is_empty());
        if args == vec!["fmt", "."] {
            assert!(result.err.contains("directory"), "{result:?}");
        }
        if args == vec!["fmt", "missing.rc"] {
            assert!(!result.err.contains("directories"), "{result:?}");
        }
        assert_eq!(
            fs::read_to_string(dir.0.path().join("good.rc")).unwrap(),
            RAW
        );
    }
    assert_eq!(stdin(&["fmt", "-"], "fn main( {").status.code(), Some(1));
    dir.write("--check.rc", RAW);
    let result = recant_in(dir.0.path(), &["fmt", "--", "--check.rc"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

#[test]
fn fmt_help_completions_and_man_are_registered() {
    for args in [vec!["--help"], vec!["fmt", "--help"], vec!["fmt", "-h"]] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok);
        assert!(result.out.contains("recant fmt FILE.rc|-"));
        assert!(
            result
                .out
                .contains("recant fmt --check|--write|--diff [--json]")
        );
    }
    for shell in ["bash", "zsh", "fish"] {
        let result = recant(&["completions", shell]);
        assert_eq!(result.code, Exit::Ok);
        assert!(result.out.contains("fmt"));
        assert!(result.out.contains("write"));
    }
    let result = recant(&["man", "recant"]);
    assert_eq!(result.code, Exit::Ok);
    assert!(result.out.contains("fmt"));
    assert!(
        result
            .out
            .contains("Write canonical source formatting in place")
    );
}
