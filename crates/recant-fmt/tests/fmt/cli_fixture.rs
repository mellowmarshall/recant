use recant_fmt::format_str;
use recant_syntax::lexer::{Kind, lex};
use recant_syntax::parse_checked;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

pub(crate) const DIRTY: &str = "edition \"2027\"\nx:u32\nfn main(){\n  x+=1\n}\n";
pub(crate) const BROKEN: &str = "edition \"2027\"\nfn main() { if }\n";
pub(crate) const USAGE: &str =
    "Usage: recant-fmt [--check | --diff | --stdout] [--json] [--stdin-filepath PATH] [PATH...]\n";

static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

pub(crate) struct Temp(pub(crate) PathBuf);

impl Temp {
    pub(crate) fn new() -> Self {
        loop {
            let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("recant-fmt-{}-{id}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("create {}: {error}", path.display()),
            }
        }
    }

    pub(crate) fn put(&self, name: impl AsRef<Path>, source: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, source).unwrap();
        path
    }

    pub(crate) fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }

    pub(crate) fn names(&self, dir: &str) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(self.0.join(dir))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    pub(crate) fn empty(&self) -> bool {
        fs::read_dir(&self.0).unwrap().next().is_none()
    }

    pub(crate) fn no_temp_files(&self) -> bool {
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

pub(crate) fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_recant-fmt"))
}

fn feed(cmd: &mut Command, args: &[&str], source: &str) -> Output {
    let mut child = cmd
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Err(error) = child.stdin.take().unwrap().write_all(source.as_bytes()) {
        assert_eq!(error.kind(), ErrorKind::BrokenPipe, "{error}");
    }
    child.wait_with_output().unwrap()
}

pub(crate) fn stdin(args: &[&str], source: &str) -> Output {
    feed(&mut cli(), args, source)
}

pub(crate) fn piped(temp: &Temp, args: &[&str], source: &str) -> Output {
    feed(cli().current_dir(&temp.0), args, source)
}

pub(crate) fn run(temp: &Temp, args: &[&str]) -> Output {
    piped(temp, args, "")
}

#[track_caller]
pub(crate) fn status(output: &Output, code: i32) {
    assert_eq!(
        output.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

pub(crate) fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

pub(crate) fn comments(source: &str) -> Vec<&str> {
    source
        .lines()
        .filter_map(|line| line.find("//").map(|start| line[start..].trim_end()))
        .collect()
}

pub(crate) fn spellings(source: &str) -> Vec<(Kind, String)> {
    let lexed = lex(source);
    assert!(lexed.errors.is_empty(), "{:?}", lexed.errors);
    lexed.tokens.into_iter().map(|t| (t.kind, t.text)).collect()
}

#[track_caller]
pub(crate) fn has(formatted: &str, wants: &[&str]) {
    for want in wants {
        assert!(formatted.contains(want), "missing {want:?} in\n{formatted}");
    }
}

#[track_caller]
pub(crate) fn assert_idempotent(source: &str) -> String {
    let formatted = format_str(source).unwrap();
    assert_eq!(format_str(&formatted).unwrap(), formatted, "{formatted}");
    formatted
}

#[track_caller]
pub(crate) fn assert_canonical_ast(source: &str) -> String {
    let formatted = assert_idempotent(source);
    assert_eq!(
        parse_checked(source).unwrap().unspanned(),
        parse_checked(&formatted).unwrap().unspanned(),
        "{formatted}"
    );
    formatted
}
