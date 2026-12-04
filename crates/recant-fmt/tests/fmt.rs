#![doc = "Integration tests with real Recant programs and the formatter binary."]

use recant_fmt::format_str;
use recant_syntax::contracts::{self, Clause, Contracted};
use recant_syntax::lexer::{Kind, lex};
use recant_syntax::runs::runs;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

const EXAMPLES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../spec/lang/examples");
static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        loop {
            let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("recant-fmt-{}-{id}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("create {}: {error}", path.display()),
            }
        }
    }

    fn put(&self, name: &Path, source: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, source).unwrap();
        path
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn example(name: &str) -> String {
    fs::read_to_string(Path::new(EXAMPLES).join(name)).unwrap()
}

fn corpus(root: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(root).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if entry.file_type().unwrap().is_dir() {
            corpus(&path, files);
        } else if path.extension().is_some_and(|ext| ext == "rc") {
            files.push(path);
        }
    }
}

fn comments(source: &str) -> Vec<&str> {
    source
        .lines()
        .filter_map(|line| line.find("//").map(|start| line[start..].trim_end()))
        .collect()
}

fn run_lines(source: &str) -> Vec<&str> {
    source
        .lines()
        .filter(|line| line.starts_with("// run:"))
        .map(str::trim_end)
        .collect()
}

fn spellings(source: &str) -> Vec<(Kind, String)> {
    let lexed = lex(source);
    assert!(lexed.errors.is_empty(), "{:?}", lexed.errors);
    lexed.tokens.into_iter().map(|t| (t.kind, t.text)).collect()
}

fn clauses(clauses: &[Clause]) -> Vec<(contracts::Side, &contracts::Term)> {
    clauses.iter().map(|c| (c.side, &c.term)).collect()
}

fn assert_contracts(before: &Contracted, after: &Contracted, file: &str) {
    let names = |p: &Contracted| p.denied.iter().map(|n| n.text.clone()).collect::<Vec<_>>();
    assert_eq!(names(before), names(after), "{file}: attributes");
    assert_eq!(before.origins, after.origins, "{file}: origins");
    assert_eq!(
        before.contracts.len(),
        after.contracts.len(),
        "{file}: contracts"
    );
    for (left, right) in before.contracts.iter().zip(&after.contracts) {
        assert_eq!(
            left.proc.text, right.proc.text,
            "{file}: contract procedure"
        );
        assert_eq!(
            clauses(&left.clauses),
            clauses(&right.clauses),
            "{file}: clauses"
        );
        match (before.subject(left), after.subject(right)) {
            (Ok(mut left), Ok(mut right)) => {
                for loops in [&mut left.loops, &mut right.loops] {
                    for spec in loops.iter_mut().flatten().flatten() {
                        spec.span = Default::default();
                        spec.invariant_spans.fill(Default::default());
                        spec.decreases_span = spec.decreases_span.map(|_| Default::default());
                        spec.guards = Default::default();
                    }
                }
                assert_eq!(left.loops, right.loops, "{file}: loop contracts");
                assert_eq!(left.arrays, right.arrays, "{file}: array regions");
                assert_eq!(left.zero, right.zero, "{file}: zero slots");
                assert_eq!(
                    clauses(&left.clauses),
                    clauses(&right.clauses),
                    "{file}: subject clauses"
                );
                assert_lowering(&left.program, &right.program, file);
            }
            (Err(left), Err(right)) => assert_eq!(left, right, "{file}: subject error"),
            _ => panic!("{file}: contract subject changed"),
        }
    }
}

fn assert_lowering(
    before: &recant_syntax::ast::Program,
    after: &recant_syntax::ast::Program,
    file: &str,
) {
    let bend = |p| recant_syntax::lower::lower(p).unwrap_or_else(|err| panic!("{file}: {err:?}"));
    let mir = |p| recant_mir::lower::lower(p).unwrap_or_else(|err| panic!("{file}: {err:?}"));
    assert_eq!(bend(before), bend(after), "{file}: core.bend");
    let left = mir(before);
    let right = mir(after);
    assert_eq!(left, right, "{file}: R-MIR");
    assert_eq!(
        recant_mir::print::print(&left),
        recant_mir::print::print(&right),
        "{file}: R-MIR text"
    );
}

