//! The derived forms `local x = e do b delocal x = d`, `for i = lo to hi
//! do b rof` and `~e` (spec/lang/README.md, Derived forms): each example
//! of spec/lang/examples/scoped reads as the core program its derivation
//! states, written out by hand; and each rule of the scopes refuses one
//! mistake made in a real example. The examples' run lines are checked on
//! R-MIR and the emulator, forward and backward, by `recant run`.

use crate::cases;

use cases::{At, example, expect, want};
use recant_ast::diag::Code;
use recant_ast::lower::lower;
use recant_syntax::{parse, parse_checked};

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

#[test]
fn parameterized_proc_specializes_and_reuses_for_uncall() {
    same(
        &example("scoped/chacha_qr_proc.rc"),
        "a0 b0 c0 d0 a1 b1 c1 d1 out\n\
         procedure qr__a0_b0_c0_d0\n\
           a0 += b0; d0 ^= a0; d0 rotl= 16;\n\
           c0 += d0; b0 ^= c0; b0 rotl= 12;\n\
           a0 += b0; d0 ^= a0; d0 rotl= 8;\n\
           c0 += d0; b0 ^= c0; b0 rotl= 7\n\
         procedure qr__a1_b1_c1_d1\n\
           a1 += b1; d1 ^= a1; d1 rotl= 16;\n\
           c1 += d1; b1 ^= c1; b1 rotl= 12;\n\
           a1 += b1; d1 ^= a1; d1 rotl= 8;\n\
           c1 += d1; b1 ^= c1; b1 rotl= 7\n\
         procedure main\n\
           call qr__a0_b0_c0_d0;\n\
           out ^= a0;\n\
           uncall qr__a0_b0_c0_d0;\n\
           call qr__a1_b1_c1_d1",
    );
}

#[test]
fn local_slot_in_parameterized_proc_avoids_param_name() {
    let p = parse_checked(
        "g\n\
         procedure p(x_1)\n\
           local x = 1 do x_1 += x delocal x = 1;\n\
           local x = 2 do x_1 += x delocal x = 2\n\
         procedure main\n\
           call p(g)",
    )
    .expect("valid");
    let vars: Vec<&str> = p.vars.iter().map(|v| v.text.as_str()).collect();
    assert_eq!(vars, ["g", "x", "x_2"]);
}

#[test]
fn wrong_arity_calls_and_main_params_are_refused() {
    rejects(
        "scoped/chacha_qr_proc.rc",
        "call qr(a0, b0, c0, d0);",
        "call qr(a0, b0);",
        Code::WrongArity,
        At::Edit(0, 0, 3),
        "call qr(a0, b0)",
        "takes 4 arguments, found 2",
    );
    rejects(
        "scoped/chacha_qr_proc.rc",
        "call qr(a0, b0, c0, d0);",
        "call qr;",
        Code::WrongArity,
        At::Edit(0, 0, 3),
        "call qr",
        "takes 4 arguments, found none",
    );
    rejects(
        "call_swap.rc",
        "call p;",
        "call p(x0);",
        Code::WrongArity,
        At::Edit(0, 0, 3),
        "call p(x0)",
        "takes no arguments, found 1",
    );
    rejects(
        "scoped/chacha_qr_proc.rc",
        "procedure main",
        "procedure main(z)",
        Code::WrongArity,
        At::Edit(0, 0, 15),
        "(z)",
        "`main` takes no parameters",
    );
}

#[test]
fn aliased_arguments_and_global_aliases_are_refused() {
    rejects(
        "scoped/chacha_qr_proc.rc",
        "call qr(a0, b0, c0, d0);",
        "call qr(a0, a0, c0, d0);",
        Code::AliasedArgument,
        At::Edit(0, 0, 15),
        "a0",
        "passed more than once to `qr`",
    );
    rejects(
        "scoped/chacha_qr_proc.rc",
        "uncall qr(a0, b0, c0, d0);",
        "uncall qr(a0, b0, a0, d0);",
        Code::AliasedArgument,
        At::Edit(0, 0, 21),
        "a0",
        "passed more than once to `qr`",
    );
    expect(
        "scoped/chacha_qr_proc.rc",
        &[
            ("a += b;", "a += out;"),
            ("call qr(a0, b0, c0, d0);", "call qr(out, b0, c0, d0);"),
        ],
        &[want(
            Code::AliasedArgument,
            At::Edit(1, 0, 11),
            "out",
            "aliases global variable `out` referenced in `qr`",
        )],
    );
    // transitive global aliasing through a 0-arg helper and through a nested parameterized helper
    let transitive = "g x\n\
                      procedure bump_g\n  g += 1\n\
                      procedure p(a)\n  call bump_g; a += 1\n\
                      procedure main\n  call p(g)";
    let ds = parse_checked(transitive).expect_err("transitive global alias refused");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::AliasedArgument);
    assert!(ds[0].message.contains("aliases global variable `g`"));

    let nested = "g x\n\
                  procedure inner(u)\n  u += g\n\
                  procedure outer(a)\n  call inner(a)\n\
                  procedure main\n  call outer(g)";
    let ds = parse_checked(nested).expect_err("nested global alias refused");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::AliasedArgument);
    assert!(ds[0].message.contains("aliases global variable `g`"));
}

