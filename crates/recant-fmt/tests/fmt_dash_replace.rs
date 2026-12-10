#![doc = "`recant_fmt::replace_file` and the binary's literal `-` after `--`."]

use recant_fmt::{format_str, replace_file};
use std::fs;
use std::io::{ErrorKind, Write};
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

#[cfg(unix)]
fn chmod(path: &Path, bits: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(bits)).unwrap();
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
    assert_eq!(error.kind(), ErrorKind::NotFound);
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

#[cfg(unix)]
#[test]
fn replace_file_refuses_targets_it_cannot_write() {
    use std::os::unix::fs::symlink;
    let temp = Temp::new("readonly");
    let target = temp.write("a.rc", DIRTY);
    let link = temp.0.join("link.rc");
    symlink(&target, &link).unwrap();
    for bits in [0o444, 0o464] {
        chmod(&target, bits);
        if fs::OpenOptions::new().write(true).open(&target).is_ok() {
            assert_ne!(bits, 0o444);
            continue;
        }
        for path in [&target, &link] {
            let error = replace_file(path, "new\n").unwrap_err();
            assert_eq!(error.kind(), ErrorKind::PermissionDenied, "{bits:o}");
            assert_eq!(temp.read("a.rc"), DIRTY, "{bits:o}");
            assert_eq!(mode(&target), bits);
            assert!(temp.no_temp_files(), "{bits:o}");
        }
    }
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(fs::read_link(&link).unwrap(), target);
    chmod(&target, 0o444);
    let error = replace_file(&target, "new\n").unwrap_err();
    assert_eq!(error.to_string(), "permission denied");
    chmod(&target, 0o644);
    replace_file(&link, "new\n").unwrap();
    assert_eq!(temp.read("a.rc"), "new\n");
}

#[cfg(unix)]
#[test]
fn the_binary_refuses_dirty_read_only_files_and_passes_clean_ones() {
    let temp = Temp::new("binary-readonly");
    let dirty = temp.write("a.rc", DIRTY);
    let clean = temp.write("clean.rc", &format_str(DIRTY).unwrap());
    chmod(&dirty, 0o444);
    chmod(&clean, 0o444);
    for args in [&["a.rc"][..], &["--json", "a.rc"][..]] {
        let output = piped(&temp, args, "");
        status(&output, 2);
        assert!(output.stdout.is_empty(), "{args:?} {output:?}");
        assert_eq!(text(&output.stderr), "a.rc: permission denied\n");
        assert_eq!(temp.read("a.rc"), DIRTY, "{args:?}");
        assert_eq!(mode(&dirty), 0o444, "{args:?}");
        assert!(temp.no_temp_files(), "{args:?}");
    }
    let output = piped(&temp, &["clean.rc"], "");
    status(&output, 0);
    assert!(
        output.stdout.is_empty() && output.stderr.is_empty(),
        "{output:?}"
    );
    let output = piped(&temp, &["--json", "clean.rc"], "");
    status(&output, 0);
    assert_eq!(
        text(&output.stdout),
        "{\"schema\":\"recant.fmt.v1\",\"mode\":\"write\",\"clean\":true,\"checked\":1,\"changed\":0,\"files\":[{\"path\":\"clean.rc\",\"changed\":false}]}\n"
    );
    assert_eq!(mode(&clean), 0o444);
    chmod(&dirty, 0o644);
    chmod(&clean, 0o644);
}

#[cfg(unix)]
#[test]
fn replace_file_refuses_directories_and_fifos_without_hanging() {
    use std::os::unix::fs::FileTypeExt;
    let temp = Temp::new("non-regular");
    let dir_err = replace_file(&temp.0, "new\n").unwrap_err();
    assert_eq!(dir_err.kind(), ErrorKind::IsADirectory);
    assert!(temp.no_temp_files());
    let fifo = temp.0.join("pipe.rc");
    let made = Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(made.success());
    let fifo_err = replace_file(&fifo, "new\n").unwrap_err();
    assert_eq!(fifo_err.kind(), ErrorKind::InvalidInput);
    assert!(fs::symlink_metadata(&fifo).unwrap().file_type().is_fifo());
    assert!(temp.no_temp_files());
}
