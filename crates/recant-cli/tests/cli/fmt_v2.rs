use crate::support::{Temp, recant, recant_in};
use recant_cli::exit::Exit;
use recant_syntax::render::string;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const RAW: &str = "edition \"2027\"\nx:u32\nfn main(){x+=1}";
const FORMATTED: &str = "edition \"2027\"\n\nx: u32\nfn main() {\n  x += 1\n}\n";
const RAW_DIFF: &str = "@@ -1,3 +1,6 @@
 edition \"2027\"
-x:u32
-fn main(){x+=1}
\\ No newline at end of file
+
+x: u32
+fn main() {
+  x += 1
+}
";

struct Directory(Temp);

impl Directory {
    fn new() -> Self {
        let temp = Temp::new("fmt-v2");
        fs::create_dir_all(temp.path()).unwrap();
        Self(temp)
    }

    fn root(&self) -> &Path {
        self.0.path()
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.root().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.root().join(path)).unwrap()
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        fs::remove_dir_all(self.root()).unwrap();
    }
}

fn piped(program: &str, dir: &Path, args: &[&str], input: &str) -> Output {
    let mut child = Command::new(program)
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Err(err) = child.stdin.take().unwrap().write_all(input.as_bytes()) {
        assert_eq!(err.kind(), std::io::ErrorKind::BrokenPipe, "{err}");
    }
    child.wait_with_output().unwrap()
}

