#![doc = "Diagnostics and limits for const comprehension array-length endpoints."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn reject(decls: &str, needle: &str) {
    let source = format!("edition \"2027\"\n{decls}\nout: u32\nfn main() {{}}\n");
    let errors = parse_checked(&source).expect_err(&source);
    assert!(
        errors
            .iter()
            .any(|e| e.code == Code::InvalidConst && e.message.contains(needle)),
        "{source}\n{errors:?}"
    );
}

#[test]
fn symbolic_identity_and_eager_shape_checks_reject_mismatches() {
    for (decl, needle) in [
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [i for i in 0..len(a)] }",
            "mismatch",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [i for i in 0..len(a)] }\nconst X = f([1, 2])",
            "mismatch",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [i for i in 0..a.len()] }",
            "mismatch",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [i for i in 0..a.len()] }\nconst X = f([1, 2])",
            "mismatch",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [i for i in 0..=(len(a) - 1)] }\nconst X = f([1, 2])",
            "length mismatch",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [i for i in 0..=(a.len() - 1)] }\nconst X = f([1, 2])",
            "length mismatch",
        ),
        (
            "const fn f<const N: u32, const M: u32>(a: [i32; N]) -> [i32; M] { [a[i] for i in 0..len(a)] }",
            "mismatch",
        ),
        (
            "const fn f<const N: u32, const M: u32>(a: [i32; N]) -> [i32; M] { [a[i] for i in 0..a.len()] }",
            "mismatch",
        ),
        (
            "const fn f<const N: u32, const M: u32>(a: [i32; N]) -> [i32; M] { [a[i] for i in (0..len(a)).rev()] }",
            "mismatch",
        ),
        (
            "const fn f<const N: u32, const M: u32>(a: [i32; N]) -> [i32; M] { [a[i] for i in (0..a.len()).rev()] }",
            "mismatch",
        ),
        (
            "const fn f<const N: u32>(a: [i32; N]) -> [u8; 1] { [i for i in (0 as u8)..len(a)] }",
            "mismatch",
        ),
        (
            "const fn dot<const K: u32>(a: [u32; K], b: [u32; K]) -> u32 { a[0] + b[0] }\nconst fn f<const N: u32, const M: u32>(a: [u32; N], b: [u32; M]) -> u32 { dot([a[i] for i in 0..len(a)], [b[i] for i in 0..b.len()]) }",
            "conflicting inferred",
        ),
        (
            "const fn f<const N: u32, const K: u32, const P: u32, const S: u32>(x: [i32; N]) -> [bool; (N - K + S - P) / S] { let frames = x.windows::<K>(); [frames[i][0] for i in (P..len(frames)).step_by(S)] }",
            "mismatch",
        ),
        (
            "const fn f<const N: u32, const K: u32, const P: u32, const S: u32>(x: [i32; N]) -> u32 { let frames = x.windows::<K>(); [frames[i][0] for i in (P..frames.len()).step_by(S)] }",
            "scalar",
        ),
        (
            "const fn f(a: [u32; 4]) -> [u32; 3] { [a[i] for i in 0..len(a)] }",
            "length mismatch",
        ),
        (
            "const fn f(a: [u32; 4]) -> [u32; 3] { [a[i] for i in 0..a.len()] }",
            "length mismatch",
        ),
        (
            "const fn f(a: [u32; 4]) -> [u32; 3] { [a[i] for i in 0..(a.len() - 2)] }",
            "length mismatch",
        ),
        (
            "const fn f<const S: u32>(a: [u32; 4]) -> [u32; 1] { [a[i] for i in (len(a)..len(a)).step_by(S)] }",
            "1..=1024 elements",
        ),
        (
            "const fn f<const S: u32>(a: [u32; 4]) -> [u32; 1] { [a[i] for i in (a.len()..=(a.len() - 1)).step_by(S)] }",
            "1..=1024 elements",
        ),
        (
            "const fn f<const N: u32>(x: [i32; N]) -> [i32; 1] { [x[i] for i in 0..x.windows::<0>().len()] }",
            "at least 1",
        ),
        (
            "const fn f<const N: u32>(x: [i32; N]) -> [i32; 1] { [x[i] for i in 0..len(x.chunks::<0>())] }",
            "at least 1",
        ),
    ] {
        reject(decl, needle);
    }
}

