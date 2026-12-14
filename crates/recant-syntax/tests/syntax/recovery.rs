//! Programs with several mistakes report exactly the expected set of
//! diagnostics, in both renderings: every independent error, and no
//! cascade. Each program is a real example of spec/lang/examples with
//! mistakes made in it.

use crate::cases;
use crate::json;

use cases::{At, Want, example, expect, want};
use recant_ast::diag::{Code, Diagnostic, MAX_DIAGNOSTICS};
use recant_syntax::parse_checked;
use recant_syntax::render::{human_all, json_all};

/// Expect `wants` from the edits of `name`, in both renderings.
fn reports(name: &str, edits: &[(&str, &str)], wants: &[Want]) -> (String, Vec<Diagnostic>) {
    let (src, ds) = expect(name, edits, wants);
    json::assert_json(&ds, &src);
    assert_eq!(human_all(&ds, &src).lines().count(), ds.len());
    (src, ds)
}

#[test]
fn three_mistakes_in_three_procedures() {
    let (src, ds) = reports(
        "sum_loop.rc",
        &[
            ("  skip", "  skip;"),
            ("x1 += x0", "x1 += += x0"),
            ("call add", "call"),
        ],
        &[
            want(
                Code::Syntax,
                At::Edit(0, 2, 1),
                "procedure",
                "found `procedure`",
            ),
            want(Code::Syntax, At::Edit(1, 0, 9), "+=", "found `+=`"),
            want(
                Code::Syntax,
                At::Edit(2, 1, 3),
                "loop",
                "expected identifier, found `loop`",
            ),
        ],
    );
    assert_eq!(
        human_all(&ds, &src),
        "21:1: R-SYN-001 syntax: expected \"assert\", \"burn\", \"call\", \"for\", \"from\", \"if\", \"in_end\", \"in_exch\", \"let\", \"local\", \"match\", \"out_commit\", \"park\", \"parkz\", \"skip\", \"uncall\", \"wake\", \"wakez\", \"with\" or identifier, found `procedure`\n\
         22:9: R-SYN-001 syntax: expected \"!\", \"(\", \"-\", \"declassify\", \"len\", \"m\", \"old\", \"sdiv64\", \"smulhi64\", \"srem64\", \"udiv64\", \"umulhi64\", \"urem64\", \"~\", byte string literal, character literal, identifier or number, found `+=`\n\
         28:3: R-SYN-001 syntax: expected identifier, found `loop`\n"
    );
}

#[test]
fn missing_fi_then_a_later_error() {
    reports(
        "call_swap.rc",
        &[("  fi x0 == 12", "  x0 == 12"), ("x0 <=> x1", "x0 <=>")],
        &[
            want(
                Code::Syntax,
                At::Edit(0, 0, 3),
                "x0",
                "\"fi\", \"|\" or \"||\", found `x0`",
            ),
            want(
                Code::Syntax,
                At::Edit(1, 0, 9),
                "",
                "expected \"m\" or identifier, found the end of input",
            ),
        ],
    );
}

/// The missing `until` is taken as there, so the statement after the
/// inner loop is still read.
#[test]
fn missing_until_then_a_later_error_in_the_same_loop() {
    reports(
        "nested_loops.rc",
        &[("until j == n;", "j == n;"), ("j -= n", "j -= )")],
        &[
            want(
                Code::Syntax,
                At::Edit(0, 0, 5),
                "j",
                "\";\" or \"until\", found `j`",
            ),
            want(Code::Syntax, At::Edit(1, 0, 10), ")", "found `)`"),
        ],
    );
}

/// The `if` is in error once its then-branch is: its missing `fi` is not
/// reported again.
#[test]
fn an_error_inside_a_broken_if_is_reported_once() {
    reports(
        "fibonacci.rc",
        &[("x1 += 1;", "x1 += ;"), ("fi x1 == x2", "x1 == x2")],
        &[want(Code::Syntax, At::Edit(0, 0, 11), ";", "found `;`")],
    );
}

