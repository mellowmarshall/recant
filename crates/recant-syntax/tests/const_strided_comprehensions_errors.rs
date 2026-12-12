#![doc = "Const-generic strided comprehension diagnostics and specialization limits."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn accept(decls: &str) {
    let source = format!("edition \"2027\"\n{decls}\nout: u32\nfn main() {{}}\n");
    parse_checked(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
}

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
fn unused_generic_functions_preserve_element_type_and_binding_checks() {
    for (decl, needle) in [
        (
            "const fn f<const N: u32, const M: u32>(a: [u32; N]) -> [bool; M] { [x for x in a.step_by(2)] }",
            "mismatch",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [bool; 4] { [x for x in a.step_by(2)] }",
            "mismatch",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u8; (N + 1) / 2] { [x for x in a.step_by(2)] }",
            "mismatch",
        ),
        (
            "const fn f<const N: u32>() -> [bool; (N + 1) / 2] { [i for i in (0..N).step_by(2)] }",
            "mismatch",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> u32 { [x for x in a.step_by(2)] }",
            "scalar",
        ),
        (
            "const fn f<const N: u32, const M: u32>(a: [u32; N]) -> [[u32; M]; M] { [x for x in a.step_by(2)] }",
            "mismatch",
        ),
        (
            "const fn f<const R: u32, const C: u32, const M: u32>(g: [[u32; C]; R]) -> [u32; M] { [[x for x in row.step_by(2)] for row in g.step_by(2)] }",
            "scalar",
        ),
        (
            "const fn f<const R: u32, const M: u32>(g: [[u32; 3]; R]) -> [[u32; 2]; M] { [row for row in g.step_by(2)] }",
            "length mismatch",
        ),
        (
            "const fn f<const C: u32, const M: u32>(g: [[u32; C]; 4]) -> [[u32; M]; 5] { [[x for x in row.step_by(2)] for row in g] }",
            "length mismatch",
        ),
        (
            "const fn f<const N: u32>(a: [bool; N]) -> bool { let b = [x for x in a.step_by(2)]; b.sum() }",
            "integer array",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> bool { let b = [x for x in a.step_by(2)]; b[0] }",
            "mismatch",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> u32 { let b = [x for x in a.step_by(2)]; b[0].missing }",
            "record",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> u32 { let b = [x for x in a.step_by(2)]; let mut s: u32 = 0; for (p, q) in b { s += p + q }; s }",
            "tuple or struct",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> u32 { let b = [x for x in a.step_by(2)]; b[-1] }",
            "out of bounds",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N], flags: [bool; N]) -> u32 { [x for x in a.step_by(2)].concat(flags).len() }",
            "same element type",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> u32 { let mut b = [x for x in a.step_by(2)]; b[0] = true; b[0] }",
            "mismatch",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N], flags: [bool; N]) -> u32 { let c = if true { [x for x in a.step_by(2)] } else { [x for x in flags.step_by(2)] }; c.len() }",
            "mismatch",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> bool { [x for x in a.step_by(2)] == 5 }",
            "aggregate",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> u32 { [x for x in a.step_by(2)] + 1 }",
            "aggregate",
        ),
        (
            "const fn take_bools<const K: u32>(bs: [bool; K]) -> bool { bs[0] }\nconst fn f<const N: u32>(a: [u32; N]) -> bool { take_bools([x for x in a.step_by(2)]) }",
            "mismatch",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> u32 { u32::from_le_bytes([x for x in a.step_by(2)]) }",
            "from_le_bytes",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> u32 { [x for mut x in a.step_by(2)][0] }",
            "cannot be mut",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> u32 { [N for N in a.step_by(2)][0] }",
            "shadows",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> u32 { [a for a in (0..N).step_by(2)][0] }",
            "shadows",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> u32 { let x = 1; [x for x in a.step_by(2)][0] }",
            "shadows",
        ),
        (
            "const fn f<const N: u32>(ps: [(u32, u32); N]) -> u32 { [x for (x, x) in ps.step_by(2)][0] }",
            "shadows",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> u32 { [x for (x, y) in a.step_by(2)][0] }",
            "tuple or struct",
        ),
        (
            "struct Point { x: u32, y: u32 }\nconst fn f<const N: u32>(ps: [Point; N]) -> u32 { [x for Point { x } in ps.step_by(2)][0] }",
            "missing struct pattern field",
        ),
        (
            "struct Point { x: u32, y: u32 }\nconst fn f<const N: u32>(ps: [Point; N]) -> u32 { [x for Point { x, z } in ps.step_by(2)][0] }",
            "unknown struct pattern field",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> u32 { [x + true for x in a.step_by(2)][0] }",
            "mismatch",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> u32 { [missing for x in a.step_by(2)][0] }",
            "not a constant or local",
        ),
        (
            "const fn f<const R: u32, const C: u32>(g: [[u32; C]; R]) -> u32 { [[x for x in x.step_by(2)] for x in g.step_by(2)][0][0] }",
            "shadows",
        ),
        (
            "const fn f<const N: u32, const M: u32>(a: [u32; N]) -> [u32; M] { [x for x in a] }",
            "mismatch",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> u32 { let b = [([0; 600], [0; 600]) for _ in a.step_by(2)]; b[0].0[0] }",
            "1024 scalar leaves",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> u32 { let [(p, q)] = [x for x in a.step_by(2)]; p + q }",
            "tuple pattern requires a tuple",
        ),
    ] {
        reject(decl, needle);
    }
    let bad_impl = "edition \"2027\"\nstruct Buf<const N: u32> { data: [u32; N] }\nimpl<const N: u32> Buf<N> { const fn bad(self) -> [bool; (N + 1) / 2] { [x for x in self.data.step_by(2)] } }\nfn main() {}\n";
    let errors = parse_checked(bad_impl).expect_err(bad_impl);
    assert!(
        errors
            .iter()
            .any(|e| e.code == Code::InvalidConst && e.message.contains("mismatch")),
        "{errors:?}"
    );
}

