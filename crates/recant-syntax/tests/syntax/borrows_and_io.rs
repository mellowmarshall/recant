#![doc = "Borrow checks and I/O horizon syntax, formatting, and source checks."]

use crate::check_harness::reject_code;
use recant_ast::diag::Code;
use recant_syntax::print::print;
use recant_syntax::{parse, parse_checked};

fn refuses(src: &str, code: Code) {
    reject_code(src, code);
}

#[test]
fn shared_borrow_checks_all_writes_and_forwarding() {
    for body in [
        "a += 1",
        "a -= 1",
        "a ^= 1",
        "a rotl= 1",
        "a rotr= 1",
        "a <=> b",
        "b <=> a",
        "park a",
        "parkz a",
        "wake a",
        "wakez a",
        "burn a",
        "in_exch a",
        "call write(a)",
        "uncall write(&mut a)",
    ] {
        refuses(
            &format!(
                "procedure write(u32 x) x += 1
                          procedure reader(&u32 a, u32 b) {body}
                          procedure main skip"
            ),
            Code::BorrowMutation,
        );
    }
    for (header, body) in [
        ("", "procedure reader(&u64 a) a += 1"),
        ("", "procedure reader(&i64 a) a ^= 1"),
        (
            "struct S { u32 a, array u8 data[2] }",
            "procedure reader(&struct S s) s.a += 1",
        ),
        (
            "struct S { u32 a, array u8 data[2] }",
            "procedure reader(&struct S s) s.data ^= b\"aa\"",
        ),
        (
            "enum E { Value(u32) }",
            "procedure reader(&enum E e) match e { E::Value(q) => { q += 1 } }",
        ),
        (
            "enum E { Value(u64) }",
            "procedure reader(&enum E e) match e { E::Value(q) => { q += 1 } }",
        ),
        ("", "procedure reader(&array u32 a[4], u32 b) b <=> a[0]"),
        ("", "procedure reader(array u32 a[4], &u32 b) b <=> a[0]"),
        ("", "procedure reader(array u32 a[4], &u32 b) b ^= a[0]"),
        ("", "procedure reader(&array u32 a[4]) a[0] += 1"),
    ] {
        refuses(
            &format!("{header}\n{body}\nprocedure main skip"),
            Code::BorrowMutation,
        );
    }
}

#[test]
fn borrow_modes_conflicts_and_legacy_alias_codes() {
    for (params, args, code) in [
        ("u32 a", "&g", Code::BorrowMutation),
        ("&u32 a", "&mut g", Code::BorrowMutation),
        ("&u32 a, u32 b", "&g, g", Code::BorrowConflict),
        ("&u32 a, &mut u32 b", "g, g", Code::BorrowConflict),
        ("u32 a, u32 b", "&mut g, g", Code::BorrowConflict),
        ("u32 a, u32 b", "g, g", Code::AliasedArgument),
        (
            "&struct S a, &mut u32 b",
            "&s, &mut s.x",
            Code::BorrowConflict,
        ),
        (
            "&u32 a, &mut struct S b",
            "&s.x, &mut s",
            Code::BorrowConflict,
        ),
        (
            "&array u32 a[2], &mut array u32 b[2]",
            "&v, &mut v",
            Code::BorrowConflict,
        ),
        ("&u64 a, &mut u64 b", "&w, &mut w", Code::BorrowConflict),
    ] {
        for op in ["call", "uncall"] {
            refuses(
                &format!(
                    "u32 g\nu64 w\nstruct S {{ u32 x }}\nstruct S s\narray u32 v[2]
                          procedure p({params}) skip
                          procedure main {op} p({args})"
                ),
                code,
            );
        }
    }
}

#[test]
fn nested_global_accesses_respect_their_modes() {
    for (param, effect) in [
        ("&u32", "g += 1"),
        ("&mut u32", "out += g"),
        ("&mut u32", "g += 1"),
    ] {
        refuses(
            &format!(
                "u32 g\nu32 out
                          procedure effect {effect}
                          procedure p({param} a) call effect
                          procedure main call p(g)"
            ),
            Code::BorrowConflict,
        );
    }
    parse_checked(
        "u32 g\nu32 out
                  procedure get(&u32 a, u32 b) b += a + g
                  procedure through(&u32 a, u32 b) call get(a, b)
                  procedure main call through(&g, &mut out)",
    )
    .unwrap();
}

