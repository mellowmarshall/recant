#![doc = "Typed constant array source checks."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

#[test]
fn const_arrays_declarations_and_lookups() {
    for (ty, values) in [
        ("u32", "1, 2, 3, 4"),
        ("word", "1, 2, 3, 4"),
        ("i32", "-4, -1, 0, 2147483647"),
        ("u8", "0xFF, 0b10, 0, 4"),
        ("i8", "-128, 127, -1, 0"),
        ("u16", "65535, 1, 2, 3"),
        ("i16", "-32768, 32767, 0, 1"),
        ("bool", "true, false, 0, 1"),
        ("u64", "18446744073709551615, 4294967296, 1, 0"),
        ("i64", "i64::MIN, -1, 0, 9223372036854775807"),
    ] {
        for operand in ["K[0]", "K[i]"] {
            let src = format!(
                "edition \"2027\"\nconst K: [{ty}; 4] = [{values},]\nout: {ty}\ni: u32\nfn main() {{ out ^= {operand} }}"
            );
            parse_checked(&src).unwrap_or_else(|e| panic!("{src}\n{e:?}"));
        }
    }
    for decls in [
        "const BASE: u32 = 3\nconst OTHER: [u32; 2] = [0; 2]\nconst STEP: [u32; 4] = [BASE, BASE + 1, BASE * 2, len(OTHER)]\nconst N = len(STEP)\nconst X = STEP[1]",
        "type Vec4 = [u32; 4]\nconst IV: Vec4 = [1, 2, 3, 4]",
        "struct Aes { x: u32 }\nimpl Aes { const SBOX: [u8; 2] = [1, 2] fn read(&self, x: &mut u8, i: u32) { x ^= Self::SBOX[i] } }",
        "struct Ring<const N: u32> { buf: [u32; N] }\ntype Ring4 = Ring<4>\nimpl<const N: u32> Ring<N> { const INIT: [u32; N] = [0; N] }",
    ] {
        let src = format!("edition \"2027\"\n{decls}\nfn main() {{}}");
        parse_checked(&src).unwrap_or_else(|e| panic!("{src}\n{e:?}"));
    }
}

#[test]
fn const_arrays_invalid_declarations() {
    for (decl, code) in [
        ("const K: [u8; 2] = [1, 256]", Code::TypeMismatch),
        ("const K: [u32; 2] = [1, -1]", Code::TypeMismatch),
        ("const K: [i8; 2] = [1, -129]", Code::TypeMismatch),
        ("const K: [bool; 2] = [1, 2]", Code::TypeMismatch),
        ("const K: u32 = [1, 2]", Code::TypeMismatch),
        ("const K: [u32; 2] = 1", Code::TypeMismatch),
        ("const K: [u32; 0] = []", Code::ArraySize),
        ("const K: [u32; 2] = [1]", Code::ArraySize),
        ("const K: [u32; 2] = [1; 3]", Code::ArraySize),
        ("const K: [u32; 4097] = [0; 4097]", Code::ArraySize),
    ] {
        let src = format!("edition \"2027\"\n{decl}\nfn main() {{}}");
        let errors = parse_checked(&src).expect_err(&src);
        assert!(errors.iter().any(|d| d.code == code), "{src}\n{errors:?}");
    }
}

#[test]
fn const_arrays_runtime_safety() {
    for (stmt, code) in [
        ("i += K[i]", Code::SelfUpdate),
        ("i ^= K[i]", Code::SelfUpdate),
        ("for j in 0..K[i] { i += 1 }", Code::ForBounds),
        ("out ^= K[2]", Code::ArraySize),
        ("out += K[signed]", Code::TypeMismatch),
        ("out ^= K[flag]", Code::TypeMismatch),
        ("out ^= K[wide]", Code::TypeMismatch),
        ("out ^= K[secret_index]", Code::SecretControl),
    ] {
        let src = format!(
            "edition \"2027\"\nconst K: [u32; 2] = [1, 2]\ni: u32\nout: u32\nsigned: i32\nflag: bool\nwide: u64\nsecret secret_index: u32\nfn main() {{ {stmt} }}"
        );
        let errors = parse_checked(&src).expect_err(&src);
        assert!(errors.iter().any(|d| d.code == code), "{src}\n{errors:?}");
    }
    for stmt in [
        "K[0] += 1",
        "out <=> K[0]",
        "K[0] <=> K[1]",
        "cant f(&mut K)",
        "a rotl= K",
        "a <=> K",
    ] {
        let src = format!(
            "edition \"2027\"\nconst K: [u32; 2] = [1, 2]\nout: u32\na: [u32; 2]\nfn f(a: &mut [u32; 2]) {{ a[0] += 1 }}\nfn main() {{ {stmt} }}"
        );
        assert!(parse_checked(&src).is_err(), "{src}");
    }
}

