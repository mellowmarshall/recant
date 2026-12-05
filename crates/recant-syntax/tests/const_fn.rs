#![doc = "Compile-time function and comprehension source checks."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn check(decls: &str, body: &str) {
    let source = format!("edition \"2027\"\n{decls}\nx: u32\nfn main() {{ {body} }}");
    parse_checked(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
}

#[test]
fn const_fn_fold_and_tables() {
    check(
        "const A = inc(7)\nconst fn inc(a: u32) -> u32 { a + 1 }\nconst T: [u32; 4] = [inc(i) for i in 0..4]",
        "x ^= inc(2); x ^= T[2]",
    );
    check(
        "const fn fib(n: u32) -> u32 { if n < 2 { return n }; fib(n - 1) + fib(n - 2) }\nconst A = fib(8)",
        "x ^= A",
    );
    check(
        "const fn f(n: u32) -> u32 { let mut x: u32 = 0; for i in 0..n { x += i }; x }\nconst A = f(8)",
        "x ^= A",
    );
    check(
        "const T: [[u32; 4]; 4] = [[r * 4 + c for c in 0..4] for r in 0..4]",
        "x ^= T[2][3]",
    );
}

#[test]
fn const_fn_errors() {
    for source in [
        "const fn f(n: u32) -> u32 { n = 3; n }\nconst A = f(1)",
        "const fn f(n: u32) -> u32 { if n == 0 { return 0 } }\nconst A = f(1)",
        "const fn f(n: u32) -> u32 { f(n) }\nconst A = f(1)",
        "const fn f(n: u32) -> u32 { n / 0 }\nconst A = f(1)",
        "const fn f(n: u32) -> u32 { n << 32 }\nconst A = f(1)",
        "const fn f(n: u32) -> u32 { A }\nconst A = f(1)",
        "const T: [u32; 1] = [i for i in 0..1000000000]",
        "const T: [u32; 1] = [i for i in 0..0]",
    ] {
        let source = format!("edition \"2027\"\n{source}\nfn main() {{}}");
        let errors = parse_checked(&source).unwrap_err();
        assert!(
            errors.iter().any(|d| d.code == Code::InvalidConst),
            "{source}\n{errors:?}"
        );
    }
}