#[test]
fn unused_generic_functions_keep_element_types_through_combinators() {
    for (decl, needle) in [
        (
            "const fn other<const N: u32>(bank: [i32; N]) -> [bool; N] { [v for v in [u for u in bank.step_by(2)].repeat::<2>()] }",
            "mismatch",
        ),
        (
            "const fn other<const N: u32>(bank: [i32; N]) -> [bool; N] { [v for v in [u for u in bank.step_by(2)].concat(bank)] }",
            "mismatch",
        ),
        (
            "const fn other<const N: u32>(bank: [i32; N]) -> [bool; N] { [v for v in [u for u in bank.step_by(2)].concat([1, 2])] }",
            "mismatch",
        ),
        (
            "const fn other<const N: u32>(bank: [i32; N]) -> [bool; N] { [v for v in [1, 2].concat([u for u in bank.step_by(2)])] }",
            "mismatch",
        ),
        (
            "const fn other<const N: u32>(bank: [i32; N]) -> i32 { [u for u in bank.step_by(2)].zip([1, 2])[0] }",
            "scalar",
        ),
        (
            "const fn other<const N: u32>(bank: [i32; N]) -> i32 { [1, 2].zip([u for u in bank.step_by(2)])[0] }",
            "scalar",
        ),
        (
            "const fn other<const N: u32>(bank: [i32; N]) -> [i32; 2] { [p for p in [u for u in bank.step_by(2)].zip([1, 2])] }",
            "scalar",
        ),
        (
            "const fn other<const N: u32>(bank: [i32; N]) -> [bool; N] { [v for v in [u for u in bank.step_by(2)].skip::<1>()] }",
            "mismatch",
        ),
        (
            "const fn other<const N: u32>(bank: [i32; N]) -> [bool; N] { [w[0] for w in [u for u in bank.step_by(2)].chunks::<2>()] }",
            "mismatch",
        ),
        (
            "const fn other<const N: u32>(bank: [i32; N]) -> [bool; N] { [w[0] for w in [u for u in bank.step_by(2)].windows::<2>()] }",
            "mismatch",
        ),
        (
            "const fn other<const N: u32>(bank: [i32; N]) -> i32 { [u for u in bank.step_by(2)].chunks::<0>()[0][0] }",
            "at least 1",
        ),
        (
            "const fn other<const N: u32>(bank: [i32; N]) -> i32 { [u for u in bank.step_by(2)].windows::<0>()[0][0] }",
            "at least 1",
        ),
        (
            "const fn other<const R: u32, const C: u32>(g: [[i32; C]; R]) -> [bool; R] { [v for v in [[u for u in row.step_by(2)] for row in g.step_by(2)].flatten()] }",
            "mismatch",
        ),
        (
            "const fn other<const N: u32>(bank: [i32; N]) -> i32 { [u for u in bank.step_by(2)].flatten()[0] }",
            "two-dimensional",
        ),
        (
            "const fn other<const N: u32>(bank: [i32; N]) -> i32 { [u for u in bank.step_by(2)].split_at::<1>() }",
            "scalar",
        ),
        (
            "const fn other<const N: u32>(bank: [i32; N]) -> i32 { [u for u in bank.step_by(2)].split_first() }",
            "scalar",
        ),
        (
            "const fn other<const N: u32>(bank: [i32; N]) -> [bool; N] { [u for u in bank.step_by(2)].split_last().0 }",
            "mismatch",
        ),
    ] {
        reject(decl, needle);
    }
}

