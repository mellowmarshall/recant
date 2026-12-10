#![doc = "`recant_fmt::replace_file` and the binary's literal `-` after `--`."]

use recant_fmt::{format_str, replace_file};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const DIRTY: &str = "edition \"2027\"\nx:u32\nfn main(){\n  x+=1\n}\n";

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "recant-fmt-dash-replace-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, text).unwrap();
        path
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }

    fn no_temp_files(&self) -> bool {
        fs::read_dir(&self.0).unwrap().all(|entry| {
            let name = entry.unwrap().file_name();
            !name.to_string_lossy().starts_with(".recant-fmt-")
        })
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn piped(temp: &Temp, args: &[&str], source: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-fmt"))
        .args(args)
        .current_dir(&temp.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = child.stdin.take().unwrap().write_all(source.as_bytes());
    child.wait_with_output().unwrap()
}

#[track_caller]
fn status(output: &Output, code: i32) {
    assert_eq!(output.status.code(), Some(code), "{output:?}");
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn replace_file_swaps_the_text_and_leaves_no_temp_file() {
    let temp = Temp::new("swap");
    let path = temp.write("a.rc", DIRTY);
    let formatted = format_str(DIRTY).unwrap();
    replace_file(&path, &formatted).unwrap();
    assert_eq!(temp.read("a.rc"), formatted);
    assert!(temp.no_temp_files());
    let error = replace_file(&temp.0.join("missing.rc"), &formatted).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    assert!(!temp.0.join("missing.rc").exists());
    assert!(temp.no_temp_files());
}

#[cfg(unix)]
#[test]
fn replace_file_keeps_permissions_and_symlinks() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let temp = Temp::new("perms");
    for (name, bits) in [("exec.rc", 0o755), ("group.rc", 0o640)] {
        let path = temp.write(name, DIRTY);
        fs::set_permissions(&path, fs::Permissions::from_mode(bits)).unwrap();
        replace_file(&path, "new\n").unwrap();
        assert_eq!(temp.read(name), "new\n");
        assert_eq!(mode(&path), bits, "{name}");
    }
    let target = temp.write("target.rc", DIRTY);
    let link = temp.0.join("link.rc");
    symlink(&target, &link).unwrap();
    replace_file(&link, "linked\n").unwrap();
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(fs::read_link(&link).unwrap(), target);
    assert_eq!(temp.read("target.rc"), "linked\n");
    assert!(temp.no_temp_files());
}

#[test]
fn a_dash_after_the_separator_is_a_file_name() {
    let temp = Temp::new("dash");
    temp.write("-", DIRTY);
    for args in [&["--", "-"][..], &["--check", "--", "-"][..]] {
        let output = piped(&temp, args, DIRTY);
        status(&output, 2);
        assert!(output.stdout.is_empty(), "{output:?}");
        assert_eq!(
            text(&output.stderr),
            "-: expected a .rc file or a directory\n"
        );
    }
    assert_eq!(temp.read("-"), DIRTY);
    fs::remove_file(temp.0.join("-")).unwrap();
    let output = piped(&temp, &["--", "-"], DIRTY);
    status(&output, 2);
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(text(&output.stderr).starts_with("-: "), "{output:?}");
    assert!(!text(&output.stderr).contains("expected"), "{output:?}");
    let output = piped(&temp, &["--stdin-filepath", "a.rc", "--", "-"], DIRTY);
    status(&output, 2);
    assert!(
        text(&output.stderr).starts_with("--stdin-filepath requires -\n"),
        "{output:?}"
    );
}

#[test]
fn hyphen_files_after_the_separator_join_stdin() {
    let temp = Temp::new("hyphen");
    temp.write("-a.rc", DIRTY);
    let formatted = format_str(DIRTY).unwrap();
    let output = piped(&temp, &["--check", "--", "-a.rc"], "");
    status(&output, 1);
    assert_eq!(text(&output.stderr), "-a.rc\n");
    let output = piped(&temp, &["--diff", "-", "--", "-a.rc"], DIRTY);
    status(&output, 1);
    let diff = text(&output.stdout);
    assert!(diff.starts_with("--- a/-a.rc\n"), "{diff}");
    assert!(diff.contains("--- a/-\n+++ b/-\n"), "{diff}");
    assert_eq!(temp.read("-a.rc"), DIRTY);
    let output = piped(&temp, &["--", "-a.rc"], "");
    status(&output, 0);
    assert_eq!(temp.read("-a.rc"), formatted);
    assert!(temp.no_temp_files());
}