#[test]
fn const_fn_all_constant_contexts() {
    check(
        "const fn pow2(n: u32) -> u32 { 1 << n }\na: [u32; pow2(2)]",
        "x += pow2(3); if x == pow2(3) {} fi x == pow2(3)",
    );
    check(
        "const fn id(n: u32) -> u32 { n }",
        "match x { id(0) => {}, id(1)..=id(3) => {}, _ => {} }",
    );
    let source = "edition \"2027\"\nconst fn pow2(n: u32) -> u32 { 1 << n }\nx: u32\nfn step<const N: u32>(a: &mut u32) { a += N }\nfn main() { cant step::<pow2(3)>(&mut x) }";
    parse_checked(source).unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn const_fn_scalar_types_and_ranges() {
    for (ty, arg) in [
        ("u8", "255"),
        ("i8", "-128"),
        ("u16", "65535"),
        ("i16", "-32768"),
        ("u32", "4294967295"),
        ("i32", "i32::MIN"),
        ("u64", "u64::MAX"),
        ("i64", "i64::MIN"),
        ("bool", "true"),
        ("word", "8"),
    ] {
        check(
            &format!("type T = {ty}\nconst fn f(x: T,) -> T {{ x }}\nconst A: T = f({arg})"),
            "",
        );
    }
    check(
        "const fn f() -> u32 { let mut n: u32 = 0; for i in 0..=u8::MAX { n += 1 }; for j in 3..1 { n += 100 }; n }\nconst A = f()",
        "x += A",
    );
    check(
        "const T: [[[u32; 2]; 2]; 2] = [[[r * 4 + c * 2 + d for d in 0..2] for c in 0..2] for r in 0..2]",
        "x ^= T[1][1][1]",
    );
}

#[test]
fn const_fn_imports() {
    let read = |path: &std::path::Path| -> std::io::Result<String> {
        if path.file_name().unwrap() == "math.rc" {
            Ok("edition \"2027\"\nconst B = 9\nconst fn add(x: u32) -> u32 { x + B }\nconst fn twice(x: u32) -> u32 { add(add(x)) }\n".into())
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    };
    for alias in ["", " as math"] {
        let prefix = if alias.is_empty() { "" } else { "math::" };
        let source = format!(
            "edition \"2027\"\nimport \"math.rc\"{alias}\nconst A = {prefix}twice(3)\nx: u32\nfn main() {{ x += A; x ^= {prefix}add(1) }}"
        );
        recant_syntax::contracts::parse_file_with(std::path::Path::new("main.rc"), &source, &read)
            .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    }
}

fn folded(decls: &str, expression: &str, ty: &str, expected: &str) {
    let source =
        format!("edition \"2027\"\n{decls}\nout: {ty}\nfn main() {{ out ^= {expression} }}");
    let literal = format!(
        "edition \"2027\"\nconst V: {ty} = {expected}\nout: {ty}\nfn main() {{ out ^= V }}"
    );
    assert_eq!(
        parse_checked(&source)
            .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
            .unspanned(),
        parse_checked(&literal).unwrap().unspanned()
    );
}

#[test]
fn const_fn_exact_values_and_zero_runtime_code() {
    folded(
        "const fn sum(n: u32) -> u32 { let mut a: u32 = 0; for i in 0..=n { if i == 3 { return a }; a += i }; 99 }",
        "sum(8)",
        "u32",
        "3",
    );
    folded(
        "const fn f() -> u32 { let mut n: u32 = 0; for i in 0..=u8::MAX { n += 1 }; n }",
        "f()",
        "u32",
        "256",
    );
    folded(
        "const fn f(n: u32) -> u32 { if n == 0 { return 9 } else if n == 1 { return 7 } else { return 3 } }",
        "f(1)",
        "u32",
        "7",
    );
    folded(
        "const fn even(n: u32) -> bool { if n == 0 { return true }; odd(n - 1) }\nconst fn odd(n: u32) -> bool { if n == 0 { return false }; even(n - 1) }",
        "even(12)",
        "bool",
        "true",
    );
    folded(
        "const fn f(n: i64) -> i64 { (n /$ 3) + (n %$ 3) }",
        "f(-20)",
        "i64",
        "-8",
    );
    folded(
        "const fn f(n: u64) -> u64 { n + 1 }",
        "f(u64::MAX)",
        "u64",
        "0",
    );
    folded(
        "const fn f(n: u32) -> u8 { n as u8 }",
        "f(511)",
        "u8",
        "255",
    );
    folded(
        "const T: [[u32; 2]; 2] = [[c for c in r..r + 2] for r in 0..2]\nconst fn f() -> u32 { T[1][1] }",
        "f()",
        "u32",
        "2",
    );
    folded(
        "const fn f() -> u32 { let mut n: u32 = 4; n ^= 3; n -= 2; n = n * 2; n }",
        "f()",
        "u32",
        "10",
    );
    folded(
        "const fn f() -> u32 { len(T) + T[1][1] }\nconst T: [[u32; 2]; 2] = [[i + j for j in 0..2] for i in 0..2]",
        "f()",
        "u32",
        "4",
    );
}

fn invalid_const(decls: &str, body: &str) {
    let source = format!("edition \"2027\"\n{decls}\nx: u32\nfn main() {{ {body} }}");
    let errors = parse_checked(&source).unwrap_err();
    assert!(
        errors.iter().any(|e| e.code == Code::InvalidConst),
        "{source}\n{errors:?}"
    );
}

#[test]
fn const_fn_invalid_scalar_operations() {
    for (ty, expr) in [
        ("u32", "1 / 0"),
        ("u32", "1 % 0"),
        ("i32", "i32::MIN /$ -1"),
        ("i32", "i32::MIN %$ -1"),
        ("i64", "i64::MIN /$ -1"),
        ("i64", "i64::MIN %$ -1"),
        ("i8", "i8::MIN /$ -1"),
        ("u32", "1 << -1"),
        ("u64", "1 << 64"),
        ("u8", "1 << 8"),
    ] {
        let arg = if ty.starts_with('i') {
            format!("{ty}::MIN")
        } else {
            "1".into()
        };
        let expr = if expr.starts_with("1 <<") {
            expr.replacen('1', "n", 1)
        } else {
            expr.into()
        };
        invalid_const(
            &format!("const fn f(n: {ty}) -> {ty} {{ {expr} }}\nconst A = f({arg})"),
            "",
        );
    }
    for source in [
        "const fn f(n: u8) -> u8 { n }\nconst A = f(256)",
        "const fn f(n: u8) -> u8 { n }\nconst N: u16 = 1\nconst A = f(N)",
        "const fn f(n: u32) -> bool { n }\nconst A = f(1)",
        "const fn f(n: u32) -> u32 { if n { return 1 }; 2 }\nconst A = f(1)",
        "const fn f(n: u32) -> u32 { n }\nconst A = f()",
        "const fn f(n: u32) -> u32 { n }\nconst A = f(1, 2)",
        "const fn f() -> u32 { let n: u32 = 1; n += 1; n }",
        "const fn f(n: u32) -> u32 { n ^= 1; n }",
        "const fn f() -> u32 { runtime() }",
        "const fn f() -> u32 { T[2] }\nconst T: [u32; 2] = [1, 2]\nconst A = f()",
        "const fn f() -> u32 { T[0][2] }\nconst T: [[u32; 2]; 1] = [[1, 2]]\nconst A = f()",
        "const fn f() -> u32 { old(x) }",
    ] {
        invalid_const(source, "");
    }
    invalid_const("const fn f(n: u32) -> u32 { n }", "x += f(x)");
}

#[test]
fn const_fn_names_gates_and_runtime_forms() {
    for source in [
        "const fn f(n: u32, n: u32) -> u32 { n }",
        "const fn f(n: u32) -> u32 { let n = 1; n }",
        "const fn f(n: u32) -> u32 { for n in 0..3 {}; n }",
        "const fn f() -> u32 { for n in 0..3 { for n in 0..2 {} }; 1 }",
        "const fn f(a: u32, b: u32, c: u32, d: u32, e: u32, f: u32, g: u32, h: u32, i: u32) -> u32 { 1 }",
        "const T: [[u32; 2]; 2] = [[i for i in 0..2] for i in 0..2]",
    ] {
        invalid_const(source, "");
    }
    for other in [
        "const fn f() -> u32 { 2 }",
        "const f = 1",
        "type f = u32",
        "struct f { x: u32 }",
        "enum f { A }",
    ] {
        let source =
            format!("edition \"2027\"\nconst fn f() -> u32 {{ 1 }}\n{other}\nfn main() {{}}");
        assert!(parse_checked(&source).is_err(), "{source}");
    }
    for source in [
        "const fn f() -> u32 { 1 }\nprocedure main skip",
        "edition \"2027\"\nconst fn m() -> u32 { 1 }\nfn main() {}",
        "edition \"2027\"\nconst fn f(m: u32) -> u32 { m }\nfn main() {}",
        "const T: [u32; 2] = [i for i in 0..2]\nprocedure main skip",
        "edition \"2027\"\nx: u32\nfn main() { x ^= [i for i in 0..2] }",
        "edition \"2027\"\nconst fn f() -> u32 { 1 }\nfn f() {}\nfn main() {}",
        "edition \"2027\"\nconst fn f() -> u32 { 1 }\nfn main() { cant f() }",
        "edition \"2027\"\nconst fn f() -> u32 { 1 }\nfn main() { recant f() }",
    ] {
        assert!(parse_checked(source).is_err(), "{source}");
    }
}

#[test]
fn const_fn_budgets_and_array_limits() {
    let recursive = "const fn f(n: u32) -> u32 { if n == 0 { return 7 }; f(n - 1) }";
    folded(recursive, "f(63)", "u32", "7");
    invalid_const(recursive, "x ^= f(64)");
    let looping = "const fn f(n: u32) -> u32 { for i in 0..n {}; 1 }";
    folded(looping, "f(99997)", "u32", "1");
    invalid_const(looping, "x ^= f(99998)");
    invalid_const(looping, "x ^= f(50000) + f(50000)");
    invalid_const(
        "const fn f() -> u32 { for i in 0..=u64::MAX {}; 0 }",
        "x ^= f()",
    );
    folded(
        "const T: [u32; 1024] = [i for i in 0..1024]\nconst fn f() -> u32 { T[1023] }",
        "f()",
        "u32",
        "1023",
    );
    for source in [
        "const T: [u32; 1025] = [i for i in 0..1025]",
        "const T: [[u32; 33]; 32] = [[j for j in 0..33] for i in 0..32]",
        "const T: [u32; 1] = [i for i in 0..=u64::MAX]",
        "const T: [u32; 1] = [i for i in 4..3]",
        "const T: [u32; 2] = [i for i in 0..3]",
    ] {
        invalid_const(source, "");
    }
}

#[test]
fn const_fn_import_visibility_and_collisions() {
    let read = |path: &std::path::Path| -> std::io::Result<String> {
        match path.file_name().unwrap().to_str().unwrap() {
            "left.rc" => Ok("edition \"2027\"\nconst fn f() -> u32 { 1 }\n".into()),
            "right.rc" => Ok("edition \"2027\"\nconst fn f() -> u32 { 2 }\n".into()),
            "closed.rc" => Ok("edition \"2027\"\nconst fn closed() -> u32 { SECRET }\n".into()),
            "shadow.rc" => Ok("edition \"2027\"\nconst A = 7\nconst fn shadow() -> u32 { let x = A; let A = 2; x + A }\n".into()),
            _ => Err(std::io::ErrorKind::NotFound.into()),
        }
    };
    let path = std::path::Path::new("main.rc");
    let source = "edition \"2027\"\nimport \"left.rc\"\nimport \"right.rc\"\nfn main() {}";
    assert!(recant_syntax::contracts::parse_file_with(path, source, &read).is_err());
    let source = "edition \"2027\"\nimport \"closed.rc\"\nconst SECRET = 9\nconst A = closed()\nfn main() {}";
    assert!(recant_syntax::contracts::parse_file_with(path, source, &read).is_err());
    let source =
        "edition \"2027\"\nimport \"shadow.rc\" as lib\nx: u32\nfn main() { x += lib::shadow() }";
    recant_syntax::contracts::parse_file_with(path, source, &read)
        .unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn const_fn_depth_and_forward_array_dependencies() {
    folded(
        "const fn f(a: u32, b: u32, c: u32, d: u32, e: u32, f: u32, g: u32, h: u32,) -> u32 { a + h }",
        "f(1,2,3,4,5,6,7,8)",
        "u32",
        "9",
    );
    folded(
        "const A = f()\nconst fn f() -> u32 { T[1] }\nconst T: [u32; 2] = [3, 9]",
        "A",
        "u32",
        "9",
    );
    invalid_const(
        "const T: [u32; 2] = [f(i) for i in 0..2]\nconst fn f(n: u32) -> u32 { T[n] }",
        "",
    );
    let nested = format!(
        "edition \"2027\"\nconst fn f(n: u32) -> u32 {{ n }}\nconst A = {}1{}\nfn main() {{}}",
        "f(".repeat(1001),
        ")".repeat(1001)
    );
    assert!(parse_checked(&nested).is_err());
}

#[test]
fn const_fn_casts_and_existing_constants_keep_their_semantics() {
    folded(
        "const fn f(n: i64) -> i64 { n }",
        "f(-20 /$ 3)",
        "i64",
        "-6",
    );
    folded(
        "const fn f(n: i64) -> i64 { n }",
        "f(-4294967296 /$ 2)",
        "i64",
        "-2147483648",
    );
    invalid_const(
        "const fn f() -> i64 { -9223372036854775808 /$ -1 }\nconst A = f()",
        "",
    );
    invalid_const(
        "const fn f() -> i64 { -9223372036854775808 %$ -1 }\nconst A = f()",
        "",
    );
    folded(
        "const fn f(n: i64) -> i64 { n }",
        "f(2147483648)",
        "i64",
        "2147483648",
    );
    folded(
        "const fn f(n: i64) -> i64 { n }",
        "f(-2147483649)",
        "i64",
        "-2147483649",
    );
    folded("const fn f() -> i32 { -1 + 2 }", "f()", "i32", "1");
    folded(
        "const fn f() -> bool { i8::MIN == (-128 as i8) }",
        "f()",
        "bool",
        "true",
    );
    invalid_const(
        "const fn f(n: i64) -> i64 { n }\nconst A = f(18446744073709551615)",
        "",
    );
    folded(
        "const fn f() -> i32 { let mut s: i32 = 0; for i in -2..=0 { s += i }; s }",
        "f()",
        "i32",
        "-3",
    );
    folded(
        "const fn f() -> u64 { -1 as u64 }",
        "f()",
        "u64",
        "u64::MAX",
    );
    folded(
        "const fn f() -> u64 { (1 << 40) as u64 }",
        "f()",
        "u64",
        "1099511627776",
    );
    folded(
        "const fn f() -> u64 { 4294967295 as u64 }",
        "f()",
        "u64",
        "4294967295",
    );
    folded(
        "const fn f() -> u32 { 1 }\nconst A: u32 = 1 < 2",
        "A",
        "u32",
        "1",
    );
    folded("const fn f(true: u32) -> u32 { true }", "f(9)", "u32", "9");
}

#[test]
fn const_fn_declaration_static_checks() {
    for (decls, body) in [
        (
            "const fn f(n: u32) -> u32 { if n == 0 { return 1 }; x }",
            "x ^= f(0)",
        ),
        ("const fn f() -> u32 { true }", ""),
        (
            "const fn f(n: u32) -> u32 { if n == 0 { return 1 } }",
            "x ^= f(0)",
        ),
        (
            "const fn f(n: u32) -> u32 { if n == 0 { return 1 } else if n == 1 { return 2 } }",
            "x ^= f(0)",
        ),
        (
            "const fn f(n: u32) -> u32 { for i in 0..n { return i } }",
            "x ^= f(1)",
        ),
        ("const fn f() -> u32 {}", ""),
        ("const fn f() -> u32 { return 1; x }", "x ^= f()"),
        (
            "const fn f(n: u32) -> u32 { if n == 0 { return 1 }; return true }",
            "x ^= f(0)",
        ),
        (
            "const fn f(n: u32) -> u32 { if n == 0 { return 1 }; let a: u8 = n; 1 }",
            "x ^= f(0)",
        ),
        (
            "const fn f(n: u32) -> u32 { if n == 0 { return 1 }; let mut a: u32 = 0; a = true; a }",
            "x ^= f(0)",
        ),
        (
            "const fn g(v: u8) -> u32 { 1 }\nconst fn f(n: u32) -> u32 { if n == 0 { return 1 }; g(n) }",
            "x ^= f(0)",
        ),
        (
            "const fn f(n: u32) -> u32 { if n == 0 { return 1 }; if n { return 2 }; 3 }",
            "x ^= f(0)",
        ),
        (
            "const fn f(n: u32) -> u32 { if n == 0 { return 1 }; for i in x..4 {}; 1 }",
            "x ^= f(0)",
        ),
        (
            "const fn f(n: u32) -> u32 { let mut a = 0; if n != 0 { a = true }; a }",
            "x ^= f(0)",
        ),
        (
            "const fn f(n: u32, b: u8, c: u16) -> u32 { let mut a = 0; if n != 0 { a = b } else { a = c }; 1 }",
            "x ^= f(0, 1, 2)",
        ),
        ("const T: [u32; 2] = [1, 2]\nconst fn f() -> u32 { T }", ""),
        (
            "const T: [u32; 2] = [1, 2]\nconst fn f() -> u32 { T[0][0] }",
            "",
        ),
        ("const fn f() -> u32 { missing_const }", ""),
    ] {
        invalid_const(decls, body);
    }

    folded(
        "enum Color { Zero, One, Two }\nconst fn pick(n: u32) -> u32 { if n == 0 { return Color::Zero } else { return Color::Two } }",
        "pick(1)",
        "u32",
        "2",
    );

    let read = |path: &std::path::Path| -> std::io::Result<String> {
        if path.file_name().unwrap() == "typed.rc" {
            Ok(
                "edition \"2027\"\ntype Byte = u8\nconst fn bump(b: Byte) -> Byte { b + 1 }\n"
                    .into(),
            )
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    };
    let source =
        "edition \"2027\"\nimport \"typed.rc\" as lib\nx: u8\nfn main() { x += lib::bump(4) }";
    recant_syntax::contracts::parse_file_with(std::path::Path::new("main.rc"), source, &read)
        .unwrap_or_else(|e| panic!("{e:?}"));
}
