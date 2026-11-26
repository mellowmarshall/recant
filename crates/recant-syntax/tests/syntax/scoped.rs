//! The derived forms `local x = e do b delocal x = d`, `for i = lo to hi
//! do b rof` and `~e` (spec/lang/README.md, Derived forms): each example
//! of spec/lang/examples/scoped reads as the core program its derivation
//! states, written out by hand; and each rule of the scopes refuses one
//! mistake made in a real example. The examples' run lines are checked on
//! R-MIR and the emulator, forward and backward, by `recant run`.

use crate::cases;

use cases::{At, example, expect, want};
use recant_syntax::diag::Code;
use recant_syntax::lower::lower;
use recant_syntax::parse;

/// `sugar` reads as the same tree as `core`, the derivation written out.
fn same(sugar: &str, core: &str) {
    let a = parse(sugar).unwrap_or_else(|d| panic!("{sugar}\n{d:?}"));
    let b = parse(core).unwrap_or_else(|d| panic!("{core}\n{d:?}"));
    assert_eq!(a.unspanned(), b.unspanned(), "{sugar}");
    let (a, b) = (lower(&a).expect("checks"), lower(&b).expect("checks"));
    assert_eq!(a, b, "{sugar}");
}

const ZERO_T: &str = "if 1 then skip else skip fi t == 0";

#[test]
fn local_is_zero_xor_body_xor_zero() {
    same(
        "x y\nprocedure main\n  local t = x + 1 do y += t delocal t = x + 1",
        &format!("x y t\nprocedure main\n  {ZERO_T}; t ^= x + 1; y += t; t ^= x + 1; {ZERO_T}"),
    );
}

/// The popcount example is the local of its index around a `from` loop.
#[test]
fn for_is_a_local_around_a_counted_loop() {
    let zero = "if 1 then skip else skip fi i == 0";
    same(
        &example("scoped/popcount.rc"),
        &format!(
            "x c i\nprocedure main\n  {zero}; i ^= 0;\n  from i == 0 do c += x & 1; x rotr= 1 \
             loop i += 1 until i == 31;\n  i ^= 31; {zero}"
        ),
    );
}

#[test]
fn complement_is_xor_with_all_ones() {
    same(
        "x y\nprocedure main\n  y ^= ~x & ~~x",
        "x y\nprocedure main\n  y ^= (x ^ 0xFFFFFFFF) & ((x ^ 0xFFFFFFFF) ^ 0xFFFFFFFF)",
    );
}

/// Two locals of one name in sequence, in two procedures, or one in each
/// of two nested `for`s of other names, get slots of their own, named by
/// the first free suffix; a name in scope is its innermost slot.
#[test]
fn every_local_has_a_slot_of_its_own() {
    let p = parse(
        "t_1 a\nprocedure p\n  local t = 1 do a += t delocal t = 1;\n  \
         local t = 2 do a += t delocal t = 2\nprocedure main\n  \
         for i = 0 to 1 do for j = 2 to 3 do a += i + j rof rof",
    )
    .expect("parses");
    let vars: Vec<&str> = p.vars.iter().map(|v| v.text.as_str()).collect();
    assert_eq!(vars, ["t_1", "a", "t", "t_2", "i", "j"]);
}

/// The nested scopes of the FIR example: `t` lives inside `i`'s scope, so
/// the slots are `i` then `t`.
#[test]
fn nested_scopes_read_in_source_order() {
    let p = parse(&example("scoped/fir.rc")).expect("parses");
    let vars: Vec<&str> = p.vars.iter().map(|v| v.text.as_str()).collect();
    assert_eq!(vars, ["y", "i", "t"]);
}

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
fn a_for_body_that_writes_its_index_is_refused() {
    rejects(
        "scoped/popcount.rc",
        "x rotr= 1",
        "i rotr= 1",
        Code::IndexWrite,
        At::Edit(0, 0, 5),
        "i",
        "writes `i`, the index of its `for` loop",
    );
    rejects(
        "scoped/fir.rc",
        "t <=> m[i];",
        "t <=> i;",
        Code::IndexWrite,
        At::Edit(0, 0, 13),
        "i",
        "the index of its `for` loop",
    );
}

