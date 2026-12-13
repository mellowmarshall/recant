use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).expect("read a directory") {
        let p = e.expect("directory entry").path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rc") {
            out.push(p);
        }
    }
}

fn bundle() -> String {
    let mut text = String::new();
    for part in ["decl", "proc"] {
        let mut files = Vec::new();
        sources(&root().join("selfhost").join(part), &mut files);
        files.sort();
        for f in files {
            text += &std::fs::read_to_string(f).expect("read a part");
        }
    }
    text
}

struct Stage1 {
    _rc: Temp,
    _c: Temp,
    bin: Temp,
}

fn stage1() -> Stage1 {
    let (rc, c, bin) = (
        Temp::with("recantc.rc", &bundle()),
        Temp::new("recantc.c"),
        Temp::new("recantc.bin"),
    );
    let r = recant(&[
        "build",
        rc.path().to_str().expect("path"),
        "--emit",
        "c",
        "-o",
        c.path().to_str().expect("path"),
    ]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let cc = Command::new("cc")
        .args([
            "-O2",
            "-std=c99",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-pedantic",
        ])
        .arg(c.path())
        .arg("-o")
        .arg(bin.path())
        .output()
        .expect("run cc");
    assert!(
        cc.status.success(),
        "{}",
        String::from_utf8_lossy(&cc.stderr)
    );
    Stage1 {
        _rc: rc,
        _c: c,
        bin,
    }
}

fn tokens(s: &Stage1, file: &Path) -> Vec<String> {
    let o = Command::new(s.bin.path())
        .args([
            "--input-file",
            file.to_str().expect("path"),
            "--output-bytes",
            "--quiet",
        ])
        .output()
        .expect("run the lexer");
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}: {}",
        file.display(),
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(o.stderr.is_empty(), "{}: {:?}", file.display(), o.stderr);
    let text = String::from_utf8(o.stdout).expect("utf-8 tokens");
    text.lines().map(String::from).collect()
}

#[test]
fn the_selfhost_lexer_splits_every_spec_program_as_the_rust_lexer_does() {
    let s = stage1();
    let mut files = Vec::new();
    sources(&root().join("spec"), &mut files);
    sources(&root().join("selfhost"), &mut files);
    files.sort();
    let mut checked = 0;
    for f in &files {
        let src = std::fs::read_to_string(f).expect("read a program");
        let want: Vec<String> = recant_syntax::lexer::lex(&src)
            .tokens
            .into_iter()
            .map(|t| t.text)
            .collect();
        assert_eq!(tokens(&s, f), want, "{}", f.display());
        checked += 1;
    }
    assert!(checked >= 130, "only {checked} programs");
}

#[test]
fn the_selfhost_lexer_reads_an_empty_file_and_the_longest_symbols() {
    let s = stage1();
    let empty = Temp::with("empty.rc", "");
    assert!(tokens(&s, empty.path()).is_empty());
    let ops = Temp::with(
        "ops.rc",
        "a<=>b<<=c>>$d..=e!=f::g rotl= h rotr=i rotl j// x\nk",
    );
    let want = [
        "a", "<=>", "b", "<<=", "c", ">>$", "d", "..=", "e", "!=", "f", "::", "g", "rotl=", "h",
        "rotr=", "i", "rotl", "j", "k",
    ];
    assert_eq!(tokens(&s, ops.path()), want);
}
