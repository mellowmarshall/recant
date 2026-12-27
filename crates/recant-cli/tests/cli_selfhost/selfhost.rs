use crate::selfhost_cache::{CC, CFLAGS, stage1_binary};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub(crate) fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).expect("read a directory") {
        let p = e.expect("directory entry").path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rc") {
            out.push(p);
        }
    }
}

#[cfg(feature = "opt-in")]
const DUMP_MAIN: &str =
    "procedure main\n  call init_tables;\n  call read_source;\n  call lex;\n  call dump\n";

#[cfg(feature = "opt-in")]
const PRINT_MAIN: &str = "procedure main\n  call init_tables;\n  call read_source;\n  call lex;\n  call parse;\n  call print\n";

#[derive(Clone, Copy)]
pub(crate) enum Main {
    #[cfg(feature = "opt-in")]
    Dump,
    #[cfg(feature = "opt-in")]
    Print,
    Emit,
}

impl Main {
    fn text(self) -> Option<&'static str> {
        match self {
            #[cfg(feature = "opt-in")]
            Main::Dump => Some(DUMP_MAIN),
            #[cfg(feature = "opt-in")]
            Main::Print => Some(PRINT_MAIN),
            Main::Emit => None,
        }
    }
}

pub(crate) fn bundle(main: Option<&str>) -> String {
    let mut text = String::new();
    for part in ["decl", "proc"] {
        let mut files = Vec::new();
        sources(&root().join("selfhost").join(part), &mut files);
        files.sort();
        for f in files {
            match main {
                Some(m) if f.ends_with("90-main.rc") => text += m,
                _ => text += &std::fs::read_to_string(f).expect("read a part"),
            }
        }
    }
    text
}

pub(crate) struct Stage1 {
    bin: PathBuf,
}

pub(crate) fn stage1(main: Main) -> &'static Stage1 {
    #[cfg(feature = "opt-in")]
    static DUMP: recant_meter::Once<Stage1> = recant_meter::Once::new();
    #[cfg(feature = "opt-in")]
    static PRINT: recant_meter::Once<Stage1> = recant_meter::Once::new();
    static EMIT: recant_meter::Once<Stage1> = recant_meter::Once::new();
    let cell = match main {
        #[cfg(feature = "opt-in")]
        Main::Dump => &DUMP,
        #[cfg(feature = "opt-in")]
        Main::Print => &PRINT,
        Main::Emit => &EMIT,
    };
    cell.get_or_init(|| build_stage1(main.text()))
}

fn build_stage1(main: Option<&str>) -> Stage1 {
    let source = bundle(main);
    let bin = stage1_binary(&source, |out| compile_stage1(&source, out));
    Stage1 { bin }
}

