#![doc = "Const function destructuring source checks."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn source(body: &str, tail: &str) -> String {
    format!(
        "edition \"2027\"\nstruct Point {{ x: u32, y: u32 }}\nstruct Other {{ x: u32, y: u32 }}\nstruct Data {{ point: Point, pair: (u32, u32), arr: [u32; 2] }}\ntype P = Point\nconst fn divmod(n: u32, d: u32) -> (u32, u32) {{ (n / d, n % d) }}\nconst fn f(p: Point) -> u32 {{ {body} }}\n{tail}\nfn main() {{}}"
    )
}

#[test]
fn tuples_structs_annotations_mutability_and_value_copies() {
    for body in [
        "let (mut q, r): (u32, u32) = divmod(17, 5); q += 1; assert q == 4; assert r == 2; 1",
        "let _ = p; let (_, (_, b,)) = (9, (2, 3)); assert b == 3; 1",
        "let Point { x, mut y } = p; y += 1; assert x == 1; assert y == 3; 1",
        "let P { x: a, y: mut b, } : P = p; b += 2; assert a == 1; assert b == 4; 1",
        "let Point { x, .. } = p; let Point { .., } = p; let Point { y: _, .. } = p; assert x == 1; 1",
        "let d = Data { point: p, pair: (3, 4), arr: [5, 6] }; let Data { point: Point { x: a, .. }, pair: (mut b, _), arr: mut copied } = d; b += 1; copied[0] = 99; assert d.arr[0] == 5; assert copied[0] == 99; assert a + b == 5; 1",
        "let (mut copied, _) = (p, 0); copied.x = 99; assert p.x == 1; assert copied.x == 99; 1",
        "let mut total = 0; for i in 0..2 { let (a, b) = (i, i + 1); total += a + b }; while total < 5 { let Point { x, .. } = p; total += x }; if true { let (_, y) = (0, 3); total += y }; match 0 { 0 => { let Point { x: n, .. } = p; total += n }, _ => { let _ = p } }; assert total == 9; 1",
    ] {
        let source = source(
            body,
            "const RESULT = f(Point { x: 1, y: 2 })\nconst assert RESULT == 1",
        );
        parse_checked(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    }
}

#[test]
fn invalid_patterns_in_live_unused_and_untaken_contexts() {
    for (body, diagnostic) in [
        ("let mut _ = p", "wildcard"),
        ("let (a, b, c) = (1, 2)", "arity"),
        ("let (a, b) = 1", "destructuring"),
        ("let (a, b) = [1, 2]", "tuple"),
        ("let (a, b) = p", "tuple"),
        ("let Other { x, y } = p", "type mismatch"),
        ("let Point { z, .. } = p", "unknown"),
        ("let Point { x: a, x: b, .. } = p", "duplicate"),
        ("let Point { x } = p", "missing"),
        ("let Point { .. } = 1", "destructuring"),
        ("let (a, a) = (1, 2)", "duplicate"),
        ("let Point { x: a, y: a } = p", "duplicate"),
        ("let (p, _) = (1, 2)", "shadowed"),
        ("let a = 1; if true { let (a, b) = (1, 2) }", "shadowed"),
        ("let (a, _) = (1, 2); a += 1", "mutable"),
        ("let Point { x, .. } = p; x = 9", "mutable"),
        ("let (a, b): (bool, u32) = divmod(17, 5)", "type mismatch"),
        ("let Point { x: mut _, .. } = p", "wildcard"),
        (
            "let Data { point: Other { .. }, .. } = Data { point: p, pair: (1, 2), arr: [3, 4] }",
            "type mismatch",
        ),
    ] {
        for context in 0..4 {
            let body = match context {
                2 => format!("if false {{ {body} }}; 1"),
                3 => format!("match 0 {{ 1 => {{ {body} }}, _ => {{}} }}; 1"),
                _ => format!("{body}; 1"),
            };
            let source = source(
                &body,
                if context == 1 {
                    ""
                } else {
                    "const RESULT = f(Point { x: 1, y: 2 })"
                },
            );
            let errors = parse_checked(&source)
                .err()
                .unwrap_or_else(|| panic!("accepted: {source}"));
            assert!(
                errors
                    .iter()
                    .any(|e| e.code == Code::InvalidConst && e.message.contains(diagnostic)),
                "context {context}: {source}\n{errors:?}"
            );
        }
    }
}

#[test]
fn imported_patterns_aliases_and_imported_function_scopes() {
    let source = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst fn f() -> u32 { let lib::Alias { x: a, y: b } = lib::Point { x: 3, y: 4 }; a + b }\nconst RESULT = f() + lib::read()\nconst assert RESULT == 10\nfn main() {}";
    let library = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\ntype Alias = Point\nconst x = 99\nconst fn read() -> u32 { let Alias { x, y } = Point { x: 1, y: 2 }; x + y }";
    recant_syntax::contracts::parse_file_with(std::path::Path::new("main.rc"), source, &|_| {
        Ok(library.into())
    })
    .unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn destructuring_evaluates_rhs_once_and_discard_still_executes() {
    let source = "edition \"2027\"\nconst fn pair() -> (u32, u32) { let mut n = 0; for i in 0..30000 { n += 1 }; (n, n) }\nconst fn f() -> u32 { let (a, b) = pair(); a + b }\nconst RESULT = f()\nconst assert RESULT == 60000\nfn main() {}";
    parse_checked(source).unwrap();
    let source = "edition \"2027\"\nconst fn fail() -> u32 { assert false; 1 }\nconst fn f() -> u32 { let _ = fail(); 1 }\nconst RESULT = f()\nfn main() {}";
    assert!(
        parse_checked(source)
            .unwrap_err()
            .iter()
            .any(|e| e.message.contains("const fn assert failed"))
    );
}
