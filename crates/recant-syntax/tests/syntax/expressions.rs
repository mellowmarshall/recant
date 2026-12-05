//! Precedence and associativity come from the grammar: each case is a
//! statement of examples/expressions.rc, lowered to its core term.

use recant_ast::lower::lower;

use recant_syntax::parse;

/// The core term of `main` when its body is `stmt`, over the variables of
/// examples/expressions.rc.
fn term(stmt: &str) -> String {
    let src = format!("x y t0 t1 t2 t3 t4 t5\n\nprocedure main\n  {stmt}\n");
    let p = parse(&src).unwrap_or_else(|d| panic!("{stmt}: {d:?}"));
    lower(&p).unwrap_or_else(|ds| panic!("{stmt}: {ds:?}")).prog
}

#[test]
fn and_binds_tighter_than_or_and_shift_tighter_than_and() {
    assert_eq!(
        term("t0 ^= x & 0xff | y << 4"),
        "SUpd{OXor{}, 2n, EOr{EAnd{EVar{0n}, ELit{lit(255)}}, EShl{EVar{1n}, 4n}}}"
    );
}

#[test]
fn product_binds_tighter_than_difference() {
    assert_eq!(
        term("t1 += x - y * 2"),
        "SUpd{OAdd{}, 3n, ESub{EVar{0n}, EMul{EVar{1n}, ELit{lit(2)}}}}"
    );
}

#[test]
fn binary_operators_group_to_the_left() {
    assert_eq!(
        term("t1 += x - y - 1"),
        "SUpd{OAdd{}, 3n, ESub{ESub{EVar{0n}, EVar{1n}}, ELit{lit(1)}}}"
    );
    assert_eq!(
        term("t5 ^= x >> 3 << 3"),
        "SUpd{OXor{}, 7n, EShl{EShr{EVar{0n}, 3n}, 3n}}"
    );
}

#[test]
fn not_binds_tightest_and_comparison_loosest() {
    assert_eq!(
        term("t2 ^= !x == y"),
        "SUpd{OXor{}, 4n, EEq{ENot{EVar{0n}}, EVar{1n}}}"
    );
    assert_eq!(
        term("t3 ^= x ^ y < x | y"),
        "SUpd{OXor{}, 5n, ELt{EXor{EVar{0n}, EVar{1n}}, EOr{EVar{0n}, EVar{1n}}}}"
    );
}

#[test]
fn hex_and_decimal_are_words() {
    assert_eq!(
        term("t0 += 0xFFFFFFFF + 4294967295"),
        "SUpd{OAdd{}, 2n, EAdd{ELit{lit(4294967295)}, ELit{lit(4294967295)}}}"
    );
}
