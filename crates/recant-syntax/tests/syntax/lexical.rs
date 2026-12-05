//! The lexical rules the reference promises, each on a real example: a
//! layout or spelling change gives the same tree (or the same core terms),
//! and positions count lines however they end.

use recant_ast::diag::Code;
use recant_ast::lower::lower;
use recant_ast::span::{Lines, Pos};
use recant_syntax::parse;
use recant_syntax::parse_checked;

fn example(name: &str) -> String {
    let path = format!(
        "{}/../../spec/lang/examples/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).expect("example is readable")
}

/// `name` and its variant give the same tree (spans aside).
fn same_tree(name: &str, variant: &str) {
    let a = parse(&example(name)).unwrap_or_else(|d| panic!("{name}: {d:?}"));
    let b = parse(variant).unwrap_or_else(|d| panic!("{name} variant: {d:?}"));
    assert_eq!(a.unspanned(), b.unspanned(), "{name}");
}

/// `name` and its variant (with renamed variables) give the same core terms.
fn same_terms(name: &str, variant: &str) {
    let a = parse(&example(name))
        .map(|p| lower(&p))
        .unwrap_or_else(|d| panic!("{d:?}"));
    let b = parse(variant)
        .map(|p| lower(&p))
        .unwrap_or_else(|d| panic!("{d:?}"));
    assert_eq!(a, b, "{name}");
}

/// Replace `from` by `to` in every line of code (not in comments).
fn in_code(src: &str, from: &str, to: &str) -> String {
    src.lines()
        .map(|l| match l.starts_with("//") {
            true => l.to_string(),
            false => l.replace(from, to),
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

/// Rename the identifier `from` to `to` in every line of code.
fn rename(src: &str, from: &str, to: &str) -> String {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    src.lines()
        .map(|l| {
            if l.starts_with("//") {
                return l.to_string();
            }
            let mut out = String::new();
            let mut cur = String::new();
            for c in l.chars().chain(std::iter::once(' ')) {
                if word(c) {
                    cur.push(c);
                    continue;
                }
                out += if cur == from { to } else { &cur };
                cur.clear();
                out.push(c);
            }
            out.pop();
            out
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

#[test]
fn crlf_line_ends() {
    same_tree(
        "call_swap.rc",
        &example("call_swap.rc").replace('\n', "\r\n"),
    );
}

#[test]
fn tabs() {
    same_tree("call_swap.rc", &example("call_swap.rc").replace("  ", "\t"));
}

#[test]
fn comment_at_the_end_without_a_line_feed() {
    same_tree("call_swap.rc", &(example("call_swap.rc") + "// end"));
}

#[test]
fn no_spaces_around_symbols() {
    let src = example("call_swap.rc");
    same_tree("call_swap.rc", &in_code(&src, "x0 <=> x1", "x0<=>x1"));
    same_tree("call_swap.rc", &in_code(&src, "x0 += x1", "x0+=x1"));
}

/// A name that starts with a keyword is an identifier.
#[test]
fn keyword_prefix_is_an_identifier() {
    let src = rename(&example("call_swap.rc"), "x0", "iffy");
    same_terms("call_swap.rc", &src);
    let p = parse_checked(&src).unwrap_or_else(|ds| panic!("{}", ds[0]));
    assert_eq!(p.vars[0].text, "iffy");
}

/// `rotl` is not reserved: `rotl rotl= 16` rotates the variable rotl.
#[test]
fn rotl_is_a_variable_name() {
    let src = example("chacha_quarter_round.rc");
    let renamed = rename(&src, "d", "rotl");
    assert!(renamed.contains("rotl rotl= 16"));
    same_terms("chacha_quarter_round.rc", &renamed);
}

/// The line and column of the first diagnostic of `src`.
fn first_pos(src: &str) -> (Code, Pos) {
    let ds = parse_checked(src).expect_err("a diagnostic");
    (ds[0].code, Lines::new(src).pos(ds[0].span.start))
}

#[test]
fn positions_count_every_kind_of_line_end() {
    let src = in_code(&example("dot_product.rc"), "uncall dot", "uncall dott");
    let want = first_pos(&src);
    assert_eq!(want.0, Code::UnknownProcedure);
    for end in ["\r\n", "\r"] {
        assert_eq!(first_pos(&src.replace('\n', end)), want, "{end:?}");
    }
}

#[test]
fn empty_file() {
    let ds = parse_checked("").expect_err("an empty file is no program");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(first_pos(""), (Code::Syntax, Pos { line: 1, col: 1 }));
    assert!(
        ds[0].message.ends_with("found the end of input"),
        "{}",
        ds[0]
    );
}
