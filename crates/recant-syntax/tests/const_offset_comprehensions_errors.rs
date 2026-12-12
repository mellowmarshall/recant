#![doc = "Diagnostics and limits for const-generic offset and inclusive range comprehensions."]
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
fn unused_offset_comprehensions_keep_type_binding_and_exact_zero_n_checks() {
    for (decl, needle) in [
        (
            "const fn f<const N: u32, const M: u32>() -> [u32; M] { [i for i in 0..N] }",
            "mismatch",
        ),
        (
            "const fn f<const N: u32, const M: u32>() -> [u32; M] { [i for i in (0..N).rev()] }",
            "mismatch",
        ),
        (
            "const fn f<const N: u32>() -> [u32; 4] { [i for i in 0..N] }",
            "mismatch",
        ),
        (
            "const fn dot<const K: u32>(a: [u32; K], b: [u32; K]) -> u32 { a[0] + b[0] }\nconst fn f<const N: u32, const M: u32>() -> u32 { dot([i for i in 0..N], [i for i in 0..M]) }",
            "conflicting inferred",
        ),
        (
            "const fn f<const N: u32, const P: u32, const S: u32>(b: [i32; N]) -> [bool; (N - P + S - 1) / S] { [b[i] for i in (P..N).step_by(S)] }",
            "mismatch",
        ),
        (
            "const fn f<const P: u32, const N: u32>() -> [i32; N] { [i for i in P..N] }",
            "mismatch",
        ),
        (
            "const fn f<const P: u32, const N: u32>() -> [u32; N] { [i for i in (P as i32)..=(N as i32)] }",
            "mismatch",
        ),
        (
            "const fn f<const N: u32>() -> [bool; 4] { [i for i in 1..N] }",
            "mismatch",
        ),
        (
            "const fn f<const P: u32>() -> u32 { [i for i in P..10] }",
            "scalar",
        ),
        (
            "const fn f<const P: u32, const N: u32>() -> [u32; 1] { [i for i in (P as i32)..N] }",
            "mismatch",
        ),
        (
            "const fn f<const P: u32, const N: u32>() -> [u32; 1] { [i for i in P..(N as u64)] }",
            "mismatch",
        ),
        (
            "const fn f<const N: u32>() -> [u32; 1] { [i for i in false..N] }",
            "mismatch",
        ),
        (
            "const fn f<const P: u32>() -> [u32; 1] { [i for i in P..true] }",
            "mismatch",
        ),
        (
            "const fn f<const P: u32, const N: u32>() -> [bool; 1] { [b for b in (P == 0)..(N == 0)] }",
            "integer bounds",
        ),
        (
            "const fn f<const N: u32>() -> [bool; 1] { [b for b in false..(N == 0)] }",
            "integer bounds",
        ),
        (
            "const fn f<const P: u32, const N: u32>() -> [bool; 1] { [b for b in ((P == 0)..=(N == 0)).step_by(1)] }",
            "integer bounds",
        ),
        (
            "const fn f<const N: u32>() -> [u32; 1] { [i for i in [1, 2]..N] }",
            "scalar",
        ),
        (
            "const fn f<const N: u32>() -> [u32; 1] { [i for i in (-1)..N] }",
            "outside the scalar type range",
        ),
        (
            "const fn f<const P: u32>() -> [u32; 1] { [i for i in P..(-1)] }",
            "outside the scalar type range",
        ),
        (
            "const fn f<const N: u32>() -> [u32; 1] { [i for i in 4294967296..N] }",
            "outside the scalar type range",
        ),
        (
            "const fn f<const P: u32>() -> [u32; 1] { [i for i in P..4294967296] }",
            "outside the scalar type range",
        ),
        (
            "const fn f<const N: u32>() -> [i8; 1] { [i for i in 128..=(N as i8)] }",
            "outside the scalar type range",
        ),
        (
            "const fn f<const N: u32>() -> [i8; 1] { [i for i in (-129)..=(N as i8)] }",
            "outside the scalar type range",
        ),
        (
            "const fn f<const N: u32>() -> [u32; 1] { [i for i in (1 / 0)..N] }",
            "division or remainder by zero",
        ),
        (
            "const fn f<const P: u32>() -> [u32; 1] { [i for i in P..(1 / 0)] }",
            "division or remainder by zero",
        ),
        (
            "const fn f<const P: u32, const N: u32>() -> u32 { [i for mut i in P..N][0] }",
            "cannot be mut",
        ),
        (
            "const fn f<const P: u32, const N: u32>() -> u32 { [P for P in P..N][0] }",
            "shadows",
        ),
        (
            "const fn f<const P: u32, const N: u32>() -> u32 { [a for (a, b) in P..N][0] }",
            "tuple or struct",
        ),
        (
            "const fn f<const P: u32, const N: u32>() -> u32 { let b = [([0; 600], [0; 600]) for _ in P..N]; b[0].0[0] }",
            "1024 scalar leaves",
        ),
        (
            "const fn f<const S: u32>() -> [u32; 1] { [i for i in (5..=3).step_by(S)] }",
            "1..=1024 elements",
        ),
        (
            "const fn f<const S: u32>() -> [u32; 1] { [i for i in (1..1).step_by(S)] }",
            "1..=1024 elements",
        ),
    ] {
        reject(decl, needle);
    }
}

