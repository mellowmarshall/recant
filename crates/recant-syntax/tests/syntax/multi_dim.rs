use recant_syntax::parse_checked;

#[test]
fn multi_dim_declarations_and_operations() {
    for source in [
        "mat: [[u32; 4]; 3]\nr: u32\nc: u32\nx: u32\nfn main() { mat[r][c] += 1; x ^= mat[r][c]; mat[r][c] <=> mat[c][r] }",
        "type Row = [u32; 4]\ntype Mat = [Row; 3]\nmat: Mat\nfn f(a: &mut [[u32; 4]; 3]) { a[0][1] += 1 }\nfn main() { cant f(&mut mat); recant f(&mut mat) }",
        "struct Frame { grid: [[u32; 4]; 3] }\nf: Frame\nfn main() { f.grid[0][1] += 1; local t: Frame { t.grid[0][1] ^= 2; t.grid[0][1] ^= 2 } delocal t }",
        "mat: [[[u64; 2]; 3]; 4]\nfn main() { mat[0][1][1] += 4294967297; mat[0][1][1] -= 4294967297 }",
        "const M: [[i32; 2]; 2] = [[1, -2], [3, 4]]\nx: i32\nr: u32\nc: u32\nmat: [[i32; 2]; 2]\nfn main() { x += M[0][1]; x -= M[r][c]; mat ^= M; mat ^= M }",
        "const M: [[u32; 2]; 3] = [[1, 2]; 3]\nconst N = len(M[0])\nmat: [[u32; N]; len(M)]\nx: u32\nfn main() { x += len(mat); x += len(mat[0]); local t: [[u32; 2]; 3] { t[0][1] ^= 1; t[0][1] ^= 1 } delocal t }",
        "mat: [[u32; 3]; 3]\nfn f<const N: u32>(a: &mut [[u32; N]; N]) { a[0][1] <=> a[1][0] }\nfn main() { cant f(&mut mat) }",
    ] {
        let source = format!("edition \"2027\"\n{source}");
        parse_checked(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    }
}

#[test]
fn multi_dim_rejects_bad_shapes_and_indices() {
    for source in [
        "mat: [[u32; 0]; 2]\nfn main() { skip }",
        "mat: [[u32; 2]; 0]\nfn main() { skip }",
        "mat: [[u32; 65536]; 65536]\nfn main() { skip }",
        "struct P { x: u32 }\nmat: [[P; 2]; 2]\nfn main() { skip }",
        "mat: [[u32; 2]; 3]\nfn main() { mat[0] += 1 }",
        "mat: [[u32; 2]; 3]\nfn main() { mat[0][1][2] += 1 }",
        "mat: [u32; 3]\nfn main() { mat[0][1] += 1 }",
        "mat: [[u32; 2]; 3]\nx: u32\nfn main() { x ^= mat[0] }",
        "mat: [[u32; 2]; 3]\nx: u32\nfn main() { x += len(mat[0][1]) }",
        "mat: [[u32; 2]; 3]\nfn f(a: &mut [[u32; 3]; 2]) { skip }\nfn main() { cant f(&mut mat) }",
        "mat: [[u32; 2]; 3]\nfn f(a: &mut [u32; 6]) { skip }\nfn main() { cant f(&mut mat) }",
        "const M: [[u32; 2]; 2] = [[1], [2, 3]]\nfn main() { skip }",
        "const M: [[u8; 2]; 2] = [[256, 0]; 2]\nfn main() { skip }",
    ] {
        let source = format!("edition \"2027\"\n{source}");
        assert!(parse_checked(&source).is_err(), "{source}");
    }
}

#[test]
fn multi_dim_laws_and_generic_shapes() {
    use recant_ast::diag::Code;
    for (body, code) in [
        ("r += mat[r][c]", Code::SelfUpdate),
        ("c += mat[r][c]", Code::SelfUpdate),
        ("x ^= mat[secret_r][c]", Code::SecretControl),
        ("x ^= mat[r][secret_c]", Code::SecretControl),
        ("x ^= M[secret_r][c]", Code::SecretControl),
        ("x ^= M[r][secret_c]", Code::SecretControl),
        ("x ^= mat[r][c].bogus", Code::ArrayKind),
        ("x ^= M[r][c].bogus", Code::StructKind),
        (
            "with { let t = M[r][c] } do { c += 1 }",
            Code::WithUncompute,
        ),
        (
            "with { let a: [[u32; 2]; 2]; a ^= M } do { a[0][1] += 1 }",
            Code::WithUncompute,
        ),
    ] {
        let src = format!(
            "edition \"2027\"\nmat: [[u32; 2]; 2]\nconst M: [[u32; 2]; 2] = [[1, 2]; 2]\nr: u32\nc: u32\nx: u32\nsecret secret_r: u32\nsecret secret_c: u32\nfn main() {{ {body} }}"
        );
        let errors = parse_checked(&src).expect_err(&src);
        assert!(errors.iter().any(|d| d.code == code), "{src}\n{errors:?}");
    }
    for ty in [
        "&[[u32; 2]; 2]",
        "&mut [[u32; 1]; 4]",
        "&mut [u32; 4]",
        "&mut [[i32; 2]; 2]",
    ] {
        let src = format!(
            "edition \"2027\"\nconst M: [[u32; 2]; 2] = [[1, 2]; 2]\nfn f(a: {ty}) {{ a ^= M }}\nfn main() {{}}"
        );
        assert!(parse_checked(&src).is_err(), "{src}");
    }
    let src = "edition \"2027\"\nstruct Matrix<const R: u32, const C: u32> { data: [[i32; C]; R] }\nmat: Matrix<2, 3>\nimpl<const R: u32, const C: u32> Matrix<R, C> { const M: [[i32; C]; R] = [[1; C]; R] fn fill(&mut self) { self.data ^= Self::M } }\nfn main() { cant mat.fill(); recant mat.fill() }";
    parse_checked(src).unwrap_or_else(|e| panic!("{src}\n{e:?}"));
    let src = "edition \"2027\"\nmat: [[u32; 2]; 3]\nfn f<const N: u32>(a: &mut [[u32; N]; N]) { skip }\nfn main() { cant f(&mut mat) }";
    assert!(parse_checked(src).is_err());
}

#[test]
fn indexed_len_rejects_trailing_fields_and_non_nested_targets() {
    use recant_ast::diag::Code;
    for (src, code) in [
        (
            "edition \"2027\"\nmat: [[u32; 4]; 3]\nx: u32\nfn main() { x += len(mat[0].bogus) }",
            Code::StructKind,
        ),
        (
            "edition \"2027\"\nmat: [[u32; 4]; 3]\nconst BAD = len(mat[0].bogus)\nfn main() {}",
            Code::StructKind,
        ),
        (
            "edition \"2027\"\nconst M: [[u32; 4]; 3] = [[1; 4]; 3]\nx: u32\nfn main() { x += len(M[0].bogus) }",
            Code::StructKind,
        ),
        (
            "edition \"2027\"\nstruct Frame { grid: [[u32; 4]; 3] }\nf: Frame\nx: u32\nfn main() { x += len(f.grid[0].bogus) }",
            Code::StructKind,
        ),
        (
            "edition \"2027\"\nstruct Point { x: u32 }\npts: [Point; 4]\nx: u32\nfn main() { x += len(pts[0]) }",
            Code::ArrayKind,
        ),
        (
            "edition \"2027\"\nstruct Point { x: u32 }\npts: [Point; 4]\nconst BAD = len(pts[0])\nfn main() {}",
            Code::InvalidConst,
        ),
        (
            "edition \"2027\"\nconst LABEL = b\"OK\"\nconst BAD = len(LABEL[0])\nfn main() {}",
            Code::InvalidConst,
        ),
    ] {
        let errors = parse_checked(src).expect_err(src);
        assert!(errors.iter().any(|d| d.code == code), "{src}\n{errors:?}");
    }
    parse_checked("edition \"2027\"\nstruct Frame { grid: [[u32; 4]; 3] }\nf: Frame\nx: u32\nconst COLS = len(f.grid[0])\nfn main() { x += len(f.grid[0]) }").unwrap();
}
