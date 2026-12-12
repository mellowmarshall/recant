#![doc = "Negative, conflict, shadowing, and boundary checks for procedure call const hole inference."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;
use std::path::Path;

const DECLS: &str = r#"edition "2027"
struct Point { x: u32, y: u32 }
a8: [u32; 8]
a4: [u32; 4]
s: u32
pt: Point
m23: [[i32; 3]; 2]
m34: [[i32; 4]; 3]
m54: [[i32; 4]; 5]
m24: [[i32; 4]; 2]
"#;

const PROCS: &str = r#"fn work<const N: u32, const K: u32>(a: &mut [u32; N]) { a[0] += K }
fn ntt<const N: u32, const Q: u32, const ROOT: u32>(a: &mut [u32; N]) { a[0] ^= Q ^ ROOT }
fn same<const N: u32, const K: u32>(a: &mut [u32; N], b: &mut [u32; N]) { a[0] += K; b[0] += K }
fn mul<const R: u32, const K: u32, const C: u32>(a: &[[i32; K]; R], b: &[[i32; C]; K], out: &mut [[i32; C]; R]) {
  out[0][0] += a[0][0] * b[0][0]
}
fn sq<const N: u32>(mat: &mut [[i32; N]; N]) { mat[0][0] += 1 }
fn plus1<const N: u32, const K: u32>(a: &mut [u32; N + 1]) { a[0] += K }
fn paren_dim<const N: u32, const K: u32>(a: &mut [u32; (N)]) { a[0] += K }
fn no_arr<const N: u32>(x: &mut u32) { x += N }
fn plain(a: &mut [u32; 8]) { a[0] += 1 }
fn sub_len<const N: u32, const K: u32>(a: &mut [u32; N]) {
  local tmp: [u32; N - K] = [0; N - K] {} delocal tmp = [0; N - K]
}
"#;

fn reject(source: &str, code: Code, needle: &str) {
    let errors = parse_checked(source).expect_err(source);
    assert!(
        errors.iter().any(|e| e.code == code),
        "{source}\nexpected {code:?}, got {errors:?}"
    );
    if !needle.is_empty() {
        assert!(
            errors.iter().any(|e| e.message.contains(needle)),
            "{source}\nexpected `{needle}` in {errors:?}"
        );
    }
}

