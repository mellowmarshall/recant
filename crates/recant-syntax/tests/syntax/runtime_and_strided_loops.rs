#![doc = "Runtime, reversed, and strided range loops."]

use crate::check_harness::{check_ok, reject_code};
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn check(decls: &str, body: &str) {
    let source = format!("edition \"2027\"\nx: u32\nn: u32\n{decls}\nfn main() {{ {body} }}");
    check_ok(&source);
}

fn refuse(decls: &str, body: &str, code: Code) {
    let source = format!("edition \"2027\"\nx: u32\nn: u32\n{decls}\nfn main() {{ {body} }}");
    reject_code(&source, code);
}

#[test]
fn runtime_for_forms_and_types() {
    for ty in ["word", "u32", "u16", "u8"] {
        let decl = if ty == "word" {
            "n".to_owned()
        } else {
            format!("n: {ty}")
        };
        let decl_x = if ty == "word" {
            "x".to_owned()
        } else {
            format!("x: {ty}")
        };
        for range in [
            "0..n",
            "0..=n",
            "(0..n).rev()",
            "(0..=n).rev()",
            "(1 + 1)..(n - 1)",
        ] {
            let src = format!(
                "edition \"2027\"\n{decl}\n{decl_x}\nfn main() {{ for i in {range} {{ x += i }} }}"
            );
            parse_checked(&src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
        }
    }
    parse_checked("edition \"2027\"\nn: u32\nx\nfn read_only(a: &u32, b) { b += 1 }\nfn main() { for i in 0..n { for j in (i + 1)..n { skip }; cant read_only(&n, &mut x) } }").unwrap();
}

#[test]
fn runtime_for_refuses_bound_writes() {
    let prefix = "edition \"2027\"\nstruct R { head: u32, n: u32 }\nn: u32\nx: u32\ns: R\nt: R\nr: R\nimpl R { fn advance(&mut self) { self.head += 1 } }\nfn bump(a: &mut u32) { a += 1 }\n";
    for body in [
        "for i in 0..n { n += 1 }",
        "for i in 0..n { n <=> x }",
        "for i in 0..n { cant bump(&mut n) }",
        "for i in 0..s.n { s.n += 1 }",
        "for i in 0..s.n { s <=> t }",
        "for i in 0..r.head { cant r.advance() }",
        "for i in n..=x { if x == 0 { n += 1 } fi x == 0 }",
        "for i in 0..n { from x == 0 { n += 1 } until x == 0 }",
        "for i in 0..n { for j in 0..2 { n += 1 } }",
    ] {
        let src = format!("{prefix}fn main() {{ {body} }}");
        let errors = parse_checked(&src).expect_err(&src);
        assert!(
            errors.iter().any(|d| d.code == Code::ForBounds),
            "{src}: {errors:?}"
        );
    }
}

#[test]
fn runtime_for_scope_secrecy_and_bad_types() {
    for ty in ["i8", "i16", "i32", "i64", "bool", "u64", "[u32; 2]", "R"] {
        for range in ["0..n", "n..4"] {
            let src = format!(
                "edition \"2027\"\nstruct R {{ a: u32 }}\nn: {ty}\nfn main() {{ for i in {range} {{}} }}"
            );
            let errors = parse_checked(&src).expect_err(&src);
            assert!(
                !errors.iter().any(|d| d.code == Code::Syntax),
                "{src}: {errors:?}"
            );
        }
    }
    let errors = parse_checked("edition \"2027\"\nsecret n: u32\nfn main() { for i in 0..n {} }")
        .unwrap_err();
    assert!(
        errors.iter().any(|d| d.code == Code::SecretControl),
        "{errors:?}"
    );
    assert!(parse_checked("edition \"2027\"\nfn main() { for i in 0..i {} }").is_err());
}

#[test]
fn constant_for_bounds_and_rewrites() {
    for range in [
        "0..0",
        "5..3",
        "(0..0).rev()",
        "(5..3).rev()",
        "5..=3",
        "(5..=3).rev()",
    ] {
        let src = format!("edition \"2027\"\nfn main() {{ for i in {range} {{}} }}");
        assert!(
            parse_checked(&src)
                .unwrap_err()
                .iter()
                .any(|d| d.code == Code::ForBounds),
            "{src}"
        );
    }
    let src = "edition \"2027\"\nstruct Ring<const N: u32> { a: [u32; N] }\ntype Ring4 = Ring<4>\nr: Ring4\nx\nimpl<const N: u32> Ring<N> { const CAPACITY = N fn apply(&mut self) { for i in (0..Self::CAPACITY).rev() { self.a[i] += 1 } } }\nfn apply<const N: u32>(a: &mut [u32; N]) { for i in (0..N).rev() { a[i] += 1 } }\nfn main() { for i in (0..Ring::<4>::CAPACITY).rev() { x += i }; for j in (0..Ring4::CAPACITY).rev() { x += j }; cant r.apply(); cant apply(&mut r.a); for k in (0..len(r.a)).rev() { x += k } }";
    parse_checked(src).unwrap();
}

#[test]
fn runtime_for_typed_indices_and_conflicting_bounds() {
    let src = "edition \"2027\"\nn: u32\na: [u32; 4]\nacc: u32\nfn main() { for i in 0..(n >> 1) { a[i] <=> a[n - 1 - i] }; for i in 0..n { for j in (i + 1)..n { acc += i + j } } }";
    parse_checked(src).unwrap();
    for (lo, hi) in [("u16", "u32"), ("u8", "u16")] {
        let src =
            format!("edition \"2027\"\nlo: {lo}\nhi: {hi}\nfn main() {{ for i in lo..hi {{}} }}");
        assert!(
            parse_checked(&src)
                .unwrap_err()
                .iter()
                .any(|e| e.code == Code::TypeMismatch)
        );
    }
}

#[test]
fn runtime_for_transitive_global_mutation_is_refused() {
    for body in [
        "for i in 0..n { cant change() }",
        "with { let t = 0 } do { for i in 0..n { cant change() } }",
    ] {
        let src = format!(
            "edition \"2027\"\nn: u32\nfn leaf() {{ n += 1 }}\nfn change() {{ cant leaf() }}\nfn main() {{ {body} }}"
        );
        assert!(
            parse_checked(&src)
                .unwrap_err()
                .iter()
                .any(|d| d.code == Code::ForBounds),
            "{src}"
        );
    }
}

#[test]
fn runtime_for_all_write_forms_and_borrows() {
    for change in [
        "park n",
        "wake n",
        "burn n",
        "in_exch n",
        "n <=> m[0]",
        "n ^= m[0]",
        "n <=> a[0]",
        "n ^= a[0]",
        "recant bump(&mut n)",
    ] {
        let src = format!(
            "edition \"2027\"\nn\narray a[2]\nfn bump(&mut a) {{ a += 1 }}\nfn main() {{ for i in 0..n {{ {change} }} }}"
        );
        let errors = parse_checked(&src).unwrap_err();
        assert!(
            errors.iter().any(|e| e.code == Code::ForBounds),
            "{change}: {errors:?}"
        );
    }
    let src = "edition \"2027\"\nstruct R { n: u32, a: [u32; 4] }\nr: R\ns: R\nfn bad(p: &mut R, q: &mut R) { for i in 0..p.n { p <=> q } }\nfn main() { cant bad(&mut r, &mut s) }";
    assert!(
        parse_checked(src)
            .unwrap_err()
            .iter()
            .any(|e| e.code == Code::ForBounds)
    );
    parse_checked("edition \"2027\"\nn: u32\nfn main() { for i in n..=~0 {} }").unwrap();
    for range in ["-1..n", "n..(1 - 2)", "n..true"] {
        let src = format!("edition \"2027\"\nn: u32\nfn main() {{ for i in {range} {{}} }}");
        assert!(parse_checked(&src).is_err(), "{range}");
    }
}

#[test]
fn narrow_typed_bounds_reject_out_of_range_literals() {
    for src in [
        "edition \"2027\"\nn: u8\nacc: u8\nfn main() { for i in (n..=256).rev() { acc += i } }",
        "edition \"2027\"\nn: u8\nacc: u8\nfn main() { for i in n..256 { acc += i } }",
        "edition \"2027\"\nn: u8\nacc: u8\nfn main() { for i in 256..n { acc += i } }",
        "edition \"2027\"\nn: u8\nacc: u8\nfn main() { for i in n..=(128 + 128) { acc += i } }",
        "edition \"2027\"\nn: u16\nacc: u16\nfn main() { for i in n..=65536 { acc += i } }",
    ] {
        let errors = parse_checked(src).unwrap_err();
        assert!(
            errors.iter().any(|e| e.code == Code::TypeMismatch),
            "{src}: {errors:?}"
        );
    }
    for src in [
        "edition \"2027\"\nn: u8\nacc: u8\nfn main() { for i in (n..=255).rev() { acc += i } }",
        "edition \"2027\"\nn: u8\nacc: u8\nfn main() { for i in 0..=n { acc += i } }",
        "edition \"2027\"\nn: u16\nacc: u16\nfn main() { for i in (n..=65535).rev() { acc += i } }",
    ] {
        parse_checked(src).unwrap();
    }
}

#[test]
fn legacy_rev_identifier_and_constant_loop_unchanged() {
    parse_checked("edition \"2026\"\nrev\nprocedure main\nfor i = 0 to 2 do rev += i rof\n")
        .unwrap();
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
