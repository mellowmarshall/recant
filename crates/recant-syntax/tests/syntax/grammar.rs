//! The committed grammar tables are the generator's output for the
//! committed grammar, and the generator refuses a grammar it cannot name or
//! resolve. Each refusal edits the real spec/lang/grammar.ebnf.

use recant_syntax::tablegen::generate;

const GRAMMAR: &str = include_str!("../../../../spec/lang/grammar.ebnf");
const TABLES: &str = include_str!("../../src/grammar.rs");
const PATH: &str = "spec/lang/grammar.ebnf";

#[test]
fn tables_are_fresh() {
    let t = generate(GRAMMAR, PATH).expect("the grammar generates");
    assert!(
        t == TABLES,
        "crates/recant-syntax/src/grammar.rs is stale: run scripts/generate/all.sh"
    );
}

fn refuses(from: &str, to: &str, says: &str) {
    let edited = GRAMMAR.replacen(from, to, 1);
    assert_ne!(edited, GRAMMAR, "the edit {from:?} applies");
    let Err(e) = generate(&edited, PATH) else {
        panic!("{from:?} -> {to:?} is accepted");
    };
    assert!(e.contains(says), "{e}");
}

#[test]
fn an_inline_symbol_needs_a_name() {
    refuses(
        "procedure = \"procedure\", identifier, [ parameter list ], statements ;",
        "procedure = \"procedure\", identifier, [ parameter list ], \":\", statements ;",
        "the terminal \":\" needs a production of its own",
    );
}

#[test]
fn an_undefined_name_is_refused() {
    refuses(
        "call statement = \"call\", identifier, [ argument list ] ;",
        "call statement = \"call\", procedure name, [ argument list ] ;",
        "procedure name is not defined",
    );
}

#[test]
fn an_unused_production_is_refused() {
    refuses(
        "park operator = park | park zero ;",
        "park operator = park ;",
        "park zero is never used",
    );
}

#[test]
fn a_production_at_both_levels_is_refused() {
    refuses(
        "shift = sum, { shift operator, const word } ;",
        "shift = sum, { shift operator, digit } ;",
        "digit is used at both levels",
    );
}

#[test]
fn an_unknown_special_sequence_is_refused() {
    refuses(
        "white space = \" \" | ? tab ?",
        "white space = \" \" | ? form feed ?",
        "unknown special sequence ? form feed ?",
    );
}

#[test]
fn a_production_defined_twice_is_refused() {
    refuses(
        "times = \"*\" ;",
        "times = \"*\" ;\ntimes = \"x\" ;",
        "times is defined twice",
    );
}

#[test]
fn left_recursion_is_refused() {
    refuses(
        "bit or = bit xor, { or, bit xor } ;",
        "bit or = bit or, or, bit xor | bit xor ;",
        "bit or is left recursive: bit or -> bit or",
    );
}

#[test]
fn an_empty_alternative_before_another_is_refused() {
    refuses(
        "statement = skip statement",
        "statement = [ skip statement ]",
        "alternative 1 matches the empty input",
    );
}

#[test]
fn a_literal_that_hides_a_later_one_is_refused() {
    refuses(
        "comment = \"//\",",
        "comment = ( \"/\" | \"//\" ),",
        "the alternative \"/\" hides the later \"//\"",
    );
    refuses(
        "comparison operator = equal | less ;",
        "comparison operator = equal | less | equal ;",
        "the alternative \"==\" hides the later \"==\"",
    );
}

#[test]
fn a_special_sequence_out_of_place_is_refused() {
    refuses(
        "identifier = name - ? keyword ? ;",
        "identifier = name | ? keyword ? ;",
        "? keyword ? stands only on the right of \"-\"",
    );
    refuses(
        "semicolon = \";\" ;",
        "semicolon = \";\" | ? line feed ? ;",
        "? line feed ? stands only in a lexical production",
    );
}

#[test]
fn two_productions_with_one_rust_name_are_refused() {
    refuses(
        "product = unary, { times, unary } ;",
        "product = unary, { ( times | Times ), unary } ;\nTimes = \"x\" ;",
        "times gets the same Rust name as another production",
    );
}