fn stdin(dir: &Path, args: &[&str], source: &str) -> Output {
    piped(env!("CARGO_BIN_EXE_recant"), dir, args, source)
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn json(out: &str) -> String {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let args = ["-m", "json.tool", "--sort-keys", "--compact"];
    let result = piped("python3", dir, &args, out);
    assert!(result.status.success(), "{out}: {result:?}");
    text(&result.stdout).trim_end().to_owned()
}

#[cfg(unix)]
fn leftovers(root: &Path) -> usize {
    let entries = fs::read_dir(root).unwrap();
    let names = entries.map(|e| e.unwrap().file_name());
    names
        .filter(|name| name.to_string_lossy().starts_with(".recant-fmt-"))
        .count()
}

fn header(path: &str) -> String {
    format!("--- a/{path}\n+++ b/{path}\n")
}

fn multi_hunk() -> String {
    let mut lines = vec!["edition \"2027\"", "", "x: u32", "fn first(){x+=1}"];
    for _ in 0..3 {
        lines.extend(["fn same() {", "  x += 1", "}"]);
    }
    lines.push("fn main(){x+=1}");
    lines.join("\n") + "\n"
}

#[test]
fn fmt_diff_prints_unified_hunks_that_patch_applies() {
    let dir = Directory::new();
    dir.write("clean.rc", FORMATTED);
    dir.write("a.rc", RAW);
    dir.write("b.rc", &multi_hunk());
    let root = dir.root();
    let result = recant_in(root, &["fmt", "--diff", "clean.rc"]);
    assert_eq!((result.code, result.out.as_str()), (Exit::Ok, ""));
    let result = recant_in(root, &["fmt", "--diff", "clean.rc", "a.rc"]);
    assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
    assert_eq!(result.out, header("a.rc") + RAW_DIFF);
    let result = recant_in(root, &["fmt", "--diff", "b.rc"]);
    assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
    let expected = header("b.rc")
        + "@@ -1,7 +1,9 @@\n edition \"2027\"\n \n x: u32\n-fn first(){x+=1}\n+fn first() {\n+  x += 1\n+}\n fn same() {\n   x += 1\n }\n"
        + "@@ -11,4 +13,6 @@\n fn same() {\n   x += 1\n }\n-fn main(){x+=1}\n+fn main() {\n+  x += 1\n+}\n";
    assert_eq!(result.out, expected);
    let canonical: Vec<String> = ["a.rc", "b.rc"]
        .iter()
        .map(|p| recant_in(root, &["fmt", p]).out)
        .collect();
    let all = recant_in(root, &["fmt", "--diff", "."]);
    assert_eq!(all.code, Exit::Diagnostics);
    assert_eq!(all.out.matches("--- a/./").count(), 2, "{all:?}");
    let patch = recant_in(root, &["fmt", "--diff", "a.rc", "b.rc", "clean.rc"]).out;
    let applied = piped("patch", root, &["-p1", "--batch"], &patch);
    assert!(applied.status.success(), "{applied:?}");
    assert_eq!(dir.read("a.rc"), canonical[0]);
    assert_eq!(dir.read("b.rc"), canonical[1]);
    assert_eq!(recant_in(root, &["fmt", "--check"]).code, Exit::Ok);
    let result = recant_in(root, &["fmt", "--diff"]);
    assert_eq!((result.code, result.out.as_str()), (Exit::Ok, ""));
}

#[test]
fn fmt_diff_uses_manifest_roots_and_named_stdin() {
    let dir = Directory::new();
    dir.write("recant.toml", "[package]\nname = \"format\"\nversion = \"0.1.0\"\nedition = \"2027\"\n[test]\nroots = [\"src\"]\n");
    dir.write("src/main.rc", RAW);
    dir.write("outside.rc", RAW);
    let result = recant_in(&dir.root().join("src"), &["fmt", "--diff"]);
    assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
    assert_eq!(result.out.matches("--- a/").count(), 1, "{result:?}");
    assert!(result.out.contains("main.rc\n"), "{result:?}");
    assert!(!result.out.contains("outside"), "{result:?}");
    let args = ["fmt", "--diff", "--stdin-filepath", "src/in.rc", "-"];
    let result = stdin(dir.root(), &args, RAW);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert_eq!(text(&result.stdout), header("src/in.rc") + RAW_DIFF);
    let result = stdin(dir.root(), &["fmt", "--diff", "-"], FORMATTED);
    assert_eq!((result.status.code(), result.stdout.len()), (Some(0), 0));
    let result = stdin(dir.root(), &["fmt", "--diff", "-"], RAW);
    assert!(text(&result.stdout).starts_with(&header("-")), "{result:?}");
}

#[test]
fn fmt_json_reports_check_write_and_diff() {
    let dir = Directory::new();
    dir.write("a.rc", FORMATTED);
    dir.write("b.rc", RAW);
    let root = dir.root();
    let files = r#"[{"changed":false,"path":"a.rc"},{"changed":true,"path":"b.rc"}]"#;
    let dirty = format!(r#""changed":1,"checked":2,"clean":false,"files":{files}"#);
    let result = recant_in(root, &["fmt", "--check", "--json", "a.rc", "b.rc"]);
    assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
    assert_eq!(
        json(&result.out),
        format!(r#"{{{dirty},"mode":"check","schema":"recant.fmt.v1"}}"#)
    );
    let result = recant_in(root, &["fmt", "--json", "--diff", "a.rc", "b.rc"]);
    assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
    let expected = format!(
        r#"{{"schema":"recant.fmt.v1","mode":"diff","clean":false,"checked":2,"changed":1,"files":[{{"path":"a.rc","changed":false}},{{"path":"b.rc","changed":true,"diff":{}}}]}}"#,
        string(&(header("b.rc") + RAW_DIFF))
    );
    assert_eq!(json(&result.out), json(&expected));
    assert!(result.out.contains(r#"edition \"2027\"\n"#), "{result:?}");
    let result = recant_in(root, &["fmt", "--write", "--json", "a.rc", "b.rc"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert_eq!(
        json(&result.out),
        format!(r#"{{{dirty},"mode":"write","schema":"recant.fmt.v1"}}"#)
    );
    assert_eq!(dir.read("b.rc"), FORMATTED);
    let clean = r#""changed":0,"checked":2,"clean":true,"files":[{"changed":false,"path":"a.rc"},{"changed":false,"path":"b.rc"}]"#;
    for mode in ["check", "write", "diff"] {
        let flag = format!("--{mode}");
        let result = recant_in(root, &["fmt", "--json", &flag, "a.rc", "b.rc"]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        assert_eq!(
            json(&result.out),
            format!(r#"{{{clean},"mode":"{mode}","schema":"recant.fmt.v1"}}"#)
        );
    }
    let args = [
        "fmt",
        "--check",
        "--json",
        "--stdin-filepath",
        "q\"t\\.rc",
        "-",
    ];
    let result = stdin(root, &args, RAW);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert_eq!(
        json(&text(&result.stdout)),
        r#"{"changed":1,"checked":1,"clean":false,"files":[{"changed":true,"path":"q\"t\\.rc"}],"mode":"check","schema":"recant.fmt.v1"}"#
    );
}

#[test]
fn fmt_stdin_filepath_names_stdin_everywhere() {
    let dir = Directory::new();
    let root = dir.root();
    let named = ["fmt", "--stdin-filepath", "src/named.rc", "-"];
    let result = stdin(root, &named, RAW);
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert_eq!(text(&result.stdout), FORMATTED);
    let result = stdin(root, &named, "fn main( {");
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(
        text(&result.stderr).starts_with("recant: src/named.rc: 1:"),
        "{result:?}"
    );
    let args = ["fmt", "--check", "--stdin-filepath=src/named.rc", "-"];
    let result = stdin(root, &args, RAW);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert_eq!(text(&result.stdout), "src/named.rc\n");
    let args = [
        "fmt",
        "--diff",
        "--json",
        "--stdin-filepath",
        "src/named.rc",
        "-",
    ];
    let result = stdin(root, &args, "fn main( {");
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(result.stdout.is_empty(), "{result:?}");
    assert!(
        text(&result.stderr).contains("src/named.rc: 1:"),
        "{result:?}"
    );
}

#[test]
fn fmt_v2_rejects_conflicting_and_malformed_flags() {
    let dir = Directory::new();
    dir.write("good.rc", RAW);
    for args in [
        vec!["fmt", "--diff", "--check", "good.rc"],
        vec!["fmt", "--write", "--diff", "good.rc"],
        vec!["fmt", "--diff", "--diff", "good.rc"],
        vec!["fmt", "--json", "good.rc"],
        vec!["fmt", "--json", "-"],
        vec!["fmt", "--check", "--json", "--json", "good.rc"],
        vec!["fmt", "--check", "--stdin-filepath", "x.rc", "good.rc"],
        vec!["fmt", "--stdin-filepath", "x.rc", "good.rc"],
        vec!["fmt", "--write", "--stdin-filepath", "x.rc", "-"],
        vec!["fmt", "--write", "--stdin-filepath", "x.rc", "good.rc"],
        vec!["fmt", "--check", "-", "--stdin-filepath"],
        vec!["fmt", "--check", "--stdin-filepath", "", "-"],
        vec!["fmt", "--check", "--stdin-filepath=", "-"],
        vec![
            "fmt",
            "--check",
            "--stdin-filepath=a",
            "--stdin-filepath=b",
            "-",
        ],
    ] {
        let result = recant_in(dir.root(), &args);
        assert_eq!(result.code, Exit::Usage, "{args:?}: {result:?}");
        assert!(
            result.out.is_empty() && !result.err.is_empty(),
            "{result:?}"
        );
        assert_eq!(dir.read("good.rc"), RAW);
    }
}

#[test]
fn fmt_v2_flags_reach_help_completions_and_man() {
    let help = recant(&["fmt", "--help"]);
    assert_eq!(help.code, Exit::Ok);
    assert!(
        help.out
            .contains("recant fmt --check|--write|--diff [--json]")
    );
    for shell in ["bash", "zsh", "fish"] {
        let result = recant(&["completions", shell]);
        assert_eq!(result.code, Exit::Ok);
        for flag in ["diff", "json", "stdin-filepath"] {
            assert!(result.out.contains(flag), "{shell} {flag}");
        }
    }
    let man = recant(&["man", "recant"]);
    assert_eq!(man.code, Exit::Ok);
    for text in [
        "Print a unified diff to canonical source formatting",
        "Name stdin (\\-) in fmt diagnostics, diffs and JSON",
        "stdin\\-filepath",
    ] {
        assert!(man.out.contains(text), "{text}");
    }
}

#[test]
fn fmt_diff_handles_large_all_changed_files_and_spaced_paths() {
    let dir = Directory::new();
    let root = dir.root();
    let spaced = "my \"file\" — a.rc";
    dir.write(spaced, RAW);
    let expected_spaced = recant_in(root, &["fmt", spaced]).out;
    let diff = recant_in(root, &["fmt", "--diff", spaced]);
    assert_eq!(diff.code, Exit::Diagnostics, "{diff:?}");
    assert!(
        diff.out.starts_with("--- \"a/my \\\"file\\\" — a.rc\"\n"),
        "{}",
        diff.out
    );
    let applied = piped("patch", root, &["-p1", "--silent"], &diff.out);
    assert!(applied.status.success(), "{applied:?}\n{}", diff.out);
    assert_eq!(dir.read(spaced), expected_spaced);

    let mut large = String::from("edition \"2027\"\r\nx: u32\r\n");
    for i in 0..3200 {
        large.push_str(&format!("// line {i}   \r\n"));
    }
    large.push_str("fn main(){x+=1}\r\n");
    dir.write("large.rc", &large);
    let expected_large = recant_in(root, &["fmt", "large.rc"]).out;
    let diff = recant_in(root, &["fmt", "--diff", "large.rc"]);
    assert_eq!(diff.code, Exit::Diagnostics, "{diff:?}");
    let applied = piped("patch", root, &["-p1", "--silent"], &diff.out);
    assert!(applied.status.success(), "{applied:?}");
    assert_eq!(dir.read("large.rc"), expected_large);
}

#[cfg(unix)]
#[test]
fn fmt_write_replaces_atomically_and_keeps_mode_and_symlinks() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = Directory::new();
    let root = dir.root();
    dir.write("exec.rc", RAW);
    let exec = root.join("exec.rc");
    fs::set_permissions(&exec, fs::Permissions::from_mode(0o755)).unwrap();
    dir.write("target.rc", RAW);
    symlink(root.join("target.rc"), root.join("link.rc")).unwrap();
    let result = recant_in(root, &["fmt", "--write", "exec.rc", "link.rc"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert_eq!(dir.read("exec.rc"), FORMATTED);
    let mode = fs::metadata(&exec).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o755);
    assert!(
        fs::symlink_metadata(root.join("link.rc"))
            .unwrap()
            .is_symlink()
    );
    assert_eq!(dir.read("target.rc"), FORMATTED);
    assert_eq!(leftovers(root), 0);
}

#[cfg(unix)]
#[test]
fn fmt_write_refuses_read_only_files_and_passes_clean_ones() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = Directory::new();
    let root = dir.root();
    dir.write("a.rc", RAW);
    dir.write("clean.rc", FORMATTED);
    symlink(root.join("a.rc"), root.join("link.rc")).unwrap();
    let chmod = |bits| {
        for name in ["a.rc", "clean.rc"] {
            fs::set_permissions(root.join(name), fs::Permissions::from_mode(bits)).unwrap();
        }
    };
    chmod(0o444);
    for args in [
        &["fmt", "--write", "a.rc"][..],
        &["fmt", "--write", "--json", "a.rc"][..],
        &["fmt", "--write", "link.rc"][..],
        &["fmt", "--write", "--json", "link.rc"][..],
    ] {
        let result = recant_in(root, args);
        assert_eq!(result.code, Exit::Io, "{args:?} {result:?}");
        assert!(result.out.is_empty(), "{args:?} {result:?}");
        assert!(result.err.contains(": permission denied"), "{result:?}");
        assert_eq!(dir.read("a.rc"), RAW, "{args:?}");
        assert_eq!(leftovers(root), 0, "{args:?}");
    }
    let link = fs::symlink_metadata(root.join("link.rc")).unwrap();
    assert!(link.is_symlink());
    let result = recant_in(root, &["fmt", "--write", "clean.rc"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert!(result.out.is_empty(), "{result:?}");
    let result = recant_in(root, &["fmt", "--write", "--json", "clean.rc"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert_eq!(
        json(&result.out),
        r#"{"changed":0,"checked":1,"clean":true,"files":[{"changed":false,"path":"clean.rc"}],"mode":"write","schema":"recant.fmt.v1"}"#
    );
    assert_eq!(dir.read("clean.rc"), FORMATTED);
    chmod(0o644);
}

#[test]
fn fmt_dash_after_separator_is_a_literal_file() {
    let dir = Directory::new();
    let root = dir.root();
    dir.write("-", RAW);
    let result = stdin(root, &["fmt", "--", "-"], "fn other( {");
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert_eq!(text(&result.stdout), FORMATTED);
    let result = stdin(root, &["fmt", "--stdin-filepath", "a.rc", "--", "-"], RAW);
    assert_eq!(result.status.code(), Some(2), "{result:?}");
    let error = text(&result.stderr);
    assert!(
        error.contains("--stdin-filepath needs the stdin path -"),
        "{error}"
    );
    let result = stdin(root, &["fmt", "--write", "--", "-"], RAW);
    assert_ne!(result.status.code(), Some(0), "{result:?}");
    let error = text(&result.stderr);
    assert!(!error.contains("cannot be used with --write"), "{error}");
    assert!(
        error.contains("-: expected a .rc file or directory"),
        "{error}"
    );
    assert_eq!(dir.read("-"), RAW);
    dir.write("-a.rc", RAW);
    let result = stdin(root, &["fmt", "--check", "-", "--", "-a.rc"], RAW);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert_eq!(text(&result.stdout), "-a.rc\n-\n");
    assert_eq!(dir.read("-a.rc"), RAW);
}