#[test]
fn all_examples_preserve_source_and_lowering() {
    let root = Path::new(EXAMPLES);
    let mut files = Vec::new();
    corpus(root, &mut files);
    files.sort();
    assert!(!files.is_empty());
    let temp = Temp::new();
    let mut programs = Vec::new();
    for path in &files {
        let source = fs::read_to_string(path).unwrap();
        let formatted =
            format_str(&source).unwrap_or_else(|err| panic!("{}: {err:?}", path.display()));
        assert_eq!(
            format_str(&formatted).unwrap(),
            formatted,
            "{}: idempotence",
            path.display()
        );
        assert_eq!(
            comments(&source),
            comments(&formatted),
            "{}: comments",
            path.display()
        );
        assert_eq!(
            run_lines(&source),
            run_lines(&formatted),
            "{}: run directive text",
            path.display()
        );
        assert_eq!(
            runs(&source).unwrap(),
            runs(&formatted).unwrap(),
            "{}: run vectors",
            path.display()
        );
        assert_eq!(
            spellings(&source),
            spellings(&formatted),
            "{}: token stream",
            path.display()
        );
        assert!(
            formatted.ends_with('\n') && !formatted.ends_with("\n\n"),
            "{}: EOF",
            path.display()
        );
        assert!(
            !formatted.contains("\n\n\n"),
            "{}: blank lines",
            path.display()
        );
        assert!(
            formatted.lines().all(|line| line == line.trim_end()),
            "{}: trailing space",
            path.display()
        );
        let formatted_path = temp.put(path.strip_prefix(root).unwrap(), &formatted);
        programs.push((path, source, formatted_path));
    }
    for (path, source, formatted_path) in programs {
        let file = path.to_str().unwrap();
        let after = fs::read_to_string(&formatted_path).unwrap();
        let before = parse_example(path, &source);
        let after = parse_example(&formatted_path, &after);
        assert_lowering(&before.program, &after.program, file);
        assert_contracts(&before, &after, file);
    }
    println!("Verified all {} Recant examples", files.len());
}

#[test]
fn canonical_layout_on_real_examples() {
    let feistel = format_str(&example("scoped/with_feistel.rc")).unwrap();
    assert!(feistel.contains("    with\n      let p = t * MUL\n    do\n      f ^= p\n    end;"));
    assert!(feistel.contains("    if odd then\n      call add_to(k, f)\n    fi;"));
    assert!(feistel.contains("    for j = 1 to 2 do\n      f += t\n    rof"));
    let packet = format_str(&example("scoped/typed_packet.rc")).unwrap();
    assert!(packet.contains("struct Header { u8 ver, u16 seq, bool valid }"));
    assert!(packet.contains("struct Sample {\n  i8 trim,\n  i16 delta,"));
    let inductive = format_str(&example("scoped/loop_inductive.rc")).unwrap();
    assert!(inductive.contains("    from i == 0\n      invariant i <= n"));
    assert!(inductive.contains("      decreases n - i\n    do\n      skip\n    loop\n"));
    let source = example("shift_rotate.rc").replace("x0", "rotl");
    let source = source.replace("procedure main", "procedure main\n requires rotl  ==0");
    let formatted = format_str(&source).unwrap();
    assert!(formatted.contains("  requires rotl == 0\n"));
    assert_eq!(spellings(&source), spellings(&formatted));
    let source = example("scoped/q16_import.rc").replace("q16_sat.rc", ".//q16_sat.rc");
    let formatted = format_str(&source).unwrap();
    assert!(formatted.contains("import \".//q16_sat.rc\""));
    assert_eq!(spellings(&source), spellings(&formatted));

    let source = example("scoped/q16_sat.rc");
    let (header, _) = source.split_once("procedure q16_add").unwrap();
    assert_eq!(spellings(header), spellings(&format_str(header).unwrap()));

    let source = example("expressions.rc").replace(
        "t2 ^= !(x == y);",
        "t2^= ! (x==y) ;  // symmetric check   \n\n\n  // keep the paragraph",
    );
    let formatted = format_str(&source).unwrap();
    assert!(
        formatted.contains("  t2 ^= !(x == y); // symmetric check\n\n  // keep the paragraph\n")
    );
    assert_eq!(comments(&source), comments(&formatted));
    assert_eq!(spellings(&source), spellings(&formatted));
    assert_eq!(format_str(&formatted).unwrap(), formatted);
}

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_recant-fmt"))
}

