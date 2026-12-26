use crate::cli_fixture::comments;
use recant_ast::runs::runs_with_io;
use recant_fmt::format_str;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Kind;
use recant_syntax::parse::with_concrete;
use std::cmp::Reverse;
use std::fs;
use std::path::{Path, PathBuf};

struct Concrete {
    tokens: Vec<(Kind, String)>,
    tree: Vec<(Rule, usize, usize, usize)>,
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

pub(crate) fn run_lines(source: &str) -> Vec<&str> {
    source
        .lines()
        .filter(|line| line.starts_with("// run:"))
        .map(str::trim_end)
        .collect()
}

fn tokens_and_tree(source: &str) -> Concrete {
    with_concrete(source, |tokens, tree| {
        let tokens = tokens.into_iter().map(|t| (t.kind, t.text)).collect();
        let mut nodes = Vec::new();
        let mut pending = vec![&tree];
        while let Some(node) = pending.pop() {
            nodes.push((node.rule, node.start, node.end, node.kids.len()));
            pending.extend(node.kids.iter().rev());
        }
        Concrete {
            tokens,
            tree: nodes,
        }
    })
    .unwrap()
}

fn round_trip_file(path: &Path) -> (PathBuf, String, String) {
    let source = fs::read_to_string(path).unwrap();
    let formatted = format_str(&source).unwrap_or_else(|err| panic!("{}: {err:?}", path.display()));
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
    if formatted != source {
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
        let before = tokens_and_tree(&source);
        let after = tokens_and_tree(&formatted);
        assert_eq!(
            before.tokens,
            after.tokens,
            "{}: token stream",
            path.display()
        );
        assert!(
            before.tree == after.tree,
            "{}: concrete syntax tree",
            path.display()
        );
    } else {
        runs_with_io(&source).unwrap();
    }
    (path.to_path_buf(), source, formatted)
}

pub(crate) fn assert_source_round_trips(root: &Path) -> Vec<(PathBuf, String, String)> {
    let mut files = Vec::new();
    corpus(root, &mut files);
    files.sort();
    files.sort_by_cached_key(|p| Reverse(fs::metadata(p).map_or(0, |m| m.len())));
    assert!(!files.is_empty());
    recant_meter::par::each(&files, |path| round_trip_file(path.as_path()))
}