#[test]
fn unused_offset_comprehensions_reject_nonconstant_params_and_locals() {
    for (decl, needle) in [
        (
            "const fn f<const N: u32>(k: u32) -> [u32; 1] { [i for i in k..N] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const P: u32>(k: u32) -> [u32; 1] { [i for i in P..k] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const P: u32, const N: u32>(k: u32) -> [u32; 1] { [i for i in (k + P)..N] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const P: u32, const N: u32>(k: u32) -> [u32; 1] { [i for i in P..(N + k)] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const P: u32, const N: u32>(k: u32) -> [u32; 1] { [i for i in (if true { k } else { P })..N] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const K: u32 = 1\nconst fn f<const N: u32>(K: u32) -> [u32; 1] { [i for i in K..N] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [i for i in a[0]..N] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [i for i in 0..len(a)] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const N: u32>(a: [u32; N]) -> [u32; 1] { [i for i in 0..a.len()] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const N: u32>() -> [u32; 1] { let mut p: u32 = 1; p += 1; [i for i in p..N] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const P: u32, const N: u32>() -> [u32; 1] { let p: u32 = P; [i for i in p..N] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const P: u32, const N: u32>() -> u32 { [[j for j in i..N] for i in P..N][0][0] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn f<const N: u32>() -> u32 { let mut p: u32 = 1; for _ in 0..2 { let a = [i for i in p..N]; p += a[0] }; p }",
            "comprehension bound must have a constant value",
        ),
    ] {
        reject(decl, needle);
    }
}

#[test]
fn specialization_enforces_empty_mismatch_bounds_overflow_and_limits() {
    for (decl, needle) in [
        (
            "const fn f<const P: u32, const N: u32>() -> u32 { [i for i in P..N].len() }\nconst X = f::<5, 5>()",
            "1..=1024 elements",
        ),
        (
            "const fn f<const P: u32, const N: u32>() -> u32 { [i for i in P..N].len() }\nconst X = f::<6, 5>()",
            "1..=1024 elements",
        ),
        (
            "const fn f<const P: u32, const N: u32>() -> u32 { [i for i in P..=N].len() }\nconst X = f::<6, 5>()",
            "1..=1024 elements",
        ),
        (
            "const fn f<const P: u32, const N: u32>() -> u32 { [i for i in P..=N].len() }\nconst X = f::<4294967295, 4294967294>()",
            "1..=1024 elements",
        ),
        (
            "const fn f<const P: u32, const N: u32>() -> u32 { [i for i in P..=(N - 1)].len() }\nconst X = f::<0, 0>()",
            "1..=1024 elements",
        ),
        (
            "const fn f<const P: u32, const N: u32>() -> u32 { [i for i in P..=N].len() }\nconst X = f::<0, 4294967295>()",
            "1..=1024 elements",
        ),
        (
            "const fn f<const P: u32, const N: u32>() -> u32 { [i for i in P..N].len() }\nconst X = f::<1, 1026>()",
            "1..=1024 elements",
        ),
        (
            "const fn f<const P: u32, const N: u32, const S: u32>() -> u32 { [i for i in (P..N).step_by(S)].len() }\nconst X = f::<1, 2050, 2>()",
            "1..=1024 elements",
        ),
        (
            "const fn f<const P: u32, const Q: u32, const S: u32>() -> u32 { [i for i in (P..=Q).step_by(S)].len() }\nconst X = f::<1, 2049, 2>()",
            "1..=1024 elements",
        ),
        (
            "const fn f<const P: u32, const N: u32>() -> u32 { [(i, i) for i in (P..N).step_by(2)][0].0 }\nconst X = f::<1, 1027>()",
            "1024 scalar leaves",
        ),
        (
            "const fn f<const P: u32, const N: u32, const M: u32>() -> [u32; M] { [i for i in (P..N).step_by(3)] }\nconst X = f::<1, 16, 6>()",
            "length mismatch",
        ),
        (
            "const fn f<const P: u32, const N: u32, const M: u32>() -> [u32; M] { [i for i in (P..N).step_by(3)] }\nconst fn unused_caller() -> [u32; 6] { if false { return f::<1, 16, 6>() }; [0; 6] }",
            "length mismatch",
        ),
        (
            "const fn f<const P: u32, const N: u32, const M: u32>() -> [u32; M] { [i for i in (P..N).step_by(2)] }\nconst fn unused_outer<const M: u32>() -> [u32; M] { f::<5, 3, M>() }",
            "1..=1024 elements",
        ),
        (
            "const fn f<const N: u32, const P: u32, const S: u32>(bank: [i32; N]) -> [i32; 6] { [bank[i] for i in (P..=N).step_by(S)] }\nconst X = f::<16, 1, 3>([0; 16])",
            "out of bounds",
        ),
        (
            "const fn f<const P: u32, const N: u32, const S: u32>() -> [u32; 1] { [i for i in (P..N).step_by(S)] }\nconst X = f::<1, 10, 0>()",
            "positive constant integer",
        ),
        (
            "const fn dot<const K: u32>(a: [u32; K], b: [u32; K]) -> u32 { a[0] + b[0] }\nconst fn f<const P: u32, const N: u32>() -> u32 { dot([i for i in P..N], [i for i in 1..N]) }\nconst X = f::<2, 5>()",
            "conflicting inferred",
        ),
        (
            "const fn f<const P: u32, const N: u32>() -> u32 { let [a, b] = [i for i in P..N]; a + b }\nconst X = f::<1, 4>()",
            "array pattern binds 2 elements but the array has 3",
        ),
        (
            "const fn f<const P: u32, const N: u32>() -> u32 { let b = if false { [i for i in P..N] } else { [1, 2] }; b[0] }\nconst X = f::<1, 4>()",
            "length mismatch",
        ),
        (
            "const BIG: i32 = 0\nconst fn wide() -> u32 { let lo = -1 * 10000000000000000000 * 10000000000000000000; [i for i in lo..(-lo)].len() }\nconst X = wide()",
            "1..=1024 elements",
        ),
    ] {
        reject(decl, needle);
    }
}