fn reject_with_lib(lib: &str, source: &str, code: Code, needle: &str) {
    let read = |path: &Path| -> std::io::Result<String> {
        if path.file_name().is_some_and(|n| n == "lib.rc") {
            Ok(lib.into())
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    };
    let errors = recant_syntax::contracts::parse_file_with(Path::new("main.rc"), source, &read)
        .expect_err(source);
    assert!(
        errors.iter().any(|e| e.code == code),
        "{source}\nexpected {code:?}, got {errors:?}"
    );
    if !needle.is_empty() {
        assert!(
            errors.iter().any(|e| e.message.contains(needle)),
            "{source}\nexpected `{needle}` in {errors:?}"
        );
    }
}

#[test]
fn missing_evidence_equations_non_bare_arity_and_explicit_errors_fail_closed() {
    for (stmt, code, needle) in [
        (
            "cant ntt::<8, _, 749>(&mut a8)",
            Code::InvalidConst,
            "cannot infer const parameter `Q`",
        ),
        (
            "cant ntt::<8, 3329, _>(&mut a8)",
            Code::InvalidConst,
            "cannot infer const parameter `ROOT`",
        ),
        (
            "cant ntt::<_, _, 749>(&mut a8)",
            Code::InvalidConst,
            "cannot infer const parameter `Q`",
        ),
        (
            "recant ntt::<8, _, 749>(&mut a8)",
            Code::InvalidConst,
            "cannot infer const parameter `Q`",
        ),
        (
            "cant work::<8, _>(&mut a8)",
            Code::InvalidConst,
            "cannot infer const parameter `K`",
        ),
        (
            "cant no_arr::<_>(&mut s)",
            Code::InvalidConst,
            "cannot infer const parameter `N`",
        ),
        (
            "cant plus1::<_, 1>(&mut a8)",
            Code::InvalidConst,
            "cannot infer const parameter `N`",
        ),
        (
            "cant paren_dim::<_, 1>(&mut a8)",
            Code::InvalidConst,
            "cannot infer const parameter `N`",
        ),
        (
            "cant work::<_, 1>(&mut s)",
            Code::InvalidConst,
            "cannot infer const parameter `N`",
        ),
        (
            "cant work::<_, 1>()",
            Code::InvalidConst,
            "cannot infer const parameter `N`",
        ),
        (
            "cant work::<(_), 1>(&mut a8)",
            Code::InvalidConst,
            "not a declared const",
        ),
        (
            "cant work::<_ + 0, 1>(&mut a8)",
            Code::InvalidConst,
            "not a declared const",
        ),
        (
            "cant work::<0 + _, 1>(&mut a8)",
            Code::InvalidConst,
            "not a declared const",
        ),
        (
            "cant work::<_ * 1, 1>(&mut a8)",
            Code::InvalidConst,
            "not a declared const",
        ),
        (
            "cant work::<-_, 1>(&mut a8)",
            Code::InvalidConst,
            "not a declared const",
        ),
        (
            "cant work::<~_, 1>(&mut a8)",
            Code::InvalidConst,
            "not a declared const",
        ),
        (
            "cant work::<_ as u32, 1>(&mut a8)",
            Code::InvalidConst,
            "not a declared const",
        ),
        (
            "cant work::<_>(&mut a8)",
            Code::InvalidConst,
            "expected 2 const arguments, found 1",
        ),
        (
            "cant work::<_, 1, 2>(&mut a8)",
            Code::InvalidConst,
            "expected 2 const arguments, found 3",
        ),
        (
            "cant plain::<_>(&mut a8)",
            Code::InvalidConst,
            "non-generic procedure",
        ),
        (
            "cant missing::<_>(&mut a8)",
            Code::UnknownProcedure,
            "unknown procedure",
        ),
        (
            "cant work::<_, missing>(&mut a8)",
            Code::InvalidConst,
            "not a declared const",
        ),
        ("cant work::<_, 1 / 0>(&mut a8)", Code::InvalidConst, ""),
        (
            "cant work::<_, s>(&mut a8)",
            Code::InvalidConst,
            "not a declared const",
        ),
        (
            "cant work::<_, 4294967296>(&mut a8)",
            Code::TypeMismatch,
            "2^32",
        ),
        (
            "cant same::<_, 1>(&mut a8, &mut a4)",
            Code::ArraySize,
            "requires length 8, found 4",
        ),
        (
            "cant mul::<3, _, 4>(&m23, &m34, &mut m24)",
            Code::ArraySize,
            "requires length 3, found 2",
        ),
        (
            "cant mul::<2, _, 4>(&m23, &m54, &mut m24)",
            Code::ArraySize,
            "requires length 3, found 5",
        ),
        (
            "cant sq::<_>(&mut m23)",
            Code::ArraySize,
            "requires length 2, found 3",
        ),
        (
            "cant sub_len::<_, 8>(&mut a8)",
            Code::ArraySize,
            "length at least 1",
        ),
    ] {
        let source = format!("{DECLS}{PROCS}fn main() {{ {stmt} }}\n");
        reject(&source, code, needle);
    }
}

#[test]
fn bound_underscore_shadowing_blocks_hole_inference_in_all_scopes() {
    for (extra_decl, extra_proc, code, needle) in [
        (
            "const _: u32 = 9\n",
            "fn main() { cant work::<_, 1>(&mut a8) }",
            Code::ArraySize,
            "requires length 9, found 8",
        ),
        (
            "const _: bool = true\n",
            "fn main() { cant work::<_, 1>(&mut a8) }",
            Code::ArraySize,
            "requires length 1, found 8",
        ),
        (
            "const _: i32 = -1\n",
            "fn main() { cant work::<_, 1>(&mut a8) }",
            Code::ArraySize,
            "requires length 4294967295, found 8",
        ),
        (
            "const _: u64 = 8\n",
            "fn main() { cant work::<_, 1>(&mut a8) }",
            Code::InvalidConst,
            "u32",
        ),
        (
            "const _ = 4294967296\n",
            "fn main() { cant work::<_, 1>(&mut a8) }",
            Code::InvalidConst,
            "u32",
        ),
        (
            "const _: [u32; 2] = [1, 2]\n",
            "fn main() { cant work::<_, 1>(&mut a8) }",
            Code::InvalidConst,
            "u32",
        ),
        (
            "const _ = missing\n",
            "fn main() { cant work::<_, 1>(&mut a8) }",
            Code::InvalidConst,
            "",
        ),
        (
            "_: u32\n",
            "fn main() { cant work::<_, 1>(&mut a8) }",
            Code::InvalidConst,
            "not a declared const",
        ),
        (
            "_: [u32; 4]\n",
            "fn main() { cant work::<_, 1>(&mut a8) }",
            Code::InvalidConst,
            "not a declared const",
        ),
        (
            "struct _ { v: u32 }\n",
            "fn main() { cant work::<_, 1>(&mut a8) }",
            Code::InvalidConst,
            "not a declared const",
        ),
        (
            "enum _ { A }\n",
            "fn main() { cant work::<_, 1>(&mut a8) }",
            Code::InvalidConst,
            "not a declared const",
        ),
        (
            "type _ = u32\n",
            "fn main() { cant work::<_, 1>(&mut a8) }",
            Code::InvalidConst,
            "not a declared const",
        ),
        (
            "const fn _() -> u32 { 1 }\n",
            "fn main() { cant work::<_, 1>(&mut a8) }",
            Code::InvalidConst,
            "not a declared const",
        ),
        (
            "",
            "fn _() {}\nfn main() { cant work::<_, 1>(&mut a8) }",
            Code::InvalidConst,
            "not a declared const",
        ),
        (
            "",
            "fn helper(_: &u32, a: &mut [u32; 8]) { cant work::<_, 1>(a) }\nfn main() { cant helper(&s, &mut a8) }",
            Code::InvalidConst,
            "not a declared const",
        ),
        (
            "",
            "fn helper(_: &Point, a: &mut [u32; 8]) { cant work::<_, 1>(a) }\nfn main() { cant helper(&pt, &mut a8) }",
            Code::InvalidConst,
            "not a declared const",
        ),
        (
            "",
            "fn main() { local _: u32 = 8 { cant work::<_, 1>(&mut a8) } delocal _ = 8 }",
            Code::InvalidConst,
            "not a declared const",
        ),
        (
            "",
            "fn main() { with { let _: u32 = 8 } do { cant work::<_, 1>(&mut a8) } }",
            Code::InvalidConst,
            "not a declared const",
        ),
        (
            "",
            "fn main() { for _ in 0..2 { cant work::<_, 1>(&mut a8) } }",
            Code::InvalidConst,
            "not a declared const",
        ),
        (
            "",
            "fn outer<const _: u32>(a: &mut [u32; 8]) { cant work::<_, 1>(a) }\nfn main() { cant outer::<9>(&mut a8) }",
            Code::ArraySize,
            "requires length 9, found 8",
        ),
    ] {
        let source = format!("{DECLS}{extra_decl}{PROCS}{extra_proc}\n");
        reject(&source, code, needle);
    }

    let with_generic_struct = "struct Ring<const N: u32> { buf: [u32; N] }\nr: Ring<4>\n";
    for (extra_decl, extra_proc) in [
        (
            "const _: u32 = 9\n",
            "fn main() { cant work::<_, 1>(&mut a8) }",
        ),
        ("_: u32\n", "fn main() { cant work::<_, 1>(&mut a8) }"),
        ("", "fn _() {}\nfn main() { cant work::<_, 1>(&mut a8) }"),
        (
            "",
            "fn helper(_: &u32, a: &mut [u32; 8]) { cant work::<_, 1>(a) }\nfn main() { cant helper(&s, &mut a8) }",
        ),
        (
            "",
            "fn main() { local _: u32 = 8 { cant work::<_, 1>(&mut a8) } delocal _ = 8 }",
        ),
        (
            "",
            "fn main() { with { let _: u32 = 8 } do { cant work::<_, 1>(&mut a8) } }",
        ),
        (
            "",
            "fn main() { for _ in 0..2 { cant work::<_, 1>(&mut a8) } }",
        ),
        ("", "fn main() { cant work::<8, _>(&mut a8) }"),
        ("", "fn main() { cant work::<(_), 1>(&mut a8) }"),
    ] {
        let source = format!("{DECLS}{with_generic_struct}{extra_decl}{PROCS}{extra_proc}\n");
        assert!(parse_checked(&source).is_err(), "{source}");
    }

    let generic_struct_underscore = format!(
        "{DECLS}struct _<const N: u32> {{ buf: [u32; N] }}\n{PROCS}fn main() {{ cant work::<_, 1>(&mut a8) }}\n"
    );
    reject(
        &generic_struct_underscore,
        Code::InvalidConst,
        "not a declared const",
    );
}

#[test]
fn imported_shadowing_type_positions_and_older_edition_stay_rejected() {
    let decls = DECLS.strip_prefix("edition \"2027\"\n").unwrap();
    let lib9 = "edition \"2027\"\nconst _: u32 = 9\nfn tag() {}\n";
    reject_with_lib(
        lib9,
        &format!(
            "edition \"2027\"\nimport \"lib.rc\"\n{decls}{PROCS}fn main() {{ cant work::<_, 1>(&mut a8) }}\n"
        ),
        Code::ArraySize,
        "requires length 9, found 8",
    );
    reject_with_lib(
        lib9,
        &format!(
            "edition \"2027\"\nimport \"lib.rc\" as lib\n{decls}{PROCS}fn main() {{ cant work::<lib::_, 1>(&mut a8) }}\n"
        ),
        Code::ArraySize,
        "requires length 9, found 8",
    );
    reject_with_lib(
        "edition \"2027\"\nfn _() {}\n",
        &format!(
            "edition \"2027\"\nimport \"lib.rc\"\n{decls}{PROCS}fn main() {{ cant work::<_, 1>(&mut a8) }}\n"
        ),
        Code::InvalidConst,
        "not a declared const",
    );
    reject_with_lib(
        "edition \"2027\"\nfn tag() {}\n",
        &format!(
            "edition \"2027\"\nimport \"lib.rc\" as _\n{decls}{PROCS}fn main() {{ cant work::<_, 1>(&mut a8) }}\n"
        ),
        Code::InvalidConst,
        "not a declared const",
    );
    let lib_inner_bound = concat!(
        "edition \"2027\"\n",
        "const _: u32 = 9\n",
        "fn work<const N: u32, const K: u32>(a: &mut [u32; N]) { a[0] += K }\n",
        "fn wrap(a: &mut [u32; 8]) { cant work::<_, 1>(a) }\n",
    );
    reject_with_lib(
        lib_inner_bound,
        "edition \"2027\"\nimport \"lib.rc\" as lib\na8: [u32; 8]\nfn main() { cant lib::wrap(&mut a8) }\n",
        Code::ArraySize,
        "requires length 9, found 8",
    );

    for bad_type_pos in [
        "struct Ring<const N: u32> { buf: [u32; N] }\nr: Ring<_>\nfn main() {}",
        "struct Ring<const N: u32> { buf: [u32; N] }\nr: Ring<4>\nimpl<const N: u32> Ring<N> { fn go(&mut self) {} }\nfn main() { cant Ring::<_>::go(&mut r) }",
    ] {
        reject(
            &format!("edition \"2027\"\n{bad_type_pos}\n"),
            Code::InvalidConst,
            "",
        );
    }

    for old_ed in [
        "edition \"2026\"\narray a[4]\nprocedure f\n  skip\nprocedure main\n  call f::<_>()\n",
        "edition \"2026\"\nfn f<const N: u32>(a: &mut [u32; N]) {}\nfn main() {}\n",
    ] {
        assert!(parse_checked(old_ed).is_err(), "{old_ed}");
    }
}
