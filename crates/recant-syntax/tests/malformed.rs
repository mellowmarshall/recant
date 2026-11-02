//! Malformed programs are rejected with the expected diagnostic. Each case
//! is one mistake made in a real example of spec/lang/examples.

use recant_syntax::diag::{Code, Diagnostic, Pos};
use recant_syntax::parse_checked;

fn example(name: &str) -> String {
    let path = format!(
        "{}/../../spec/lang/examples/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).expect("example is readable")
}

/// Where a diagnostic must be: `(lines after the edited line, column)`, or
/// the start of the file.
enum At {
    Edit(i64, u32),
    Start,
}

/// Edit the first line of code (not a comment) of example `name` that
/// contains `from`, and expect one diagnostic.
fn rejects(name: &str, from: &str, to: &str, code: Code, at: At, says: &str) {
    let src = example(name);
    let mut edited = None;
    let lines: Vec<String> = src
        .lines()
        .enumerate()
        .map(|(i, l)| {
            let code = l.split("//").next().unwrap_or_default();
            if edited.is_none() && code.contains(from) {
                edited = Some(i);
                return l.replacen(from, to, 1);
            }
            l.to_string()
        })
        .collect();
    let Some(line) = edited else {
        panic!("{name}: the edit {from:?} applies to no line of code");
    };
    let bad = lines.join("\n") + "\n";
    let ds: Vec<Diagnostic> = match parse_checked(&bad) {
        Ok(_) => panic!("{name}: {from:?} -> {to:?} is accepted"),
        Err(ds) => ds,
    };
    let [d] = &ds[..] else {
        panic!("{name}: one diagnostic expected, got {ds:?}");
    };
    let pos = match at {
        At::Edit(dl, col) => Pos {
            line: u32::try_from(i64::try_from(line).unwrap_or_default() + 1 + dl)
                .unwrap_or_default(),
            col,
        },
        At::Start => Pos { line: 1, col: 1 },
    };
    assert_eq!((d.code, d.pos), (code, pos), "{name}: {d}");
    assert!(d.message.contains(says), "{name}: {d}");
}

#[test]
fn missing_fi() {
    rejects(
        "call_swap.rc",
        "  fi x0 == 12",
        "  x0 == 12",
        Code::Syntax,
        At::Edit(0, 3),
        "\"fi\" or \"|\", found `x0`",
    );
}

#[test]
fn missing_exit_assertion() {
    rejects(
        "call_swap.rc",
        "  fi x0 == 12",
        "  fi",
        Code::Syntax,
        At::Edit(2, 1),
        "expected \"!\", \"(\", identifier or number, found `procedure`",
    );
}

/// The end of input is reported just after the last token (`skip`).
#[test]
fn missing_until() {
    rejects(
        "sum_loop.rc",
        "  until x0 == x2",
        "",
        Code::Syntax,
        At::Edit(-1, 9),
        "\";\" or \"until\", found the end of input",
    );
}

#[test]
fn swap_of_a_variable_with_itself() {
    rejects(
        "call_swap.rc",
        "x0 <=> x1",
        "x0 <=> x0",
        Code::SelfSwap,
        At::Edit(0, 10),
        "`x0` is swapped with itself",
    );
}

#[test]
fn update_reads_its_own_variable() {
    rejects(
        "dot_product.rc",
        "x6 += x2 * x5",
        "x6 += x2 * x6",
        Code::SelfUpdate,
        At::Edit(0, 14),
        "`x6` occurs in the expression of its own update",
    );
    rejects(
        "chacha_quarter_round.rc",
        "b rotl= 7",
        "b rotl= b",
        Code::SelfUpdate,
        At::Edit(0, 27),
        "could not be undone",
    );
}

#[test]
fn unknown_procedure() {
    rejects(
        "dot_product.rc",
        "uncall dot",
        "uncall dott",
        Code::UnknownProcedure,
        At::Edit(0, 10),
        "no procedure `dott`",
    );
}

#[test]
fn main_is_not_in_the_table() {
    rejects(
        "fibonacci.rc",
        "    call fib;",
        "    call main;",
        Code::UnknownProcedure,
        At::Edit(0, 10),
        "`main` is the program",
    );
}

#[test]
fn undeclared_variable() {
    rejects(
        "shift_rotate.rc",
        "x2 rotl= 7",
        "x3 rotl= 7",
        Code::Undeclared,
        At::Edit(0, 3),
        "`x3` is not declared",
    );
}

#[test]
fn literal_too_wide() {
    rejects(
        "expressions.rc",
        "0X0F0F0F0F",
        "0X10F0F0F0F",
        Code::BadLiteral,
        At::Edit(0, 19),
        "must be below 2^32",
    );
}

#[test]
fn literal_runs_into_a_name() {
    rejects(
        "chacha_quarter_round.rc",
        "d rotl= 16",
        "d rotl= 16a",
        Code::BadLiteral,
        At::Edit(0, 27),
        "`16a`",
    );
    rejects(
        "shift_rotate.rc",
        "x0 >> 25",
        "x0 >> 0x",
        Code::BadLiteral,
        At::Edit(0, 15),
        "`0x`",
    );
}

#[test]
fn comparison_does_not_chain() {
    rejects(
        "expressions.rc",
        "t2 ^= !(x == y)",
        "t2 ^= x == y == 1",
        Code::Syntax,
        At::Edit(0, 16),
        "found `==`",
    );
}

#[test]
fn not_equal_is_not_an_operator() {
    rejects(
        "expressions.rc",
        "t2 ^= !(x == y)",
        "t2 ^= x != y",
        Code::Syntax,
        At::Edit(0, 11),
        "found `!`",
    );
}

#[test]
fn stray_character() {
    rejects(
        "sum_loop.rc",
        "x1 += x0",
        "x1 += x0 @",
        Code::BadCharacter,
        At::Edit(0, 12),
        "'@'",
    );
}

/// A syntax error before a lexical error is the one reported.
#[test]
fn syntax_error_before_a_stray_character() {
    rejects(
        "sum_loop.rc",
        "x1 += x0",
        "x1 += += x0 @",
        Code::Syntax,
        At::Edit(0, 9),
        "found `+=`",
    );
}

#[test]
fn no_main() {
    rejects(
        "dot_product.rc",
        "procedure main",
        "procedure run",
        Code::NoMain,
        At::Start,
        "no procedure `main`",
    );
}

#[test]
fn procedure_declared_twice() {
    rejects(
        "sum_loop.rc",
        "procedure unused",
        "procedure add",
        Code::Duplicate,
        At::Edit(3, 11),
        "`add` is declared twice",
    );
}

#[test]
fn keyword_is_not_a_name() {
    rejects(
        "call_swap.rc",
        "procedure p",
        "procedure do",
        Code::Syntax,
        At::Edit(0, 11),
        "expected identifier, found `do`",
    );
}

/// `rotl==` is `rotl=` then `=`, by the longest-token rule, so the
/// parser finds `rotl=` where the expression should go on.
#[test]
fn rotl_equals_equals_needs_a_space() {
    rejects(
        "shift_rotate.rc",
        "x2 rotl= 7",
        "x2 ^= x0 rotl==1",
        Code::Syntax,
        At::Edit(0, 12),
        "found `rotl=`",
    );
}

#[test]
fn trailing_semicolon() {
    rejects(
        "dot_product.rc",
        "uncall dot",
        "uncall dot;",
        Code::Syntax,
        At::Edit(0, 14),
        "found the end of input",
    );
}

#[test]
fn non_ascii_name() {
    rejects(
        "shift_rotate.rc",
        "x2 rotl= 7",
        "é rotl= 7",
        Code::BadCharacter,
        At::Edit(0, 3),
        "'é'",
    );
}
