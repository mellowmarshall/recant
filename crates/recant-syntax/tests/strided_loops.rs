#![doc = "Strided loop source validation."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn check(decls: &str, body: &str) {
    let source = format!("edition \"2027\"\nx: u32\nn: u32\n{decls}\nfn main() {{ {body} }}");
    parse_checked(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
}

fn refuse(decls: &str, body: &str, code: Code) {
    let source = format!("edition \"2027\"\nx: u32\nn: u32\n{decls}\nfn main() {{ {body} }}");
    let errors = parse_checked(&source).expect_err(&source);
    assert!(
        errors.iter().any(|e| e.code == code),
        "{source}: {errors:?}"
    );
}

#[test]
fn strided_loop_forms() {
    for stride in ["1", "2", "3", "5", "u32::MAX", "K", "step()"] {
        for bounds in ["0..11", "0..=12", "0..n", "n..=x", "5..3", "0..0"] {
            for modifiers in [
                format!(".step_by({stride})"),
                format!(".step_by({stride}).rev()"),
                format!(".rev().step_by({stride})"),
            ] {
                check(
                    "const K = 3\nconst fn step() -> u32 { 3 }",
                    &format!("for i in ({bounds}){modifiers} {{ skip }}"),
                );
            }
        }
    }
}

#[test]
fn strided_loop_invalid_stride() {
    for stride in ["0", "-1", "n", "n + 1", "u64::MAX", "4294967296", "true"] {
        refuse(
            "",
            &format!("for i in (0..n).step_by({stride}) {{}}"),
            Code::InvalidConst,
        );
    }
    assert!(parse_checked("x\nprocedure main\nfor i in (0..5).step_by(2) { x += i }").is_err());
}

#[test]
fn strided_loop_laws() {
    for body in ["n += 1", "cant bump(&mut n)", "n <=> x"] {
        refuse(
            "fn bump(a: &mut u32) { a += 1 }",
            &format!("for i in (0..n).step_by(3) {{ {body} }}"),
            Code::ForBounds,
        );
    }
    refuse(
        "",
        "for i in (0..n).step_by(2) { i += 1 }",
        Code::IndexWrite,
    );
    refuse(
        "secret limit: u32",
        "for i in (0..limit).step_by(2) {}",
        Code::SecretControl,
    );
}

#[test]
fn strided_const_functions_and_static_checks() {
    for range in [
        "(0..11).step_by(3)",
        "(0..=12).step_by(3).rev()",
        "(0..11).rev().step_by(3)",
        "(-5..5).step_by(3)",
        "(5..3).step_by(3)",
        "(0..=u64::MAX).step_by(u64::MAX)",
    ] {
        check(
            &format!(
                "const fn f() -> u32 {{ let mut sum: u32 = 0; for i in {range} {{ sum += 1 }}; sum }}\nconst A = f()"
            ),
            "x += A",
        );
    }
    for stride in ["0", "-1", "n", "true"] {
        refuse(
            &format!(
                "const fn unused(n: u32) -> u32 {{ for i in (0..5).step_by({stride}) {{}}; 0 }}"
            ),
            "",
            Code::InvalidConst,
        );
    }
    refuse(
        "const fn f() -> u32 { for i in (0..=u64::MAX).step_by(1) {}; 0 }\nconst A = f()",
        "",
        Code::InvalidConst,
    );
}

#[test]
fn strided_comprehensions() {
    check(
        "const T: [u32; 4] = [i for i in (0..11).step_by(3).rev()]",
        "x += T[0]",
    );
    check(
        "const T: [[[u32; 2]; 2]; 2] = [[[i + j + k for k in (0..4).step_by(2)] for j in (0..4).step_by(2).rev()] for i in (0..4).rev().step_by(2)]",
        "x += T[1][1][1]",
    );
    check(
        "struct R { value: u32 }\nconst T: [R; 4] = [R { value: i } for i in (0..11).step_by(3)]",
        "x += T[3].value",
    );
    check(
        "const T: [(u32, u32); 4] = [(i, i + 1) for i in (0..11).rev().step_by(3)]",
        "x += T[3].0",
    );
    for range in [
        "(0..0).step_by(1)",
        "(5..3).step_by(2)",
        "(0..=u64::MAX).step_by(2)",
    ] {
        refuse(
            &format!("const T: [u32; 1] = [i for i in {range}]"),
            "",
            Code::InvalidConst,
        );
    }
}

#[test]
fn strided_const_functions_reject_recursive_stride_and_shadowed_parameter() {
    refuse(
        "const fn f() -> u32 { for i in (0..1).step_by(f()) {}; 1 }",
        "",
        Code::InvalidConst,
    );
    refuse(
        "const K = 2\nconst fn f(K: u32) -> u32 { for i in (0..1).step_by(K) {}; 1 }",
        "",
        Code::InvalidConst,
    );
    refuse(
        "const fn f() -> u32 { for i in (false..true).step_by(1) {}; 1 }",
        "",
        Code::InvalidConst,
    );
}

#[test]
fn strided_comprehension_leaf_limit_before_expansion() {
    refuse(
        "struct R { a: u32, b: u32 }\nconst T: [R; 513] = [R { a: i, b: i } for i in (0..1026).step_by(2)]",
        "",
        Code::InvalidConst,
    );
    refuse(
        "const T: [[u32; 33]; 32] = [[i + j for j in (0..66).step_by(2)] for i in (0..64).step_by(2)]",
        "",
        Code::InvalidConst,
    );
}

#[test]
fn strided_keyword_is_not_reserved_in_default_edition() {
    parse_checked("step_by\nprocedure main\nstep_by += 1").unwrap();
}