fn compile_stage1(source: &str, bin: &Path) {
    let (rc, c) = (Temp::with("recantc.rc", source), Temp::new("recantc.c"));
    let r = recant(&[
        "build",
        rc.path().to_str().expect("path"),
        "--emit",
        "c",
        "-o",
        c.path().to_str().expect("path"),
    ]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let cc = Command::new(CC)
        .args(CFLAGS)
        .arg(c.path())
        .arg("-o")
        .arg(bin)
        .output()
        .expect("run cc");
    assert!(
        cc.status.success(),
        "{}",
        String::from_utf8_lossy(&cc.stderr)
    );
}

fn import_paths(src: &[u8]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in String::from_utf8_lossy(src).lines() {
        let raw = line
            .trim_start()
            .strip_prefix("import")
            .map(str::trim_start)
            .and_then(|s| s.strip_prefix('"'))
            .and_then(|s| s.split_once('"'))
            .map(|(raw, _)| raw.to_owned());
        if let Some(raw) = raw.filter(|r| !out.contains(r)) {
            out.push(raw);
        }
    }
    out
}

pub(crate) fn source_bundle(file: &Path) -> Option<Temp> {
    let src = std::fs::read(file).expect("read the root source");
    let initial = import_paths(&src);
    if initial.is_empty() {
        return None;
    }
    let mut records = Vec::new();
    let mut seen_raw = Vec::new();
    let mut queue = std::collections::VecDeque::new();
    for raw in initial {
        queue.push_back((file.to_path_buf(), raw));
    }
    while let Some((from, raw)) = queue.pop_front() {
        if seen_raw.contains(&raw) {
            continue;
        }
        seen_raw.push(raw.clone());
        let Ok(path) = recant_syntax::resolve_import(&from, &raw) else {
            continue;
        };
        if let Ok(body) = std::fs::read(&path)
            && !body.contains(&0)
        {
            for next in import_paths(&body) {
                if !seen_raw.contains(&next) {
                    queue.push_back((path.clone(), next));
                }
            }
            records.push([raw.into_bytes(), body].join(&0));
        }
    }
    let mut data = src;
    data.extend_from_slice(b"\0import\0");
    data.extend(records.join(&0));
    let t = Temp::new("bundle.bin");
    std::fs::write(t.path(), data).expect("write the bundle");
    Some(t)
}

pub(crate) fn run(s: &Stage1, file: &Path) -> std::process::Output {
    let bundle = source_bundle(file);
    let input = bundle.as_ref().map_or(file, Temp::path);
    Command::new(&s.bin)
        .args([
            "--input-file",
            input.to_str().expect("path"),
            "--output-bytes",
            "--quiet",
        ])
        .output()
        .expect("run stage 1")
}

#[test]
fn stage1_emit_smoke_accepts_core_and_refuses_invalid() {
    let s = stage1(Main::Emit);
    let ok = Temp::with("smoke-ok.rc", "x y\nprocedure main\n  x += y + 1\n");
    let out = run(s, ok.path());
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    assert!(!out.stdout.is_empty());
    let bad = Temp::with("smoke-bad.rc", "x\nprocedure main\n  y += 1\n");
    let err = run(s, bad.path());
    assert_ne!(err.status.code(), Some(0), "{err:?}");
    assert!(err.stdout.starts_with(b"refused "), "{err:?}");
}

#[cfg(feature = "opt-in")]
fn tokens(s: &Stage1, file: &Path) -> Vec<String> {
    let o = run(s, file);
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

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn the_selfhost_lexer_splits_every_spec_program_as_the_rust_lexer_does() {
    let s = stage1(Main::Dump);
    let mut files = Vec::new();
    sources(&root().join("spec"), &mut files);
    sources(&root().join("selfhost"), &mut files);
    files.sort();
    let mut checked = 0;
    for f in &files {
        let src = std::fs::read_to_string(f).expect("read a program");
        assert_eq!(tokens(s, f), rust_tokens(&src), "{}", f.display());
        checked += 1;
    }
    assert!(checked >= 130, "only {checked} programs");
}

#[cfg(feature = "opt-in")]
fn rust_tokens(src: &str) -> Vec<String> {
    recant_syntax::lexer::lex(src)
        .tokens
        .into_iter()
        .map(|t| t.text)
        .collect()
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn the_selfhost_lexer_matches_the_rust_lexer_on_hard_inputs_in_both_editions() {
    let s = stage1(Main::Dump);
    let empty = Temp::with("empty.rc", "");
    assert!(tokens(s, empty.path()).is_empty());
    let samples = [
        "a<=>b<<=c>>$d..=e!=f::g rotl= h rotr=i rotl j// x\nk",
        "x <<= y >>= z ..= w .. v -> u *= t /= s %= r &= q |= p",
        "\"C:\\\" x",
        "\"ab\ncd\"",
        "'\\x41' 'a' '\\n' '\\'' 'ab'",
        "\"abc",
        "b\"x",
        "'a",
        "\"a\\",
        "$@? `\\ caf\u{e9} \u{2014}",
        "a // x\ry\nz",
        "a // x\0y\nz",
        "xb\"a\" b\"a\\\"b\" b\"",
        "1_000 0x1F 12abc 0b102 0x 1__2",
        "\"\" \"\"\" $\"ab\" $\"ab",
        "a\tb\r\nc\u{c}d",
    ];
    for body in samples {
        for head in ["", "edition \"2027\"\n"] {
            let src = format!("{head}{body}");
            let file = Temp::with("sample.rc", &src);
            assert_eq!(tokens(s, file.path()), rust_tokens(&src), "{src:?}");
        }
    }
}

#[cfg(feature = "opt-in")]
fn printed(s: &Stage1, file: &Path) -> Option<Vec<u8>> {
    let o = run(s, file);
    if o.status.code() == Some(0) {
        assert!(o.stderr.is_empty(), "{}: {:?}", file.display(), o.stderr);
        return Some(o.stdout);
    }
    assert!(
        o.stdout.starts_with(b"refused "),
        "{}: {:?} {}",
        file.display(),
        o.status,
        String::from_utf8_lossy(&o.stdout)
    );
    None
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn the_selfhost_parser_prints_programs_with_the_same_rmir_as_the_rust_compiler() {
    let s = stage1(Main::Print);
    let own = Temp::with("recantc-src.rc", &bundle(None));
    let mut files = Vec::new();
    sources(&root().join("spec"), &mut files);
    sources(&root().join("selfhost"), &mut files);
    files.sort();
    files.push(own.path().to_path_buf());
    let (mut accepted, mut refused, mut compared) = (0, 0, 0);
    for f in &files {
        let Some(text) = printed(s, f) else {
            assert_ne!(f, own.path(), "stage 1 refuses its own source");
            refused += 1;
            continue;
        };
        let out = Temp::with(
            "printed.rc",
            &String::from_utf8(text.clone()).expect("utf-8"),
        );
        assert_eq!(
            printed(s, out.path()),
            Some(text),
            "{}: no fixed point",
            f.display()
        );
        let (a, b) = (
            recant(&["mir".as_ref(), f.as_os_str()]),
            recant(&["mir".as_ref(), out.path().as_os_str()]),
        );
        assert_eq!(a.code, b.code, "{}: {a:?} {b:?}", f.display());
        if a.code == Exit::Ok {
            assert_eq!(a.out, b.out, "{}", f.display());
            compared += 1;
        }
        accepted += 1;
    }
    assert!(
        compared >= 20,
        "only {compared} R-MIR comparisons ({accepted} accepted, {refused} refused)"
    );
    assert!(refused > 0);
}

#[cfg(feature = "opt-in")]
const SAMPLE: &str = "const N = 2 + 1
array a[N]
x y z
procedure main
  if x < 1 then y += 2 * x + 1 fi;
  from x == 0 do x += 1 until x == N;
  for i = 0 to N - 1 do a[i] ^= -i rof;
  local t = 0 do t ^= a[1]; y <=> t; t <=> y delocal t = 0;
  z -= !(y == 1 || x >$ ~y) && 3 % 2 << 1;
  uncall p

procedure p
  skip
";

#[cfg(feature = "opt-in")]
const SAMPLE_PRINTED: &str = "const N = (2 + 1)
array a[N]
x
y
z

procedure main
  if (x < 1) then
    y += ((2 * x) + 1)
  else
    skip
  fi;
  from (x == 0) do
    x += 1
  loop
    skip
  until (x == N);
  for i = 0 to (N - 1) do
    a[i] ^= -i
  rof;
  local t = 0 do
    t ^= a[1];
    y <=> t;
    t <=> y
  delocal t = 0;
  z -= (!((y == 1) || (x >$ ~y)) && ((3 % 2) << 1));
  uncall p

procedure p
  skip
";

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn the_selfhost_parser_writes_explicit_core_syntax_and_refuses_other_forms() {
    let s = stage1(Main::Print);
    let src = Temp::with("sample.rc", SAMPLE);
    let text = printed(s, src.path()).expect("the sample is accepted");
    assert_eq!(String::from_utf8(text).expect("utf-8"), SAMPLE_PRINTED);
    for body in [
        "x += y == 1 == 2",
        "x ^= m[0]",
        "x += (y",
        "if x then skip else fi",
        "call p()",
        "call p(x",
        "a[1] <=> x",
        "x <=> a[1] + 1",
        "x += 1;",
        "from x do skip",
        "park x",
    ] {
        let f = Temp::with(
            "refused.rc",
            &format!("x y\narray a[2]\nprocedure main\n  {body}\n"),
        );
        assert_eq!(printed(s, f.path()), None, "{body}");
    }
    let bare = Temp::with(
        "bare_fi.rc",
        "x\nprocedure main\n  if x < 1 then\n    x += 1\n  fi\n",
    );
    let text = String::from_utf8(printed(s, bare.path()).expect("accepted")).expect("utf-8");
    assert!(text.contains("  fi\n"), "{text}");
    let out = Temp::with("bare_printed.rc", &text);
    let (a, b) = (
        recant(&["mir".as_ref(), bare.path().as_os_str()]),
        recant(&["mir".as_ref(), out.path().as_os_str()]),
    );
    assert_eq!(
        (a.code, b.code),
        (Exit::Diagnostics, Exit::Diagnostics),
        "{a:?} {b:?}"
    );
    let deep = format!(
        "x y\nprocedure main\n  x += {}y{}\n",
        "(".repeat(70_000),
        ")".repeat(70_000)
    );
    let deep = Temp::with("deep.rc", &deep);
    assert_eq!(
        printed(s, deep.path()),
        None,
        "a parse stack overflow is refused"
    );
    let long = format!("x y\nprocedure main\n  x += y{}\n", " - 1".repeat(70_000));
    let long = Temp::with("long.rc", &long);
    assert!(
        printed(s, long.path()).is_some(),
        "a long left-deep expression prints"
    );
    for src in ["edition \"2027\"\nx\nprocedure main\n  skip\n", "x\n", ""] {
        let f = Temp::with("refused.rc", src);
        assert_eq!(printed(s, f.path()), None, "{src:?}");
    }
}