#[test]
fn const_arrays_associated_generic_and_bulk_contracts() {
    for expr in ["Ring::<4>::INIT[i]", "Ring4::INIT[i]", "len(Ring4::INIT)"] {
        let src = format!(
            "edition \"2027\"\nstruct Ring<const N: u32> {{ buf: [u32; N] }}\ntype Ring4 = Ring<4>\ni: u32\nout: u32\nimpl<const N: u32> Ring<N> {{ const INIT: [u32; N] = [3; N] }}\nfn main() {{ out ^= {expr} }}"
        );
        parse_checked(&src).unwrap_or_else(|e| panic!("{src}\n{e:?}"));
    }
    for (dest, code) in [
        ("&[u32; 2]", Code::BorrowMutation),
        ("&mut [u32; 3]", Code::ArraySize),
        ("&mut [i32; 2]", Code::TypeMismatch),
    ] {
        let src = format!(
            "edition \"2027\"\nconst K: [u32; 2] = [1, 2]\nfn f(a: {dest}) {{ a ^= K }}\nfn main() {{}}"
        );
        let errors = parse_checked(&src).expect_err(&src);
        assert!(errors.iter().any(|d| d.code == code), "{src}\n{errors:?}");
    }
    for expr in ["K[0]", "K[i]"] {
        let src = format!(
            "edition \"2027\"\nconst K: [i32; 2] = [-1, 2]\nout: u32\ni: u32\nfn main() {{ out += {expr} }}"
        );
        assert!(
            parse_checked(&src)
                .unwrap_err()
                .iter()
                .any(|d| d.code == Code::TypeMismatch)
        );
    }
}

#[test]
fn const_arrays_constant_loops_fold_and_check_bounds() {
    let source = "edition \"2027\"\nconst K: [u32; 3] = [3, 5, 7]\nout: u32\nfn main() { for i in 0..3 { out ^= K[i] } }";
    let program = parse_checked(source).unwrap();
    assert!(
        !program
            .vars
            .iter()
            .any(|n| n.text.starts_with("$const_read"))
    );
    let errors = parse_checked(&source.replace("0..3", "0..4")).unwrap_err();
    assert!(
        errors.iter().any(|d| d.code == Code::ArraySize),
        "{errors:?}"
    );
}

#[test]
fn const_arrays_maximum_table_has_logarithmic_dispatch_depth() {
    use recant_ast::ast::{Stmt, StmtKind};
    fn depth(body: &[Stmt]) -> usize {
        body.iter()
            .map(|s| match &s.kind {
                StmtKind::If { t, f, .. } => 1 + depth(t).max(depth(f)),
                StmtKind::Loop { b, r, .. } => 1 + depth(b).max(depth(r)),
                _ => 0,
            })
            .max()
            .unwrap_or(0)
    }
    let source = "edition \"2027\"\nconst K: [u64; 1024] = [4294967297; 1024]\nout: u64\ni: u32\nfn main() { out ^= K[i] }";
    let program = parse_checked(source).unwrap();
    assert_eq!(depth(&program.procs[0].body), 10);
    let errors = parse_checked(&source.replace("1024", "1025")).unwrap_err();
    assert!(errors.iter().any(|d| d.code == Code::ArraySize));
}

#[test]
fn const_arrays_reject_scalar_field_selectors() {
    for src in [
        "edition \"2027\"\nconst K: [u32; 1] = [2]\nout: u32\ni: u32\nfn main() { out ^= K[i].bogus }",
        "edition \"2027\"\nconst K: [u32; 1] = [2]\nout: u32\ni: u32\nfn main() { out += K[i].bogus }",
        "edition \"2027\"\nconst K: [u32; 1] = [2]\nout: u32\nfn main() { out ^= K[0].bogus }",
        "edition \"2027\"\nconst K: [u32; 1] = [2]\nout: u32\ni: u32\nfn main() { out ^= K[i].a.b }",
        "edition \"2027\"\nconst K: [u32; 1] = [2]\nconst X = K[0].bogus\nfn main() {}",
    ] {
        let errors = parse_checked(src).expect_err(src);
        assert!(!errors.is_empty(), "{src}");
        if !src.contains("const X") {
            assert!(
                errors.iter().any(|d| d.code == Code::StructKind),
                "{src}: {errors:?}"
            );
        }
    }
}
