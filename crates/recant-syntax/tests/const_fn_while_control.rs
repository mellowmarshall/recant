#![doc = "Compile-time while and loop control through Recant source."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn folded(decls: &str, value: &str, expected: u32) {
    let source = format!("edition \"2027\"\n{decls}\nout: u32\nfn main() {{ out += {value} }}");
    let literal = format!("edition \"2027\"\nout: u32\nfn main() {{ out += {expected} }}");
    assert_eq!(
        parse_checked(&source)
            .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
            .unspanned(),
        parse_checked(&literal).unwrap().unspanned()
    );
}

fn rejected(body: &str, message: &str) {
    for call in ["", "const N = f()"] {
        let source =
            format!("edition \"2027\"\nconst fn f() -> u32 {{ {body} }}\n{call}\nfn main() {{}}");
        let errors = parse_checked(&source).expect_err(&source);
        assert!(
            errors
                .iter()
                .any(|e| e.code == Code::InvalidConst && e.message.contains(message)),
            "{source}\n{errors:?}"
        );
    }
}

#[test]
fn while_values_scopes_and_zero_iterations() {
    folded(
        "const fn f() -> u32 { let mut n: u32 = 0; while n < 4 { let next = n + 1; n = next }; while false { n = 99 }; n }",
        "f()",
        4,
    );
    folded(
        "const K: u32 = 99\nconst fn f() -> u32 { let mut n: u32 = 0; while n < 3 { let K = n + 1; n = K; continue }; let K = 4; n + K }",
        "f()",
        7,
    );
    folded(
        "const fn f() -> u32 { let mut n: u32 = 0; while true { let v = 7; n = v; break }; let v = 2; n + v }",
        "f()",
        9,
    );
    folded(
        "const fn f() -> u32 { let mut a: [u32; 2] = [0; 2]; while a[0] < 3 { a[0] += 1; a[1] += a[0] }; a[1] }",
        "f()",
        6,
    );
}

#[test]
fn nested_control_in_both_loop_kinds() {
    for outer in ["for i in 0..3", "while n < 3"] {
        for inner in ["for j in 0..4", "while true"] {
            let decl = format!(
                "const fn f() -> u32 {{ let mut n: u32 = 0; let mut total: u32 = 0; {outer} {{ n += 1; let mut k: u32 = 0; {inner} {{ k += 1; if k == 1 {{ continue }}; if k == 3 {{ break }}; total += n }}; total += 10 }}; total }}"
            );
            folded(&decl, "f()", 36);
        }
    }
    folded(
        "const fn f() -> u32 { let mut n: u32 = 0; while n < 8 { n += 1; match n { 1 | 2 => { continue }, 4 => { break }, _ => {} } }; n }",
        "f()",
        4,
    );
    folded(
        "const fn f() -> u32 { let mut n: u32 = 0; for i in (0..8).step_by(2).rev() { match i { 6 => { continue }, 2 => { break }, _ => { n += i } } }; n }",
        "f()",
        4,
    );
}

#[test]
fn return_escapes_nested_loops_and_match() {
    for outer in ["for i in 0..2", "while true"] {
        for inner in ["for j in 0..2", "while true"] {
            folded(
                &format!(
                    "const fn f() -> u32 {{ {outer} {{ {inner} {{ match 0 {{ _ => {{ return 7 }} }} }} }}; 99 }}"
                ),
                "f()",
                7,
            );
        }
    }
}

#[test]
fn invalid_control_in_live_unused_and_untaken_contexts() {
    for control in ["break", "continue"] {
        for body in [
            format!("{control}; 0"),
            format!("if false {{ {control} }}; 0"),
            format!("match 0 {{ 1 => {{ {control} }}, _ => {{}} }}; 0"),
            format!("return 0; {control}"),
            format!("while false {{}}; {control}; 0"),
        ] {
            rejected(&body, "enclosing loop");
        }
        for loop_head in ["for i in 0..1", "while true"] {
            rejected(
                &format!("{loop_head} {{ {control}; let a: u32 = true }}; 0"),
                "mismatch",
            );
        }
    }
}

