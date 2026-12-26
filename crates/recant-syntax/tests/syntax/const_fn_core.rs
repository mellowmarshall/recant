#![doc = "Compile-time function and comprehension core source checks."]

use crate::check_harness::check_ok;
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn check(decls: &str, body: &str) {
    let source = format!("edition \"2027\"\n{decls}\nx: u32\nfn main() {{ {body} }}");
    check_ok(&source);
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