#[test]
fn unused_generic_functions_reject_invalid_strides_and_ranges() {
    for (decl, needle) in [
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [x for x in a.step_by(0)] }",
            "positive constant integer",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [x for x in a.step_by(-1)] }",
            "positive constant integer",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [x for x in a.step_by(1 - 1)] }",
            "positive constant integer",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [x for x in a.step_by(true)] }",
            "positive constant integer",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [x for x in a.step_by(N == 0)] }",
            "positive constant integer",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [x for x in a.step_by(1 / 0)] }",
            "division or remainder by zero",
        ),
        (
            "const fn f<const N: u32>() -> [u32; 1] { [i for i in (0..N).step_by(0)] }",
            "positive constant integer",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N], k: u32) -> [u32; 1] { [x for x in a.step_by(k)] }",
            "step_by stride must not depend on locals",
        ),
        (
            "const fn f<const N: u32>(k: u32) -> [u32; 1] { [i for i in (0..N).step_by(k)] }",
            "step_by stride must not depend on locals",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { let s = 2; [x for x in a.step_by(s)] }",
            "step_by stride must not depend on locals",
        ),
        (
            "const K = 2\nconst fn f<const N: u32>(a: [u32; N], K: u32) -> [u32; 1] { [x for x in a.step_by(K)] }",
            "step_by stride must not depend on locals",
        ),
        (
            "const K = 2\nconst fn f<const N: u32>(a: [u32; N], K: u32) -> [u32; 1] { [x for x in a.step_by(if true { K } else { 1 })] }",
            "step_by stride must not depend on locals",
        ),
        (
            "const K = 2\nconst fn f<const N: u32>(a: [u32; N], K: u32) -> [u32; 1] { [x for x in a.step_by([K][0])] }",
            "step_by stride must not depend on locals",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [x for x in a.step_by(a[0])] }",
            "step_by stride must not depend on locals",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [x for x in a.step_by(a.len())] }",
            "step_by stride must not depend on locals",
        ),
        (
            "const fn f<const R: u32, const C: u32>(g: [[u32; C]; R]) -> u32 { [[v for v in g[i].step_by(i + 1)] for i in 0..R][0][0] }",
            "step_by stride must not depend on locals",
        ),
        (
            "const fn f<const N: u32>(k: u32) -> [u32; 1] { [i for i in (k..N).step_by(2)] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const N: u32>() -> [u32; 1] { [i for i in (-1..N).step_by(2)] }",
            "outside the scalar type range",
        ),
        (
            "const fn f<const N: u32, const M: u32>() -> [u32; M] { [i for i in 0..N] }",
            "mismatch",
        ),
        (
            "const fn f<const S: u32>() -> [u32; 1] { [i for i in (0..0).step_by(S)] }",
            "1..=1024 elements",
        ),
        (
            "const fn f<const S: u32>() -> [u32; 1] { [i for i in (5..3).step_by(S)] }",
            "1..=1024 elements",
        ),
        (
            "const fn f() -> [bool; 1] { [b for b in (false..true).step_by(1)] }",
            "integer bounds",
        ),
    ] {
        reject(decl, needle);
    }
}