#[test]
fn shared_reads_in_scopes_with_contextual_mut_and_secret() {
    parse_checked(
        "u32 mut\nu32 total\nsecret u32 key
        procedure f(&u32 x, &mut u32 y)
            local u32 tmp = x do
                with let u32 alias = x do y ^= tmp + alias end
            delocal tmp = x
        procedure secret_read(&secret u32 a, secret &u32 b) skip
        procedure main call f(&mut, &mut total); call secret_read(&key, &key)",
    )
    .unwrap();
}

#[test]
fn same_statement_alias_checks_cover_lanes_fields_addresses_and_payloads() {
    for source in [
        "x\nprocedure main x <=> m[x]",
        "x\nprocedure main x ^= m[x + 1]",
        "u64 x\nprocedure main x += x + 1",
        "i64 x\nprocedure main x ^= x",
        "array u64 cells[2]\nu64 x\nprocedure main x <=> cells[x == 0]",
        "array u64 cells[2]\nu64 x\nprocedure main x ^= cells[x == 0]",
        "struct S { u32 x }\nstruct S s\nprocedure main s.x += s.x * 2",
        "enum E { Value(u32) }\nenum E e\nprocedure main match e { E::Value(x) => { x += x } }",
    ] {
        refuses(source, Code::SelfUpdate);
    }
    refuses("u64 x\nprocedure main x <=> x", Code::SelfSwap);
    refuses("i64 x\nprocedure main x <=> x", Code::SelfSwap);
    refuses("array a[2]\nprocedure main a[0] += a[1]", Code::MemoryRead);
    refuses(
        "secret u32 k\nprocedure f(secret &secret u32 x) skip\nprocedure main call f(&k)",
        Code::Syntax,
    );
}

#[test]
fn io_horizons_parse_and_print_specialized_struct_fields() {
    let source = "struct Word { u32 value }\nstruct Word w\n\
                  procedure transfer(struct Word s)\n  in_exch s.value;\n  in_end s.value;\n  out_commit s.value\n\
                  procedure main\n  call transfer(w)\n";
    let program = parse(source).unwrap();
    let printed = print(&program);
    assert!(printed.contains("in_exch w__value"), "{printed}");
    assert!(printed.contains("in_end w__value"), "{printed}");
    assert!(printed.contains("out_commit w__value"), "{printed}");
    parse(&printed).unwrap();
    assert!(recant_ast::lower::lower(&program).is_err());
}

#[test]
fn io_horizons_check_secrecy_types_and_reversible_setups() {
    for (source, code) in [
        (
            "secret x\nprocedure main\n out_commit x\n",
            Code::SecretFlow,
        ),
        (
            "struct S { secret u32 x }\nstruct S s\nprocedure main\n out_commit s.x\n",
            Code::SecretFlow,
        ),
        ("u8 x\nprocedure main\n in_exch x\n", Code::TypeMismatch),
        ("u64 x\nprocedure main\n in_end x\n", Code::TypeMismatch),
        ("procedure main\n in_end missing\n", Code::Undeclared),
        (
            "x\nprocedure main\n with in_end x do skip end\n",
            Code::WithUncompute,
        ),
        ("procedure main\n in_exch missing\n", Code::Undeclared),
        ("procedure main\n out_commit missing\n", Code::Undeclared),
        (
            "x\nprocedure main\n with in_exch x do skip end\n",
            Code::WithUncompute,
        ),
        (
            "x\nprocedure main\n with out_commit x do skip end\n",
            Code::WithUncompute,
        ),
        (
            "x\nprocedure publish\n out_commit x\nprocedure main\n with call publish do skip end\n",
            Code::WithUncompute,
        ),
    ] {
        let errors = parse(source)
            .and_then(|p| recant_ast::check::check(&p).map(|_| ()))
            .expect_err(source);
        assert!(errors.iter().any(|d| d.code == code), "{source} {errors:?}");
    }
    parse("secret x\ny\nprocedure main\n y ^= declassify(x);\n out_commit y\n").unwrap();
    parse("procedure main\n for i = 0 to 1 do out_commit i rof\n").unwrap();
    parse("bool b\nu8 c\nprocedure main\n in_end b;\n in_end c\n").unwrap();
}