#[test]
fn duplicate_and_shadowing_params_are_refused() {
    let dup = "x y\nprocedure p(a, a)\n  a += 1\nprocedure main\n  call p(x, y)";
    let ds = parse_checked(dup).expect_err("duplicate param refused");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::Duplicate);
    assert!(ds[0].message.contains("parameter `a` is declared twice"));

    let shadow_global = "x y\nprocedure p(x, b)\n  x += b\nprocedure main\n  call p(x, y)";
    let ds = parse_checked(shadow_global).expect_err("param shadowing global refused");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::Shadow);
    assert!(
        ds[0]
            .message
            .contains("parameter `x` has the name of a declared variable")
    );

    expect(
        "scoped/param_swap_rot.rc",
        &[
            (
                "local t = (v << 3) ^ (v >> 5) do",
                "local u = (v << 3) ^ (v >> 5) do",
            ),
            ("u += ~t", "v += 1"),
            (
                "delocal t = (v << 3) ^ (v >> 5);",
                "delocal u = (v << 3) ^ (v >> 5);",
            ),
        ],
        &[want(
            Code::Shadow,
            At::Edit(0, 0, 9),
            "u",
            "local `u` has the name of a procedure parameter",
        )],
    );
}

#[test]
fn param_recursion_is_refused_only_through_array_parameters() {
    let scalar = "x\n\
                  procedure f(a)\n  call g(a)\n\
                  procedure g(b)\n  call f(b)\n\
                  procedure main\n  call f(x)";
    parse_checked(scalar).expect("mutual scalar param recursion takes homes");
    let mutual = "x\narray v[2]\n\
                  procedure f(array a[2])\n  call g(a)\n\
                  procedure g(array b[2])\n  call f(b)\n\
                  procedure main\n  call f(v)";
    let ds = parse_checked(mutual).expect_err("mutual array param recursion refused");
    assert!(ds.iter().all(|d| d.code == Code::ParamRecursion), "{ds:?}");
    assert!(
        ds.iter()
            .all(|d| d.message.contains("has a fixed length; declare it a slice")),
        "{ds:?}"
    );
    assert_eq!(ds.len(), 2);

    let ok = "k x\n\
              procedure inc(a)\n  a += 1\n\
              procedure count\n  if k == 0 then skip else k -= 1; call inc(x); call count fi k == 0\n\
              procedure main\n  call count";
    parse_checked(ok).expect("0-arg recursive proc calling non-recursive param helper");
}

#[test]
fn for_index_passed_to_written_param_is_refused_but_readonly_is_allowed() {
    let ok = "acc\n\
              procedure add_scaled(dst, idx)\n  dst += idx * 2\n\
              procedure main\n  for i = 0 to 3 do call add_scaled(acc, i) rof";
    parse_checked(ok).expect("read-only param accepts for index");

    let bad = "x\n\
               procedure inc(a)\n  a += 1\n\
               procedure wrap(b)\n  call inc(b)\n\
               procedure main\n  for i = 0 to 3 do call wrap(i) rof";
    let ds = parse_checked(bad).expect_err("written param refuses for index");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::IndexWrite);
    assert!(ds[0].message.contains("index of its `for` loop"));
}

#[test]
fn uncalled_param_proc_and_bad_call_arg_syntax_are_refused() {
    let uncalled = "x\n\
                    procedure bad(a, b)\n  a += a; b += missing\n\
                    procedure main\n  x += 1";
    let ds = parse_checked(uncalled).expect_err("uncalled param proc is checked");
    let codes: Vec<Code> = ds.iter().map(|d| d.code).collect();
    assert_eq!(codes, [Code::SelfUpdate, Code::Undeclared], "{ds:?}");

    rejects(
        "scoped/chacha_qr_proc.rc",
        "call qr(a0, b0, c0, d0);",
        "call qr(a0 + 1, b0, c0, d0);",
        Code::Syntax,
        At::Edit(0, 0, 14),
        "+",
        "found `+`",
    );
}

#[test]
fn duplicate_procedure_declaration_keeps_first_arity() {
    let matching_first = "x\n\
                          procedure p(u)\n  u += 1\n\
                          procedure p\n  x += 1\n\
                          procedure main\n  call p(x)";
    let ds = parse_checked(matching_first).expect_err("duplicate procedure refused");
    let codes: Vec<Code> = ds.iter().map(|d| d.code).collect();
    assert_eq!(codes, [Code::Duplicate], "{ds:?}");

    let matching_second = "x\n\
                           procedure p(u)\n  u += 1\n\
                           procedure p\n  x += 1\n\
                           procedure main\n  call p";
    let ds = parse_checked(matching_second).expect_err("duplicate + wrong arity refused");
    let codes: Vec<Code> = ds.iter().map(|d| d.code).collect();
    assert_eq!(codes, [Code::Duplicate, Code::WrongArity], "{ds:?}");
    assert!(
        ds[1].message.contains("takes 1 argument, found none"),
        "{ds:?}"
    );
}
