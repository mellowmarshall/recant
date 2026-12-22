use recant_ast::runs::runs_with_io;
use recant_fmt::format_str;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::{Kind, lex};
use recant_syntax::parse::with_concrete;
use std::fs;
use std::path::{Path, PathBuf};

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

pub fn comments(source: &str) -> Vec<&str> {
    source
        .lines()
        .filter_map(|line| line.find("//").map(|start| line[start..].trim_end()))
        .collect()
}

pub fn run_lines(source: &str) -> Vec<&str> {
    source
        .lines()
        .filter(|line| line.starts_with("// run:"))
        .map(str::trim_end)
        .collect()
}

pub fn spellings(source: &str) -> Vec<(Kind, String)> {
    let lexed = lex(source);
    assert!(lexed.errors.is_empty(), "{:?}", lexed.errors);
    lexed.tokens.into_iter().map(|t| (t.kind, t.text)).collect()
}

fn concrete_tree(source: &str) -> Vec<(Rule, usize, usize, usize)> {
    with_concrete(source, |_, tree| {
        let mut nodes = Vec::new();
        let mut pending = vec![&tree];
        while let Some(node) = pending.pop() {
            nodes.push((node.rule, node.start, node.end, node.kids.len()));
            pending.extend(node.kids.iter().rev());
        }
        nodes
    })
    .unwrap()
}

pub fn assert_source_round_trips(root: &Path) -> Vec<(PathBuf, String, String)> {
    let mut files = Vec::new();
    corpus(root, &mut files);
    files.sort();
    assert!(!files.is_empty());
    let mut programs = Vec::new();
    for path in files {
        let source = fs::read_to_string(&path).unwrap();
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
            runs_with_io(&source).unwrap(),
            runs_with_io(&formatted).unwrap(),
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
            concrete_tree(&source) == concrete_tree(&formatted),
            "{}: concrete syntax tree",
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
        programs.push((path, source, formatted));
    }
    programs
}