#[test]
fn edition_is_preserved_and_separated_from_the_rest_of_the_header() {
    let source = example("scoped/q16_import.rc");
    let source = format!("edition    \"2026\" // default\n{source}");
    let formatted = format_str(&source).unwrap();
    assert!(formatted.starts_with("edition \"2026\" // default\n\n"));
    assert_eq!(spellings(&source), spellings(&formatted));
    assert_eq!(comments(&source), comments(&formatted));
    assert_eq!(formatted, format_str(&formatted).unwrap());
    for (source, expected) in [
        (
            "edition\"2026\" import \"lib.rc\"",
            "edition \"2026\"\n\nimport \"lib.rc\"\n",
        ),
        ("edition \"2026\"", "edition \"2026\"\n"),
        (
            "edition \"2026\" procedure main skip",
            "edition \"2026\"\n\nprocedure main\n  skip\n",
        ),
    ] {
        assert_eq!(format_str(source).unwrap(), expected);
        assert_eq!(format_str(expected).unwrap(), expected);
    }
}

#[test]
fn formatter_binary_rewrites_an_edition_header_once() {
    let dir = Temp::new();
    let source = example("scoped/loop_inductive.rc");
    let path = dir.put(
        Path::new("loop_inductive.rc"),
        &source.replace("edition \"2026\"\n\n", "edition    \"2026\"\n"),
    );
    let first = cli().arg(&path).output().unwrap();
    assert!(first.status.success(), "{first:?}");
    let formatted = fs::read_to_string(&path).unwrap();
    assert!(formatted.contains("edition \"2026\"\n\nstruct Band"));
    let second = cli().arg("--check").arg(&path).output().unwrap();
    assert!(second.status.success(), "{second:?}");
    assert_eq!(formatted, fs::read_to_string(&path).unwrap());
    let invalid = formatted.replace("\"2026\"", "\"2025\"");
    fs::write(&path, &invalid).unwrap();
    let refused = cli().arg(&path).output().unwrap();
    assert_eq!(refused.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("R-EDT-001"));
    assert_eq!(invalid, fs::read_to_string(path).unwrap());
}