#[test]
fn word_range_bounds_reject_out_of_width_values() {
    for (decl, needle) in [
        (
            "const LAST: word = 256\nconst fn f<const N: u32>() -> [u8; 2] { [i for i in (N as u8)..=LAST] }",
            "outside the scalar type range",
        ),
        (
            "const LAST: word = 256\nconst fn f<const N: u32>() -> [u8; 2] { [i for i in (N as u8)..LAST] }",
            "outside the scalar type range",
        ),
        (
            "const FIRST: word = 256\nconst fn f<const N: u32>() -> [u8; 2] { [i for i in FIRST..=(N as u8)] }",
            "outside the scalar type range",
        ),
        (
            "const FIRST: word = 256\nconst fn f<const N: u32>() -> [u8; 2] { [i for i in FIRST..(N as u8)] }",
            "outside the scalar type range",
        ),
        (
            "const LAST: word = 128\nconst fn f<const N: u32>() -> [i8; 2] { [i for i in (N as i8)..=LAST] }",
            "outside the scalar type range",
        ),
        (
            "const LAST: word = 128\nconst fn f<const N: u32>() -> [i8; 2] { [i for i in (N as i8)..LAST] }",
            "outside the scalar type range",
        ),
        (
            "const FIRST: word = 255\nconst fn f<const N: u32>() -> [i8; 2] { [i for i in FIRST..=(N as i8)] }",
            "outside the scalar type range",
        ),
        (
            "const FIRST: word = 128\nconst fn f<const N: u32>() -> [i8; 2] { [i for i in FIRST..(N as i8)] }",
            "outside the scalar type range",
        ),
        (
            "const LAST: word = 65536\nconst fn f<const N: u32>() -> [u16; 2] { [i for i in (N as u16)..=LAST] }",
            "outside the scalar type range",
        ),
        (
            "const LAST: word = 32768\nconst fn f<const N: u32>() -> [i16; 2] { [i for i in (N as i16)..=LAST] }",
            "outside the scalar type range",
        ),
        (
            "const LAST: word = 2147483648\nconst fn f<const N: u32>() -> [i32; 2] { [i for i in (N as i32)..=LAST] }",
            "outside the scalar type range",
        ),
        (
            "const LAST: word = 2\nconst fn f<const N: u32>() -> [bool; 2] { [b for b in (N == 0)..=LAST] }",
            "outside the scalar type range",
        ),
        (
            "const A: word = 200\nconst B: word = 56\nconst fn f<const N: u32>() -> [u8; 2] { [i for i in (N as u8)..=(A + B)] }",
            "outside the scalar type range",
        ),
        (
            "const A: word = 200\nconst fn f<const N: u32>() -> [u8; 2] { [i for i in (A + 56)..(N as u8)] }",
            "outside the scalar type range",
        ),
        (
            "const fn w() -> word { 256 }\nconst fn f<const N: u32>() -> [u8; 2] { [i for i in (N as u8)..=w()] }",
            "outside the scalar type range",
        ),
        (
            "const fn f<const N: u32>() -> [u8; 2] { let w: word = 256; [i for i in (N as u8)..=w] }",
            "outside the scalar type range",
        ),
        (
            "const fn f<const N: u32>() -> [u8; 2] { [i for i in ((N as u8)..=(256 as word)).rev().step_by(2)] }",
            "outside the scalar type range",
        ),
        (
            "const LAST: word = 256\nconst V: [u8; 2] = [i for i in (255 as u8)..=LAST]",
            "outside the scalar type range",
        ),
        (
            "const LAST: word = 256\nconst V = [i for i in (255 as u8)..=LAST]",
            "outside the scalar type range",
        ),
        (
            "const LAST: word = 256\nconst V = [i for i in (255 as u8)..LAST]",
            "outside the scalar type range",
        ),
        (
            "const FIRST: word = 256\nconst V = [i for i in FIRST..=(255 as u8)]",
            "outside the scalar type range",
        ),
        (
            "const LAST: word = 128\nconst V: [i8; 2] = [i for i in (127 as i8)..=LAST]",
            "outside the scalar type range",
        ),
        (
            "const LAST: word = 256\nconst fn f() -> [u8; 2] { [i for i in (255 as u8)..=LAST] }",
            "outside the scalar type range",
        ),
        (
            "const fn w<const K: u32>() -> word { K as word }\nconst fn f<const N: u32, const K: u32>() -> [u8; 2] { [i for i in (N as u8)..=w::<K>()] }\nconst V: [u8; 2] = f::<255, 256>()",
            "outside the scalar type range",
        ),
        (
            "const fn f<const N: u32, const K: u32>() -> [u8; 2] { [i for i in (K as word)..=(N as u8)] }\nconst V: [u8; 2] = f::<255, 256>()",
            "outside the scalar type range",
        ),
        (
            "const fn f<const N: u32, const K: u32>() -> [i8; 2] { [i for i in (N as i8)..=(K as word)] }\nconst fn dead() -> [i8; 2] { if false { return f::<127, 128>() }; [0; 2] }",
            "outside the scalar type range",
        ),
        (
            "const LAST: word = 256\nconst fn f<const N: u32>() -> u32 { let mut s: u32 = 0; for i in (N as u8)..=LAST { s += (i as u32) }; s }",
            "outside the scalar type range",
        ),
        (
            "const FIRST: word = 256\nconst fn f<const N: u32>() -> u32 { let mut s: u32 = 0; for i in FIRST..(N as u8) { s += (i as u32) }; s }",
            "outside the scalar type range",
        ),
        (
            "const LAST: word = 128\nconst fn f(n: i8) -> i32 { let mut s: i32 = 0; for i in n..=LAST { s += (i as i32) }; s }",
            "outside the scalar type range",
        ),
        (
            "const fn f<const N: u32, const K: u32>() -> u32 { let mut s: u32 = 0; for i in (N as u8)..=(K as word) { s += (i as u32) }; s }\nconst X: u32 = f::<255, 256>()",
            "outside the scalar type range",
        ),
        (
            "const fn f(lo: u8, hi: word) -> u32 { let mut s: u32 = 0; for i in lo..=hi { s += (i as u32) }; s }\nconst X: u32 = f(255, 256)",
            "outside the scalar type range",
        ),
        (
            "const fn f(lo: word, hi: i8) -> i32 { let mut s: i32 = 0; for i in lo..hi { s += (i as i32) }; s }\nconst X: i32 = f(128, 127)",
            "outside the scalar type range",
        ),
        (
            "const fn f() -> u32 { let mut s: u32 = 0; let mut hi: word = 256; for i in (255 as u8)..=hi { s += (i as u32) }; s }\nconst X: u32 = f()",
            "outside the scalar type range",
        ),
        (
            "const ZERO: word = 0\nconst fn f<const N: u32, const M: u32>() -> [u32; M] { [i for i in ZERO..N] }",
            "mismatch",
        ),
    ] {
        reject(decl, needle);
    }
}
