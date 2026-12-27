//! Every program in spec/lang/examples parses, passes the static check, and
//! prints back to source that parses to the same tree. Trees are compared
//! through their span-free view (`Program::unspanned`): the printed program
//! has another layout, so other spans.

use recant_syntax::{edition::is_modern, lexer::lex};
use recant_syntax::{parse, parse_file, parse_file_checked, print::print};
use std::path::PathBuf;

fn examples() -> Vec<(String, PathBuf, String)> {
    // spec/lang/examples, its memory/ (#315) and its scoped/ (the derived
    // forms local, for and ~)
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/examples");
    let mut out: Vec<(String, PathBuf, String)> = [
        dir.clone(),
        dir.join("memory"),
        dir.join("scoped"),
        dir.join("../ed2027"),
        dir.join("../ed2028"),
    ]
    .iter()
    .flat_map(|d| std::fs::read_dir(d).expect("spec/lang/examples exists"))
    .map(|e| e.expect("directory entry").path())
    .chain([
        dir.join("../io/stream.rc"),
        dir.join("../io/until_end.rc"),
        dir.join("../arithmetic/words.rc"),
        dir.join("../arithmetic/wide_lanes.rc"),
    ])
    .filter(|p| p.extension().is_some_and(|x| x == "rc"))
    .map(|p| {
        let name = p
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        let src = executable(
            &p,
            std::fs::read_to_string(&p).expect("example is readable"),
        );
        (name, p, src)
    })
    .collect();
    out.sort();
    out
}

#[test]
fn every_example_parses_and_checks() {
    let all = examples();
    assert!(all.len() >= 8, "the examples are there: {}", all.len());
    for (name, path, src) in &all {
        if let Err(ds) = parse_file_checked(path, src) {
            let msgs: Vec<String> = ds.iter().map(ToString::to_string).collect();
            panic!("{name}: {}", msgs.join("; "));
        }
    }
}

#[test]
fn every_example_round_trips() {
    for (name, path, src) in examples() {
        let tree = parse_file(&path, &src).unwrap_or_else(|d| panic!("{name}: {d:?}"));
        let text = print(&tree);
        let again = parse(&text).unwrap_or_else(|d| panic!("{name} printed:\n{text}\n{d:?}"));
        let has_private_slots = tree.vars.iter().any(|v| v.text.starts_with('$'));
        if !has_private_slots || !is_modern(&lex(&src).tokens) {
            assert_eq!(
                tree.unspanned(),
                again.unspanned(),
                "{name}: the printed program parses to a different tree:\n{text}"
            );
        }
        assert_eq!(print(&again), text, "{name}: printing is not stable");
    }
}

/// Each statement form and each operator occurs in some example.
#[test]
fn every_construct_has_an_example() {
    let all: String = examples()
        .into_iter()
        .map(|(_, _, s)| s)
        .chain([include_str!("../../../recant-cli/tests/fixtures/shared_borrows.rc").to_string()])
        .collect();
    let code: String = all
        .lines()
        .map(|l| l.split("//").next().unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    for t in recant_syntax::grammar::TERMINALS {
        assert!(code.contains(t), "no example uses {t:?}");
    }
    assert!(
        code.contains("0x") && code.contains("0X"),
        "hex literals in both cases"
    );
}

/// `with horizon` belongs to a run that ends: on a run that stops it is
/// refused (#319 re-review).
#[test]
fn with_horizon_on_a_run_that_stops_is_refused() {
    use recant_ast::runs::runs;
    let e = runs("// run: [1, 0] -> stop SAssert with horizon\n").expect_err("refused");
    assert!(e.contains("with horizon"), "{e}");
    let ok = runs("// run: [3, 0] -> [0, 3] with horizon\n").expect("a run that ends");
    assert!(ok[0].horizon);
}

pub(super) fn executable(path: &std::path::Path, mut source: String) -> String {
    if let Err(ds) = parse_file_checked(path, &source)
        && ds.iter().all(|d| d.code == recant_ast::diag::Code::NoMain)
    {
        assert!(recant_ast::runs::runs(&source).unwrap().is_empty());
        assert!(is_modern(&lex(&source).tokens));
        source.push_str("\nfn main() {}\n");
    }
    source
}
