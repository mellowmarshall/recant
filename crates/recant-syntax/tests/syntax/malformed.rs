//! Malformed programs are rejected with the expected diagnostic: its code,
//! its position, the text of its span and its message. Each case is one
//! mistake made in a real example of spec/lang/examples.

use crate::cases;

use cases::{At, expect, want};
use recant_syntax::diag::Code;

/// Edit the first line of code of example `name` that contains `from`, and
/// expect one diagnostic.
fn rejects(
    name: &str,
    from: &str,
    to: &str,
    code: Code,
    at: At,
    text: &'static str,
    says: &'static str,
) {
    expect(name, &[(from, to)], &[want(code, at, text, says)]);
}

#[test]
fn missing_fi() {
    rejects(
        "call_swap.rc",
        "  fi x0 == 12",
        "  x0 == 12",
        Code::Syntax,
        At::Edit(0, 0, 3),
        "x0",
        "\"fi\" or \"|\", found `x0`",
    );
}

#[test]
fn omitted_fi_modifies_condition() {
    rejects(
        "fibonacci.rc",
        "  fi x1 == x2",
        "  fi",
        Code::IfConditionWrite,
        At::Edit(0, 0, 3),
        "fi",
        "omitted `fi` exit assertion cannot reuse condition: `n` is modified in the `else` branch",
    );
}

#[test]
fn missing_until_condition() {
    rejects(
        "sum_loop.rc",
        "  until x0 == x2",
        "  until",
        Code::Syntax,
        At::Edit(0, 0, 8),
        "",
        "expected \"!\", \"(\", \"m\", \"old\", \"~\", identifier or number, found the end of input",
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
        At::Edit(0, -1, 9),
        "",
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
        At::Edit(0, 0, 10),
        "x0",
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
        At::Edit(0, 0, 14),
        "x6",
        "`x6` occurs in the expression of its own update",
    );
    rejects(
        "chacha_quarter_round.rc",
        "b rotl= 7",
        "b rotl= b",
        Code::SelfUpdate,
        At::Edit(0, 0, 27),
        "b",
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
        At::Edit(0, 0, 10),
        "dott",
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
        At::Edit(0, 0, 10),
        "main",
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
        At::Edit(0, 0, 3),
        "x3",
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
        At::Edit(0, 0, 19),
        "0X10F0F0F0F",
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
        At::Edit(0, 0, 27),
        "16a",
        "`16a`",
    );
    rejects(
        "shift_rotate.rc",
        "x0 >> 25",
        "x0 >> 0x",
        Code::BadLiteral,
        At::Edit(0, 0, 15),
        "0x",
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
        At::Edit(0, 0, 16),
        "==",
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
        At::Edit(0, 0, 11),
        "!",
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
        At::Edit(0, 0, 12),
        "@",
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
        At::Edit(0, 0, 9),
        "+=",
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
        "",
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
        At::Edit(0, 3, 11),
        "add",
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
        At::Edit(0, 0, 11),
        "do",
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
        At::Edit(0, 0, 12),
        "rotl=",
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
        At::Edit(0, 0, 14),
        "",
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
        At::Edit(0, 0, 3),
        "é",
        "'é'",
    );
}