/// The skip of a broken condition passes the block's own `else` and
/// `fi`, or its own `;`, `loop` and `until` and the blocks inside it.
#[test]
fn a_broken_condition_is_one_error() {
    reports(
        "call_swap.rc",
        &[("if x0 == 12 then", "if x0 == then")],
        &[want(
            Code::Syntax,
            At::Edit(0, 0, 12),
            "then",
            "found `then`",
        )],
    );
    reports(
        "nested_loops.rc",
        &[("from i == 0 do", "from i == do")],
        &[want(Code::Syntax, At::Edit(0, 0, 13), "do", "found `do`")],
    );
}

/// Text after a statement is skipped to the next `;`, and the body goes on.
#[test]
fn text_after_a_statement_then_a_later_error() {
    reports(
        "dot_product.rc",
        &[
            ("x6 += x0 * x3;", "x6 += x0 * x3 x3;"),
            ("x6 += x2 * x5", "x6 += x2 * * x5"),
        ],
        &[
            want(Code::Syntax, At::Edit(0, 0, 17), "x3", "found `x3`"),
            want(Code::Syntax, At::Edit(1, 0, 14), "*", "found `*`"),
        ],
    );
}

#[test]
fn a_lexical_and_a_syntax_error() {
    reports(
        "shift_rotate.rc",
        &[
            ("x1 ^= x0 << 7;", "x1 ^= x0 << 7 @;"),
            ("x2 rotl= 7", "x2 rotl="),
        ],
        &[
            want(Code::BadCharacter, At::Edit(0, 0, 17), "@", "'@'"),
            want(
                Code::Syntax,
                At::Edit(1, 0, 11),
                "",
                "found the end of input",
            ),
        ],
    );
}

/// A run of characters that start no token is one error; the JSON
/// rendering escapes its quote and backslash.
#[test]
fn quote_and_backslash() {
    let (src, ds) = reports(
        "call_swap.rc",
        &[("x0 += x1;", "x0 += x1 \"\\;")],
        &[want(Code::BadCharacter, At::Edit(0, 0, 12), "\"\\", "'\"'")],
    );
    assert_eq!(
        json_all(&ds, &src),
        "[\n{\"code\":\"R-LEX-001\",\"name\":\"bad-character\",\"severity\":\"error\",\
         \"message\":\"no token starts with '\\\"'\",\"span\":{\"start\":507,\"end\":509},\
         \"line\":15,\"column\":12,\"expected\":[],\
         \"hint\":\"remove the character, or write it inside a `//` comment; names are letters, digits and `_`\",\
         \"laws\":[]}\n]"
    );
}

#[test]
fn every_check_violation() {
    reports(
        "dot_product.rc",
        &[
            ("x6 += x0 * x3", "x6 += x0 * x6"),
            ("x7 ^= x6", "x8 ^= x6"),
            ("uncall dot", "uncall dott"),
            ("procedure main", "procedure run"),
        ],
        &[
            want(Code::NoMain, At::Start, "", "no procedure `main`"),
            want(Code::SelfUpdate, At::Edit(0, 0, 14), "x6", "own update"),
            want(
                Code::Undeclared,
                At::Edit(1, 0, 3),
                "x8",
                "`x8` is not declared",
            ),
            want(
                Code::UnknownProcedure,
                At::Edit(2, 0, 10),
                "dott",
                "no procedure `dott`",
            ),
        ],
    );
}

/// Example `name` with the statement `stmt` in place of `line`, `n` times.
fn flood(name: &str, line: &str, stmt: &str, n: usize) -> String {
    let body = vec![stmt; n].join(";\n  ");
    example(name).replacen(&format!("\n  {line}"), &format!("\n  {body}"), 1)
}

