#![doc = "Borrow checks on surface Recant procedures."]

use recant_ast::diag::Code;

use recant_syntax::parse_checked;

fn refuses(src: &str, code: Code) {
    let errors = parse_checked(src).unwrap_err();
    assert!(errors.iter().any(|d| d.code == code), "{src}: {errors:#?}");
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