#[test]
fn nonconstant_mixtures_indices_locals_and_runtime_values_rejected() {
    for (decl, needle) in [
        (
            "const fn f<const N: u32>(a: [u32; N], k: u32) -> [u32; 1] { [i for i in 0..(len(a) + k)] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N], k: u32) -> [u32; 1] { [i for i in 0..(a.len() + k)] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N], k: u32) -> [u32; 1] { [i for i in (k + len(a))..N] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N], flag: bool) -> [u32; 1] { [i for i in 0..(if flag { len(a) } else { 1 })] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const N: u32>(a: [i32; N]) -> [i32; N] { [a[i] for i in 0..(a[0] as u32)] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [i for i in 0..(len(a) + a[0])] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const N: u32>(a: [i32; N]) -> [i32; N] { let hi = len(a); [a[i] for i in 0..hi] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const N: u32>(a: [i32; N]) -> [i32; N] { let hi = a.len(); [a[i] for i in 0..hi] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const N: u32>(a: [i32; N]) -> [i32; N] { let n = N; [a[i] for i in 0..n] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const R: u32, const C: u32>(g: [[i32; C]; R], k: u32) -> [i32; C] { [g[0][j] for j in 0..len(g[k])] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const R: u32, const C: u32>(g: [[i32; C]; R], k: u32) -> [i32; C] { [g[0][j] for j in 0..g[k].len()] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const R: u32, const C: u32>(g: [[i32; C]; R]) -> [[i32; C]; R] { [[g[i][j] for j in 0..len(g[i])] for i in 0..R] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const R: u32, const C: u32>(g: [[i32; C]; R]) -> [[i32; C]; R] { [[g[i][j] for j in 0..g[i].len()] for i in 0..R] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> u32 { [[j for j in i..len(a)] for i in 0..len(a)][0][0] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> u32 { let mut s: u32 = 0; for i in 0..len(a) { let b = [j for j in i..a.len()]; s += b[0] }; s }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f(flag: bool) -> [u32; 2] { let mut s = b\"hi\"; if flag { s = b\"longer\" }; [i for i in 0..s.len()] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f(flag: bool) -> [u32; 2] { let mut s = b\"hi\"; if flag { s = b\"longer\" }; [i for i in 0..len(s)] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f() -> u32 { [[j for j in 0..len(row)] for row in [b\"hi\", b\"hello\"]][0][0] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn make(k: u32) -> [u32; 2] { [k, k] }\nconst fn f(k: u32) -> [u32; 2] { [i for i in 0..make(k).len()] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn make(k: u32) -> [u32; 2] { [k, k] }\nconst fn f(k: u32) -> [u32; 2] { [i for i in 0..len(make(k))] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f(k: u32) -> [u32; 2] { [i for i in 0..[k, 1].len()] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N], flag: bool) -> [u32; N] { [a[i] for i in 0..(if flag { a } else { a }).len()] }",
            "comprehension bound must have a constant value",
        ),
    ] {
        reject(decl, needle);
    }
    let struct_len = "edition \"2027\"\nstruct S { x: u32 }\nconst fn f(s: S) -> [u32; 1] { [i for i in 0..s.len()] }\nout: u32\nimpl S { const fn len(self) -> u32 { self.x } }\nfn main() {}\n";
    let errors = parse_checked(struct_len).expect_err(struct_len);
    assert!(
        errors.iter().any(|e| e.code == Code::InvalidConst
            && e.message
                .contains("comprehension bound must have a constant value")),
        "{errors:?}"
    );
}