#[test]
fn specialization_enforces_exact_lengths_strides_bounds_and_limits() {
    for (decl, needle) in [
        (
            "const fn dec<const N: u32, const M: u32>(a: [u32; N]) -> [u32; M] { [x for x in a.step_by(2)] }\nconst X = dec::<5, 2>([1, 2, 3, 4, 5])",
            "length mismatch",
        ),
        (
            "const fn dec<const N: u32, const M: u32>(a: [u32; N]) -> [u32; M] { [x for x in a.step_by(2)] }\nconst X = dec::<5, 4>([1, 2, 3, 4, 5])",
            "length mismatch",
        ),
        (
            "const fn dec<const N: u32>(a: [u32; N]) -> [u32; N / 2] { [x for x in a.step_by(2)] }\nconst X = dec([1, 2, 3, 4, 5])",
            "length mismatch",
        ),
        (
            "const fn dec<const N: u32>(a: [u32; N]) -> [u32; 3] { [x for x in a.step_by(2)] }\nconst X = dec([1, 2, 3, 4, 5, 6, 7])",
            "length mismatch",
        ),
        (
            "const fn dec<const N: u32, const M: u32>(a: [u32; N]) -> [u32; M] { [x for x in a.step_by(2)] }\nconst fn unused_caller() -> [u32; 2] { if false { return dec::<5, 2>([1, 2, 3, 4, 5]) }; [0, 0] }",
            "length mismatch",
        ),
        (
            "const fn dec<const N: u32, const S: u32, const M: u32>(a: [u32; N]) -> [u32; M] { [x for x in a.step_by(S)] }\nconst X = dec::<5, 0, 1>([1, 2, 3, 4, 5])",
            "positive constant integer",
        ),
        (
            "const fn dec<const N: u32, const S: u32, const M: u32>(a: [u32; N]) -> [u32; M] { [x for x in a.step_by(S)] }\nconst fn unused_outer<const N: u32, const M: u32>(a: [u32; N]) -> [u32; M] { dec::<N, 0, M>(a) }",
            "positive constant integer",
        ),
        (
            "const fn dec<const N: u32>() -> [u32; 1] { [i for i in (0..N).step_by(2)] }\nconst X = dec::<0>()",
            "1..=1024 elements",
        ),
        (
            "const fn dec<const N: u32>() -> u32 { [i for i in (0..N).step_by(2)].len() }\nconst X = dec::<2049>()",
            "1..=1024 elements",
        ),
        (
            "const fn dec<const N: u32>() -> u32 { [i for i in (0..N).step_by(1)].len() }\nconst X = dec::<1025>()",
            "1..=1024 elements",
        ),
        (
            "const fn dec<const N: u32>() -> u32 { [(i, i) for i in (0..N).step_by(2)][0].0 }\nconst X = dec::<1025>()",
            "1024 scalar leaves",
        ),
        (
            "const fn dec<const R: u32, const C: u32>() -> u32 { [[r + c for c in (0..C).step_by(2)] for r in (0..R).step_by(2)][0][0] }\nconst X = dec::<64, 66>()",
            "1024 scalar leaves",
        ),
        (
            "const fn dec<const R: u32, const C: u32, const OR: u32, const OC: u32>(g: [[u32; C]; R]) -> [[u32; OC]; OR] { [[x for x in row.step_by(2)] for row in g.step_by(2)] }\nconst X = dec::<3, 5, 2, 2>([[1, 2, 3, 4, 5], [6, 7, 8, 9, 10], [11, 12, 13, 14, 15]])",
            "length mismatch",
        ),
        (
            "const fn peek<const N: u32>(a: [u32; N]) -> u32 { let b = [x for x in a.step_by(2)]; if false { return b[3] }; b[0] }\nconst X = peek([1, 2, 3, 4, 5, 6])",
            "out of bounds",
        ),
        (
            "const fn branch<const N: u32>(a: [u32; N]) -> u32 { let b = if false { [x for x in a.step_by(2)] } else { [1, 2] }; b[0] }\nconst X = branch([1, 2, 3, 4, 5, 6])",
            "length mismatch",
        ),
        (
            "const fn dec<const N: u32>(a: [u32; N]) -> u32 { if false { let bad: [u32; 2] = [x for x in a.step_by(2)]; return bad[0] }; a[0] }\nconst X = dec([1, 2, 3, 4, 5, 6])",
            "length mismatch",
        ),
        (
            "const fn twice(s: u32) -> u32 { s * 2 }\nconst fn dec<const N: u32, const S: u32, const M: u32>(a: [u32; N]) -> [u32; M] { [x for x in a.step_by(twice(S))] }\nconst X = dec::<4, 0, 1>([1, 2, 3, 4])",
            "positive constant integer",
        ),
        (
            "const fn dec<const N: u32>(a: [u32; N]) -> u32 { let [x, y] = [v for v in a.step_by(2)]; x + y }\nconst X = dec([1, 2, 3, 4, 5])",
            "array pattern binds 2 elements but the array has 3",
        ),
        (
            "const fn dec<const N: u32>(a: [u32; N]) -> [u32; N] { [x for x in a.step_by(2)] }\nconst X = dec([1, 2])",
            "length mismatch",
        ),
        (
            "const fn off<const N: u32>() -> [u32; 1] { [i for i in (1..N).step_by(2)] }\nconst X = off::<1>()",
            "1..=1024 elements",
        ),
        (
            "const fn off<const N: u32>() -> [u32; 1] { [i for i in (1..N).step_by(2)] }\nconst X = off::<4>()",
            "length mismatch",
        ),
        (
            "const fn inc<const N: u32>() -> [u32; 1] { [i for i in (0..=N).step_by(2)] }\nconst X = inc::<2>()",
            "length mismatch",
        ),
        (
            "const fn tail<const N: u32>() -> [u32; 1] { [i for i in (N..10).step_by(2)] }\nconst X = tail::<10>()",
            "1..=1024 elements",
        ),
        (
            "const fn tail<const N: u32>() -> [u32; 1] { [i for i in (N..10).step_by(2)] }\nconst X = tail::<6>()",
            "length mismatch",
        ),
    ] {
        reject(decl, needle);
    }
    accept(
        r#"
const fn big_range<const N: u32>() -> u32 { [i for i in (0..N).step_by(2)].len() }
const fn big_pairs<const N: u32>() -> u32 { [(i, i) for i in (0..N).step_by(2)].len() }
const fn big_grid<const R: u32, const C: u32>() -> u32 { [[r + c for c in (0..C).step_by(2)] for r in (0..R).step_by(2)][0].len() }
const fn peek<const N: u32>(a: [u32; N]) -> u32 { let b = [x for x in a.step_by(2)]; if false { return b[3] }; b[0] }
const assert big_range::<2048>() == 1024
const assert big_pairs::<1024>() == 512
const assert big_grid::<64, 64>() == 32
const assert peek([1, 2, 3, 4, 5, 6, 7]) == 1
"#,
    );
}