#[test]
fn a_local_with_a_declared_name_is_refused() {
    expect(
        "scoped/nested_locals.rc",
        &[
            ("local u = y * y do", "local z = y * y do"),
            ("delocal u = y * y", "delocal z = y * y"),
        ],
        &[want(
            Code::Shadow,
            At::Edit(0, 0, 11),
            "z",
            "local `z` has the name of a declared variable",
        )],
    );
}

#[test]
fn a_local_inside_a_local_of_its_name_is_refused() {
    expect(
        "scoped/nested_locals.rc",
        &[
            ("local u = y * y do", "local t = y * y do"),
            ("delocal u = y * y", "delocal t = y * y"),
        ],
        &[want(
            Code::Shadow,
            At::Edit(0, 0, 11),
            "t",
            "local of an enclosing scope",
        )],
    );
    expect(
        "scoped/fir.rc",
        &[
            ("local t = 0 do", "local i = 0 do"),
            ("delocal t = 0", "delocal i = 0"),
        ],
        &[want(
            Code::Shadow,
            At::Edit(0, 0, 11),
            "i",
            "local `i` has the name of a local of an enclosing scope",
        )],
    );
}

#[test]
fn a_delocal_of_another_name_is_refused() {
    rejects(
        "scoped/nested_locals.rc",
        "delocal u = y * y",
        "delocal t = y * y",
        Code::UnmatchedDelocal,
        At::Edit(0, 0, 13),
        "t",
        "`delocal t` closes `local u`",
    );
}

#[test]
fn a_for_with_its_bounds_the_wrong_way_is_refused() {
    rejects(
        "scoped/popcount.rc",
        "for i = 0 to 31 do",
        "for i = 31 to 0 do",
        Code::ForBounds,
        At::Edit(0, 0, 11),
        "31 to 0",
        "the lower bound 31 is above the upper bound 0",
    );
}

/// A local's name outside its scope is not declared, even where its slot
/// has that name: before its `local`, after its `delocal`, and in another
/// procedure.
#[test]
fn a_local_outside_its_scope_is_undeclared() {
    rejects(
        "scoped/nested_locals.rc",
        "z ^= acc;",
        "z ^= u;",
        Code::Undeclared,
        At::Edit(0, 0, 8),
        "u",
        "it names a local, which only its own scope can use",
    );
    rejects(
        "scoped/fir.rc",
        "local t = 0 do",
        "local t = t do",
        Code::Undeclared,
        At::Edit(0, 0, 15),
        "t",
        "it names a local",
    );
}

/// Several mistakes in one program are all reported, in source order.
#[test]
fn every_scope_mistake_is_reported() {
    expect(
        "scoped/fir.rc",
        &[
            ("for i = 0 to 3 do", "for y = 3 to 0 do"),
            ("y += t * (i + 1);", "y += t;"),
        ],
        &[
            want(Code::Shadow, At::Edit(0, 0, 7), "y", "declared variable"),
            want(
                Code::ForBounds,
                At::Edit(0, 0, 11),
                "3 to 0",
                "lower bound 3",
            ),
            want(
                Code::IndexWrite,
                At::Edit(1, 0, 7),
                "y",
                "the index of its `for`",
            ),
        ],
    );
}

/// A missing `rof` or `delocal` is a syntax error that names it.
#[test]
fn a_missing_closer_is_a_syntax_error() {
    rejects(
        "scoped/popcount.rc",
        "  rof",
        "",
        Code::Syntax,
        At::Edit(0, -1, 14),
        "",
        "\"rof\"",
    );
    rejects(
        "scoped/nested_locals.rc",
        "delocal t = x * x",
        "",
        Code::Syntax,
        At::Edit(0, 2, 1),
        "procedure",
        "\"delocal\"",
    );
}