#[test]
fn static_conditions_returns_mutability_and_scope() {
    for wrapper in [
        "BODY; 0",
        "if false { BODY }; 0",
        "match 0 { 1 => { BODY }, _ => {} }; 0",
    ] {
        for (body, message) in [
            ("let a: u32 = 1; while a {}", "condition"),
            ("while [1, 2] {}", "condition"),
            ("let a = 0; while false { a += 1 }", "mutable"),
            (
                "let mut a = 0; while false { a = 1 as u8 }; a = 1 as u16",
                "mismatch",
            ),
            ("while false { let a = 0 }; let b = a", "not a constant"),
            ("let a = 0; while false { let a = 1 }", "shadowed"),
        ] {
            rejected(&wrapper.replace("BODY", body), message);
        }
    }
    for body in [
        "while true { return 1 }",
        "while false { return 1 }",
        "while true { break }",
        "while true { continue }",
    ] {
        rejected(body, "without returning");
    }
    rejected("return 0; while true { let a: u32 = true }", "mismatch");
    folded(
        "const fn f() -> u32 { let a = [3, 7]; let mut i: u32 = 0; while a[i] != 7 { i += 1 }; i }",
        "f()",
        1,
    );
}

#[test]
fn infinite_loops_hit_the_step_limit() {
    for body in [
        "",
        "continue",
        "for i in 0..1 { break }",
        "match 0 { _ => { continue } }",
    ] {
        let source = format!(
            "edition \"2027\"\nconst fn f() -> u32 {{ while true {{ {body} }}; 0 }}\nconst N = f()\nfn main() {{}}"
        );
        let errors = parse_checked(&source).expect_err(&source);
        assert!(
            errors
                .iter()
                .any(|e| e.code == Code::InvalidConst
                    && e.message.contains("MAX_CONST_STEPS (100000)")),
            "{errors:?}"
        );
    }
}

#[test]
fn contextual_identifiers_and_statement_only_controls() {
    let names = [
        "while",
        "break",
        "continue",
        "while_x",
        "breaker",
        "continued",
    ];
    for name in names {
        for source in [
            format!("{name}\nprocedure main\n{name} += 1"),
            format!("edition \"2027\"\n{name}: u32\nfn main() {{ {name} += 1 }}"),
        ] {
            parse_checked(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
        }
        folded(
            &format!(
                "const fn f({name}: u32) -> u32 {{ let mut n = {name}; while n < 2 {{ n += 1 }}; return {name} + n }}"
            ),
            "f(1)",
            3,
        );
    }
    for body in [
        "while true {}",
        "break",
        "continue",
        "out += while true {}",
        "out += break",
        "out += continue",
    ] {
        let source = format!("edition \"2027\"\nout: u32\nfn main() {{ {body} }}");
        assert!(parse_checked(&source).is_err(), "{source}");
    }
    for expr in ["while true {}", "break", "continue"] {
        let source = format!(
            "edition \"2027\"\nconst fn f() -> u32 {{ let a = {expr}; 0 }}\nfn main() {{}}"
        );
        assert!(parse_checked(&source).is_err(), "{source}");
    }
}

#[test]
fn imported_while_function_and_showcase() {
    let read = |_: &std::path::Path| -> std::io::Result<String> {
        Ok("edition \"2027\"\nconst fn f(n: u32) -> u32 { let mut x = n; while x < 5 { x += 1; if x == 4 { break }; continue }; x }".into())
    };
    let source =
        "edition \"2027\"\nimport \"loops.rc\" as lib\nout: u32\nfn main() { out += lib::f(1) }";
    let parsed =
        recant_syntax::contracts::parse_file_with(std::path::Path::new("main.rc"), source, &read)
            .unwrap();
    assert_eq!(
        parsed.program.unspanned(),
        parse_checked("edition \"2027\"\nout: u32\nfn main() { out += 4 }")
            .unwrap()
            .unspanned()
    );
    let showcase = include_str!("../../../spec/lang/ed2027/const_fn_while_control.rc");
    parse_checked(showcase).unwrap_or_else(|e| panic!("{e:?}"));
}