fn stdin(args: &[&str], source: &str) -> Output {
    let mut child = cli()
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

fn status(output: &Output, code: i32) {
    assert_eq!(
        output.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn cli_checks_prints_and_rewrites_a_real_file() {
    let temp = Temp::new();
    let original = example("chacha_quarter_round.rc");
    let formatted = format_str(&original).unwrap();
    let messy = format!("\n{original}   \n");
    let path = temp.put(Path::new("quarter round.rc"), &messy);
    let output = cli().arg("--check").arg(&path).output().unwrap();
    status(&output, 1);
    assert_eq!(
        String::from_utf8(output.stderr).unwrap().trim_end(),
        path.to_str().unwrap()
    );
    assert!(output.stdout.is_empty());
    let output = cli().arg("--stdout").arg(&path).output().unwrap();
    status(&output, 0);
    assert_eq!(output.stdout, formatted.as_bytes());
    assert_eq!(fs::read_to_string(&path).unwrap(), messy);
    status(&cli().arg(&path).output().unwrap(), 0);
    assert_eq!(fs::read_to_string(&path).unwrap(), formatted);
    status(&cli().arg("--check").arg(&path).output().unwrap(), 0);
    let before = fs::metadata(&path).unwrap().modified().unwrap();
    status(&cli().arg(&path).output().unwrap(), 0);
    assert_eq!(fs::metadata(path).unwrap().modified().unwrap(), before);
}

#[test]
fn cli_accepts_stdin_and_preserves_run_recognition() {
    let original = example("scoped/q16_import.rc");
    let run = run_lines(&original)[0];
    let source = format!("  {run}\r\n{original}\n\n  {run}\n{run}\n");
    let formatted = format_str(&source).unwrap();
    let output = stdin(&["-"], &source);
    status(&output, 0);
    assert_eq!(output.stdout, formatted.as_bytes());
    assert_eq!(runs(&source), runs(&formatted));
    assert_eq!(comments(&source), comments(&formatted));
    let output = stdin(&["--check", "-"], &source);
    status(&output, 1);
    assert_eq!(output.stderr, b"-\n");
    assert!(output.stdout.is_empty());
    status(&stdin(&["--check", "-"], &formatted), 0);
}

#[test]
fn cli_walks_real_files_in_order_and_skips_excluded_directories() {
    let temp = Temp::new();
    let first = example("memory/burn.rc");
    let second = example("scoped/frame_struct.rc");
    temp.put(Path::new("z.rc"), &second);
    temp.put(Path::new("a/nested/y.rc"), &first);
    temp.put(Path::new("target/rejected.rc"), "?");
    temp.put(Path::new("a/.git/rejected.rc"), "?");
    temp.put(Path::new("a/not-source.txt"), "?");
    let output = cli().arg("--stdout").arg(&temp.0).output().unwrap();
    status(&output, 0);
    let expected = format_str(&first).unwrap() + &format_str(&second).unwrap();
    assert_eq!(output.stdout, expected.as_bytes());
    assert!(output.stderr.is_empty());
}

#[test]
fn cli_rejects_broken_source_before_rewriting() {
    let temp = Temp::new();
    let original = example("expressions.rc");
    let (head, _) = original.split_once("procedure main\n").unwrap();
    let source = format!("{head}procedure main\n  if\n");
    let path = temp.put(Path::new("broken.rc"), &source);
    for flags in [&[][..], &["--check"][..], &["--stdout"][..]] {
        let output = cli().args(flags).arg(&path).output().unwrap();
        status(&output, 2);
        assert!(output.stdout.is_empty());
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(
            error.contains("broken.rc") && error.contains("R-SYN-001"),
            "{error}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), source);
    }
    status(&cli().arg("--unknown").output().unwrap(), 2);
}

#[test]
fn formats_empty_and_comment_only_modules_idempotently() {
    for (input, expected) in [
        ("", ""),
        ("   \r\n\t\n", ""),
        ("  // just a comment\r\n", "// just a comment\n"),
        ("// run: [0] -> [0]\r\n", "// run: [0] -> [0]\n"),
        ("  // run: [0] -> [0]\n", "  // run: [0] -> [0]\n"),
    ] {
        let formatted = format_str(input).unwrap();
        assert_eq!(formatted, expected);
        assert_eq!(format_str(&formatted).unwrap(), formatted);
        let output = stdin(&["-"], input);
        status(&output, 0);
        assert_eq!(output.stdout, formatted.as_bytes());
    }
}

#[cfg(unix)]
#[test]
fn cli_refuses_explicit_symlinks_and_skips_symlink_loops() {
    use std::os::unix::fs::symlink;

    let temp = Temp::new();
    let real_rc = example("memory/burn.rc");
    let raw = format!("  {real_rc}");
    let target_txt = temp.put(Path::new("real.txt"), &raw);
    let sneaky_rc = temp.0.join("sneaky.rc");
    symlink(&target_txt, &sneaky_rc).unwrap();
    status(&cli().arg(&sneaky_rc).output().unwrap(), 2);
    assert_eq!(fs::read_to_string(&target_txt).unwrap(), raw);

    let excluded = temp.put(Path::new("target/inner.rc"), &raw);
    let symdir = temp.0.join("symdir");
    symlink(excluded.parent().unwrap(), &symdir).unwrap();
    status(&cli().arg("--check").arg(&symdir).output().unwrap(), 2);

    let walked = temp.put(Path::new("walk/ok.rc"), &real_rc);
    let walk_dir = walked.parent().unwrap();
    symlink(walk_dir, walk_dir.join("loop")).unwrap();
    symlink(&target_txt, walk_dir.join("link.rc")).unwrap();
    let output = cli().arg("--stdout").arg(walk_dir).output().unwrap();
    status(&output, 0);
    assert_eq!(output.stdout, format_str(&real_rc).unwrap().as_bytes());
}

#[test]
fn unsupported_edition_with_future_syntax_reports_unknown_edition() {
    let future = "edition \"2099\"\nprocedure main\n  x == 1\n";
    let diagnostics = format_str(future).unwrap_err();
    let [diagnostic] = diagnostics.as_slice() else {
        panic!("{diagnostics:?}");
    };
    assert_eq!(diagnostic.code.id(), "R-EDT-001");
}

fn parse_example(path: &Path, source: &str) -> Contracted {
    match contracts::parse_file(path, source) {
        Ok(program) => program,
        Err(ds)
            if ds
                .iter()
                .all(|d| d.code == recant_syntax::diag::Code::NoMain) =>
        {
            assert!(runs(source).unwrap().is_empty());
            assert!(recant_syntax::edition::is_modern(&lex(source).tokens));
            contracts::parse_file(path, &format!("{source}\nfn main() {{}}\n"))
                .unwrap_or_else(|ds| panic!("{}: {ds:?}", path.display()))
        }
        Err(ds) => panic!("{}: {ds:?}", path.display()),
    }
}
