use crate::cli_json::parse;
use crate::support::{Temp, recant_in};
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

fn stdin(dir: &Path, args: &[&str], source: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Err(err) = child.stdin.take().unwrap().write_all(source.as_bytes()) {
        assert_eq!(err.kind(), std::io::ErrorKind::BrokenPipe, "{err}");
    }
    child.wait_with_output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn header(path: &str) -> String {
    format!("--- a/{path}\n+++ b/{path}\n")
}

#[cfg(unix)]
fn leftovers(root: &Path) -> usize {
    fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .filter(|name| name.to_string_lossy().starts_with(".recant-fmt-"))
        .count()
}

#[test]
fn fmt_diff_and_stdin_filepath_cover_manifest_roots_and_hunks() {
    let dir = Directory::new();
    dir.write(
        "recant.toml",
        "[package]\nname = \"fmt\"\nversion = \"0.1.0\"\nedition = \"2027\"\n[test]\nroots = [\"src\"]\n",
    );
    dir.write("src/clean.rc", FORMATTED);
    dir.write("src/a.rc", RAW);
    dir.write("outside.rc", RAW);
    let root = dir.root();
    let clean = recant_in(root, &["fmt", "--diff", "src/clean.rc"]);
    assert_eq!((clean.code, clean.out.as_str()), (Exit::Ok, ""));
    let diff = recant_in(&root.join("src"), &["fmt", "--diff"]);
    assert_eq!(diff.code, Exit::Diagnostics, "{diff:?}");
    assert_eq!(diff.out.matches("--- a/").count(), 1, "{diff:?}");
    assert!(
        diff.out.contains("src/a.rc\n") && diff.out.ends_with(RAW_DIFF),
        "{diff:?}"
    );
    assert!(!diff.out.contains("outside"), "{diff:?}");
    let args = ["fmt", "--diff", "--stdin-filepath", "src/in.rc", "-"];
    let named = stdin(root, &args, RAW);
    assert_eq!(named.status.code(), Some(1), "{named:?}");
    assert_eq!(text(&named.stdout), header("src/in.rc") + RAW_DIFF);
    let bad = stdin(
        root,
        &["fmt", "--stdin-filepath", "src/in.rc", "-"],
        "fn main( {",
    );
    assert_eq!(bad.status.code(), Some(1), "{bad:?}");
    assert!(text(&bad.stderr).starts_with("recant: src/in.rc: 1:"));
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
        parse(&result.out),
        parse(&format!(
            r#"{{{dirty},"mode":"check","schema":"recant.fmt.v1"}}"#
        ))
    );
    let result = recant_in(root, &["fmt", "--json", "--diff", "a.rc", "b.rc"]);
    assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
    let expected = format!(
        r#"{{"schema":"recant.fmt.v1","mode":"diff","clean":false,"checked":2,"changed":1,"files":[{{"path":"a.rc","changed":false}},{{"path":"b.rc","changed":true,"diff":{}}}]}}"#,
        string(&(header("b.rc") + RAW_DIFF))
    );
    assert_eq!(parse(&result.out), parse(&expected));
    let result = recant_in(root, &["fmt", "--write", "--json", "a.rc", "b.rc"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert_eq!(
        parse(&result.out),
        parse(&format!(
            r#"{{{dirty},"mode":"write","schema":"recant.fmt.v1"}}"#
        ))
    );
    assert_eq!(dir.read("b.rc"), FORMATTED);
    let clean = r#""changed":0,"checked":2,"clean":true,"files":[{"changed":false,"path":"a.rc"},{"changed":false,"path":"b.rc"}]"#;
    let result = recant_in(root, &["fmt", "--json", "--check", "a.rc", "b.rc"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert_eq!(
        parse(&result.out),
        parse(&format!(
            r#"{{{clean},"mode":"check","schema":"recant.fmt.v1"}}"#
        ))
    );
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
        parse(&text(&result.stdout)),
        parse(
            r#"{"changed":1,"checked":1,"clean":false,"files":[{"changed":true,"path":"q\"t\\.rc"}],"mode":"check","schema":"recant.fmt.v1"}"#
        )
    );
}

#[test]
fn fmt_v2_rejects_conflicting_flags_and_handles_dash_separator() {
    let dir = Directory::new();
    dir.write("good.rc", RAW);
    for args in [
        vec!["fmt", "--diff", "--check", "good.rc"],
        vec!["fmt", "--json", "good.rc"],
        vec!["fmt", "--check", "--stdin-filepath", "x.rc", "good.rc"],
        vec!["fmt", "--write", "--stdin-filepath", "x.rc", "-"],
        vec!["fmt", "--check", "--stdin-filepath", "", "-"],
    ] {
        let result = recant_in(dir.root(), &args);
        assert_eq!(result.code, Exit::Usage, "{args:?}: {result:?}");
        assert!(
            result.out.is_empty() && !result.err.is_empty(),
            "{result:?}"
        );
        assert_eq!(dir.read("good.rc"), RAW);
    }
    dir.write("-", RAW);
    let result = stdin(dir.root(), &["fmt", "--", "-"], "fn other( {");
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert_eq!(text(&result.stdout), FORMATTED);
}

#[cfg(unix)]
#[test]
fn fmt_write_preserves_mode_and_symlinks_refuses_readonly_and_leaves_no_temps() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = Directory::new();
    let root = dir.root();
    dir.write("exec.rc", RAW);
    let exec = root.join("exec.rc");
    fs::set_permissions(&exec, fs::Permissions::from_mode(0o755)).unwrap();
    dir.write("target.rc", RAW);
    symlink(root.join("target.rc"), root.join("link.rc")).unwrap();
    let ok = recant_in(root, &["fmt", "--write", "exec.rc", "link.rc"]);
    assert_eq!(ok.code, Exit::Ok, "{ok:?}");
    assert_eq!(dir.read("exec.rc"), FORMATTED);
    assert_eq!(
        fs::metadata(&exec).unwrap().permissions().mode() & 0o777,
        0o755
    );
    assert!(
        fs::symlink_metadata(root.join("link.rc"))
            .unwrap()
            .is_symlink()
    );
    assert_eq!(dir.read("target.rc"), FORMATTED);
    assert_eq!(leftovers(root), 0);

    dir.write("ro.rc", RAW);
    dir.write("clean.rc", FORMATTED);
    symlink(root.join("ro.rc"), root.join("ro_link.rc")).unwrap();
    let chmod = |bits| {
        for name in ["ro.rc", "clean.rc"] {
            fs::set_permissions(root.join(name), fs::Permissions::from_mode(bits)).unwrap();
        }
    };
    chmod(0o444);
    for args in [
        &["fmt", "--write", "ro.rc"][..],
        &["fmt", "--write", "--json", "ro.rc"][..],
        &["fmt", "--write", "ro_link.rc"][..],
        &["fmt", "--write", "--json", "ro_link.rc"][..],
    ] {
        let result = recant_in(root, args);
        assert_eq!(result.code, Exit::Io, "{args:?} {result:?}");
        assert!(result.out.is_empty(), "{args:?} {result:?}");
        assert!(result.err.contains(": permission denied"), "{result:?}");
        assert_eq!(dir.read("ro.rc"), RAW, "{args:?}");
        assert_eq!(leftovers(root), 0, "{args:?}");
    }
    assert!(
        fs::symlink_metadata(root.join("ro_link.rc"))
            .unwrap()
            .is_symlink()
    );
    let clean = recant_in(root, &["fmt", "--write", "clean.rc"]);
    assert_eq!(clean.code, Exit::Ok, "{clean:?}");
    assert!(clean.out.is_empty(), "{clean:?}");
    assert_eq!(dir.read("clean.rc"), FORMATTED);
    chmod(0o644);
}