#[test]
fn scalar_types_strides_bounds_and_specialization_limits_rejected() {
    for (decl, needle) in [
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u8; N] { [i for i in (0 as u8)..a.len()] }",
            "mismatch",
        ),
        (
            "const fn f(a: [u32; 300]) -> [u8; 4] { [i for i in (0 as u8)..len(a)] }",
            "outside the scalar type range",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [i for i in (-1)..a.len()] }",
            "outside the scalar type range",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [i for i in 4294967296..a.len()] }",
            "outside the scalar type range",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [bool; 1] { [b for b in (len(a) == 0)..(a.len() == 0)] }",
            "integer bounds",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [bool; 1] { [b for b in ((len(a) == 0)..=(a.len() == 0)).step_by(1)] }",
            "integer bounds",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [i for i in (0..len(a)).step_by(len(a))] }",
            "step_by stride must not depend on locals",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [i for i in (0..a.len()).step_by(a.len())] }",
            "step_by stride must not depend on locals",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [i for i in (0..len(a)).step_by(0)] }",
            "positive constant integer",
        ),
        (
            "const fn f<const R: u32, const C: u32>(g: [[u32; C]; R]) -> [u32; C] { [g[0][j] for j in 0..len(g[-1])] }",
            "out of bounds",
        ),
        (
            "const fn f(g: [[u32; 3]; 2]) -> [u32; 3] { [g[0][j] for j in 0..g[2].len()] }",
            "out of bounds",
        ),
        (
            "const fn f(g: [[u32; 3]; 2]) -> [u32; 3] { [g[0][j] for j in 0..g[g.len()].len()] }",
            "out of bounds",
        ),
        (
            "const fn f(g: [[u32; 3]; 2]) -> [u32; 3] { [g[0][j] for j in 0..len(g[len(g)])] }",
            "out of bounds",
        ),
        (
            "const fn f<const N: u32, const K: u32, const P: u32, const S: u32>(x: [i32; N]) -> [i32; 1] { let frames = x.windows::<K>(); [frames[i][0] for i in (P..len(frames)).step_by(S)] }\nconst X = f::<4, 6, 0, 1>([1, 2, 3, 4])",
            "longer than the array length",
        ),
        (
            "const fn f<const N: u32, const K: u32, const P: u32, const S: u32>(x: [i32; N]) -> [i32; 1] { let frames = x.windows::<K>(); [frames[i][0] for i in (P..len(frames)).step_by(S)] }\nconst X = f::<6, 3, 4, 1>([1, 2, 3, 4, 5, 6])",
            "1..=1024 elements",
        ),
        (
            "const fn f<const N: u32, const K: u32, const P: u32, const S: u32>(x: [i32; N]) -> [i32; 1] { let frames = x.windows::<K>(); [frames[i][0] for i in (P..frames.len()).step_by(S)] }\nconst X = f::<6, 3, 0, 0>([1, 2, 3, 4, 5, 6])",
            "positive constant integer",
        ),
        (
            "const fn f<const N: u32, const K: u32, const P: u32, const S: u32>(x: [i32; N]) -> [i32; 2] { let frames = x.windows::<K>(); [frames[i][0] for i in (P..len(frames)).step_by(S)] }\nconst fn dead() -> [i32; 2] { if false { return f::<6, 3, 0, 1>([1, 2, 3, 4, 5, 6]) }; [0, 0] }",
            "length mismatch",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> u32 { [i for i in 0..(len(a) * 1000)].len() }\nconst X = f([1, 2])",
            "1..=1024 elements",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> u32 { [(i, i) for i in 0..a.len()][0].0 }\nconst X = f([0; 600])",
            "1024 scalar leaves",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u8; N] { [i for i in (0 as u8)..len(a)] }\nconst X = f([0; 300])",
            "outside the scalar type range",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 4] { [a[i] for i in 0..a.take::<4>().len()] }\nconst X = f([1, 2])",
            "out of bounds",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [i for i in (1 / 0)..len(a)] }",
            "division or remainder by zero",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [i for i in len(a)..(1 / 0)] }",
            "division or remainder by zero",
        ),
    ] {
        reject(decl, needle);
    }
}