/// Past the bound, 99 diagnostics and `too-many` at the 100th.
fn bounded(src: &str, code: Code) {
    let ds = parse_checked(src).expect_err("rejected");
    assert_eq!(ds.len(), MAX_DIAGNOSTICS, "{ds:?}");
    assert!(
        ds[..MAX_DIAGNOSTICS - 1].iter().all(|d| d.code == code),
        "{ds:?}"
    );
    assert_eq!(ds[MAX_DIAGNOSTICS - 1].code, Code::TooMany);
    assert!(ds[MAX_DIAGNOSTICS - 1].span.start > ds[MAX_DIAGNOSTICS - 2].span.start);
    json::assert_json(&ds, src);
}

#[test]
fn diagnostics_are_bounded() {
    let syntax = |n| flood("shift_rotate.rc", "x2 ^= x0", "x2 ^= ", n);
    bounded(&syntax(150), Code::Syntax);
    bounded(&syntax(101), Code::Syntax);
    bounded(
        &flood("shift_rotate.rc", "x2 ^= x0", "x2 ^= x0 @", 150),
        Code::BadCharacter,
    );
    bounded(
        &flood("shift_rotate.rc", "x2 ^= x0", "x9 ^= x0", 150),
        Code::Undeclared,
    );
    // at the bound: every one
    for n in [99, 100] {
        let ds = parse_checked(&syntax(n)).expect_err("rejected");
        assert_eq!(ds.len(), n);
        assert!(ds.iter().all(|d| d.code == Code::Syntax));
    }
}

/// Lexical errors in text skipped after a syntax error are not reported,
/// however many there are.
#[test]
fn skipped_lexical_errors_are_not_counted() {
    let src = flood(
        "shift_rotate.rc",
        "x2 ^= x0",
        &format!("x2 ^= ){}", " @".repeat(150)),
        1,
    );
    let ds = parse_checked(&src).expect_err("rejected");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::Syntax);
}

/// The error at the next `procedure` belongs to the statement before it:
/// the broken name of that procedure is reported too.
#[test]
fn a_trailing_semicolon_then_a_broken_procedure() {
    reports(
        "sum_loop.rc",
        &[
            ("  skip", "  skip;"),
            ("procedure add", "procedure 1"),
            ("call add", "call"),
        ],
        &[
            want(
                Code::Syntax,
                At::Edit(0, 2, 1),
                "procedure",
                "found `procedure`",
            ),
            want(
                Code::Syntax,
                At::Edit(1, 0, 11),
                "1",
                "expected identifier, found `1`",
            ),
            want(Code::Syntax, At::Edit(2, 1, 3), "loop", "found `loop`"),
        ],
    );
}

/// A lexical error hides no syntax error that is not at it.
#[test]
fn a_lexical_error_then_a_syntax_error_in_the_same_block() {
    reports(
        "call_swap.rc",
        &[
            ("    x1 += 1", "    x1 += 18446744073709551616"),
            ("  fi x0 == 12", "  x0 == 12"),
        ],
        &[
            want(
                Code::BadLiteral,
                At::Edit(0, 0, 11),
                "18446744073709551616",
                "below 2^64",
            ),
            want(Code::Syntax, At::Edit(1, 0, 3), "x0", "found `x0`"),
        ],
    );
}

/// A statement missing where the skip stops is one error, not two.
#[test]
fn one_error_at_one_token() {
    reports(
        "call_swap.rc",
        &[("  call p;", "  call p; fi;")],
        &[want(Code::Syntax, At::Edit(0, 0, 11), "fi", "found `fi`")],
    );
}

/// Nothing after the point where the program nests too deep is reported.
#[test]
fn too_deep_stops_reading() {
    let deep = format!("x1 ^= {}x0{}", "(".repeat(200), ")".repeat(200));
    reports(
        "shift_rotate.rc",
        &[
            ("x1 ^= x0 << 7", "x1 ^= "),
            ("x1 ^= x0 >> 25", &deep),
            ("x2 rotl= 7", "x2 rotl= 7 @"),
        ],
        &[
            want(Code::Syntax, At::Edit(0, 0, 9), ";", "found `;`"),
            want(
                Code::TooDeep,
                At::Edit(1, 0, 99),
                "(",
                "1000 grammar productions",
            ),
        ],
    );
}
