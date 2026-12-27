//! The keyword, symbol and precedence lists of spec/lang/README.md agree
//! with the grammar: the terminals of the generated tables (fresh by
//! `tests/grammar.rs`) and the expression levels read from the generated
//! productions (`recant_syntax::levels`).

use recant_syntax::edition::{modern_only, spatial_only};
use recant_syntax::grammar::{KW_EDITION, MUTABLE_QUALIFIER, TERMINALS};
use recant_syntax::levels::levels;
use std::collections::BTreeSet;

const README: &str = include_str!("../../../../spec/lang/README.md");
const GUIDE: &str = include_str!("../../../../spec/lang/AGENT_GUIDE.md");

#[test]
fn runnable_documentation_blocks_parse_and_typecheck() {
    for (name, document) in [("README.md", README), ("AGENT_GUIDE.md", GUIDE)] {
        let mut block = None;
        let mut count = 0;
        for (line, text) in document.lines().enumerate() {
            match (&mut block, text.trim_end()) {
                (None, "```recant") => block = Some((line + 1, String::new())),
                (Some((start, source)), "```") => {
                    recant_syntax::parse_checked(source)
                        .unwrap_or_else(|ds| panic!("{name}:{start}: {ds:?}"));
                    count += 1;
                    block = None;
                }
                (Some((_, source)), text) => {
                    source.push_str(text);
                    source.push('\n');
                }
                (None, _) => {}
            }
        }
        assert!(block.is_none(), "{name}: unclosed runnable fence");
        assert!(count > 0, "{name}: no runnable blocks");
    }
}

/// The backticked items of the README line that starts with `head`.
fn line_items(head: &str) -> Vec<String> {
    let line = README
        .lines()
        .find(|l| l.starts_with(head))
        .unwrap_or_else(|| panic!("the README has a line starting {head:?}"));
    backticked(&line[head.len()..])
}

fn backticked(s: &str) -> Vec<String> {
    s.split('`')
        .skip(1)
        .step_by(2)
        .map(ToString::to_string)
        .collect()
}

#[test]
fn keywords_and_symbols_are_the_2026_terminals() {
    let line = README
        .lines()
        .find(|l| l.starts_with("- **Keywords.**"))
        .expect("keyword line");
    // the list ends at the first sentence
    let list = &line[..line.find(". The word").expect("keyword list ends")];
    let keywords: BTreeSet<String> = backticked(list).into_iter().collect();
    let symbols: BTreeSet<String> = line_items("- **Symbols.**").into_iter().collect();
    let (kw, sym): (Vec<&str>, Vec<&str>) = TERMINALS
        .iter()
        .copied()
        .filter(|t| !matches!(*t, KW_EDITION | MUTABLE_QUALIFIER | "as"))
        .filter(|t| !modern_only(t) && !spatial_only(t) && !matches!(*t, "at" | "2lal"))
        .partition(|t| {
            t.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        });
    let kw: BTreeSet<String> = kw.into_iter().map(String::from).collect();
    let sym: BTreeSet<String> = sym.into_iter().map(String::from).collect();
    assert_eq!(keywords, kw, "README keywords vs grammar");
    assert_eq!(symbols, sym, "README symbols vs grammar");
}

#[test]
fn the_2027_grammar_adds_only_the_new_edition_terminals() {
    let added: BTreeSet<_> = TERMINALS.into_iter().filter(|t| modern_only(t)).collect();
    assert_eq!(
        added,
        BTreeSet::from([
            "fn",
            "cant",
            "recant",
            "in",
            "type",
            "trait",
            "impl",
            "self",
            "pub",
            "needs",
            "fails",
            "rev",
            "step_by",
            "retag",
            "return",
            "while",
            "break",
            "continue",
            "simd",
            "q16",
            "q32",
            "qmul",
            "splat",
            "swap",
            "rotl_lanes",
            "rotr_lanes",
            "swap_lanes",
            "law",
            "proof",
            "->",
            "..=",
            "*=",
            "/=",
            "%=",
            "&=",
            "|=",
            "<<=",
            ">>="
        ])
    );
}

#[test]
fn precedence_line_is_the_grammars_levels() {
    let line = README
        .lines()
        .find(|l| l.starts_with("**Precedence**, loosest first:"))
        .expect("precedence line");
    let readme: Vec<Vec<String>> = line
        .split(':')
        .nth(1)
        .unwrap_or_default()
        .split('·')
        .map(backticked)
        .collect();
    let grammar: Vec<Vec<String>> = levels()
        .into_iter()
        .map(|l| l.ops.into_iter().map(String::from).collect())
        .collect();
    assert_eq!(
        grammar.len(),
        11,
        "every level of the expression grammar is read"
    );
    assert_eq!(readme, grammar);
}
