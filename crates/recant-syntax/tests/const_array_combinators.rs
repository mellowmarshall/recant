#![doc = "Edition 2027 constant array and byte-string combinators through the source compiler."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const TYPES: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nconst A: [u32; 4] = [1, 2, 3, 4]\nconst N8: [u8; 4] = [250, 251, 252, 253]\nconst W: [u64; 2] = [0x100000000, 2]\nconst S: [i16; 3] = [-1, 0, 1]\nconst F: [bool; 2] = [true, false]\nconst G: [[u8; 2]; 2] = [[1, 2], [3, 4]]\nconst PS: [Point; 2] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]\nconst TS: [(u32, bool); 2] = [(1, true), (2, false)]\n";

fn source(declaration: &str, body: &str) -> String {
    format!("{TYPES}{declaration}\nout: u32\nfn main() {{\n  {body}\n}}\n")
}

fn accepted(declaration: &str, body: &str) {
    parse_checked(&source(declaration, body))
        .unwrap_or_else(|e| panic!("{declaration}\n{body}\n{e:?}"));
}

fn holds(assertions: &[&str]) {
    for assertion in assertions {
        accepted(&format!("const assert {assertion}"), "out += 1");
    }
}

fn rejected(declaration: &str, message: &str) {
    let errors = parse_checked(&source(declaration, "out += 1")).expect_err(declaration);
    assert!(
        errors
            .iter()
            .any(|e| e.code == Code::InvalidConst && e.message.contains(message)),
        "{declaration}\n{errors:?}"
    );
}

#[test]
fn concat_joins_arrays_and_byte_strings() {
    holds(&[
        "[1, 2].concat([3, 4]) == [1, 2, 3, 4] && A.concat([5]).len() == 5",
        "b\"\".concat(b\"ab\") == b\"ab\" && b\"ab\".concat(b\"\") == b\"ab\"",
        "b\"ab\".concat(b\"cd\") == b\"abcd\" && b\"\".concat(b\"\").len() == 0",
        "N8.concat([1, 2]).sum() == 241 && [1, 2].concat(N8).sum() == 241",
        "N8.concat(N8).len() == 8 && W.concat([3]).sum() == 0x100000005",
        "S.concat([-2]) == [-1, 0, 1, -2] && S.concat(S).sum() == 0",
        "F.concat([true]) == [true, false, true]",
        "G.concat([[5, 6]]) == [[1, 2], [3, 4], [5, 6]] && G.concat(G)[3][1] == 4",
        "PS.concat([Point { x: 5, y: 6 }])[2].y == 6 && PS.concat(PS).len() == 4",
        "TS.concat([(3, true)])[2].0 == 3 && TS.concat(TS)[3].1 == false",
        "[1, 2, 3].concat([4, 5]).slice::<1, 3>() == [2, 3, 4]",
    ]);
}

#[test]
fn slice_and_take_extract_checked_sub_ranges() {
    holds(&[
        "A.slice::<1, 2>() == [2, 3] && A.slice::<0, 4>() == A && A.slice::<3, 1>() == [4]",
        "A.take::<1>() == [1] && A.take::<4>() == A && [7, 8, 9].take::<2>() == [7, 8]",
        "b\"hello\".slice::<1, 3>() == b\"ell\" && b\"hello\".slice::<5, 0>() == b\"\"",
        "b\"hello\".take::<2>() == b\"he\" && b\"hello\".take::<0>() == b\"\"",
        "b\"hello\".slice::<2, 3>().reverse() == b\"oll\"",
        "N8.slice::<2, 2>().sum() == 249 && N8.take::<3>().last() == 252",
        "W.take::<1>()[0] == 0x100000000 && S.slice::<0, 2>() == [-1, 0]",
        "F.slice::<1, 1>() == [false] && G.slice::<1, 1>() == [[3, 4]]",
        "PS.slice::<1, 1>()[0].x == 3 && TS.take::<1>()[0].1",
        "A.slice::<1 + 1, 4 - 2>() == [3, 4] && A.take::<A.len() - 2>() == [1, 2]",
    ]);
}

#[test]
fn chunks_windows_and_flatten_reshape() {
    holds(&[
        "A.chunks::<2>() == [[1, 2], [3, 4]] && A.chunks::<4>() == [A] && A.chunks::<1>()[3] == [4]",
        "A.chunks::<2>().flatten() == A && A.chunks::<2>().flatten().reverse() == [4, 3, 2, 1]",
        "A.windows::<3>() == [[1, 2, 3], [2, 3, 4]] && A.windows::<4>() == [A]",
        "A.windows::<1>().len() == 4 && A.windows::<2>().len() == 3",
        "b\"abcd\".chunks::<2>() == [[97, 98], [99, 100]] && b\"abc\".windows::<2>()[1] == [98, 99]",
        "b\"abcd\".chunks::<2>().flatten().sum() == 138",
        "N8.chunks::<2>()[1].sum() == 249 && N8.windows::<2>()[0].sum() == 245",
        "G.flatten() == [1, 2, 3, 4] && G.flatten().sum() == 10 && G.chunks::<1>().flatten() == G",
        "[[1, 2], [3, 4], [5, 6]].flatten() == [1, 2, 3, 4, 5, 6]",
        "S.windows::<2>()[1] == [0, 1] && F.chunks::<1>() == [[true], [false]]",
        "PS.chunks::<1>()[1][0].y == 4 && PS.windows::<2>().flatten()[1].x == 3",
        "TS.chunks::<2>().flatten()[1].0 == 2",
        "[[[1, 2]], [[3, 4]]].flatten() == [[1, 2], [3, 4]]",
    ]);
}

#[test]
fn enumerate_and_zip_pair_elements() {
    holds(&[
        "A.enumerate()[1].0 == 1 && A.enumerate()[1].1 == 2 && A.enumerate().len() == 4",
        "A.enumerate() == [(0, 1), (1, 2), (2, 3), (3, 4)]",
        "b\"ab\".enumerate()[1].0 == 1 && b\"ab\".enumerate()[1].1 == 98",
        "A.zip(F.concat(F))[0].1 && A.zip(N8)[3].1 == 253 && A.zip(A)[2] == (3, 3)",
        "b\"ab\".zip(b\"cd\")[1] == (98, 100) && b\"ab\".zip([1, 2])[0].0 == 97",
        "[1, 2].zip(b\"ab\")[1].1 == 98 && PS.zip(TS)[1].0.y == 4 && PS.zip(TS)[0].1.1",
        "[x + i for (i, x) in A.enumerate()] == [1, 3, 5, 7]",
        "[a ^ b for (a, b) in A.zip([4, 3, 2, 1])] == [5, 1, 1, 5]",
        "[i + (x as u32) for (i, x) in b\"ab\".enumerate()] == [97, 99]",
        "[(a as u32) + (b as u32) for (a, b) in b\"ab\".zip(b\"cd\")] == [196, 198]",
        "[i for (i, _) in G.enumerate()] == [0, 1] && S.enumerate()[0].1 == -1",
        "[p.x + i for (i, p) in PS.enumerate()].sum() == 5",
        "[i * x for (i, (x, _)) in TS.enumerate()] == [0, 2]",
        "[x + y for (x, y) in A.take::<2>().zip(A.slice::<2, 2>())] == [4, 6]",
    ]);
}

#[test]
fn typed_constants_and_const_fn_bodies_use_combinators() {
    accepted(
        "const E: [(u32, u32); 3] = [10, 20, 30].enumerate()\nconst Z: [(u32, bool); 2] = [1, 2].zip([true, false])\nconst C: [[u8; 2]; 2] = N8.chunks::<2>()\nconst J: [u8; 6] = N8.concat([1, 2])\nconst B = b\"ab\".concat(b\"cd\")\nconst K: [i16; 2] = S.take::<2>()\nconst fn total(a: [u32; 4]) -> u32 {\n  let mut t = 0\n  for (i, x) in a.enumerate() { t += i * x }\n  for (x, y) in a.zip(a.reverse()) { t += x * y }\n  for w in a.windows::<2>() { t += w[1] - w[0] }\n  for [lo, hi] in a.chunks::<2>() { t += hi - lo }\n  let (i, x) = a.enumerate()[3]\n  t + i + x + a.take::<2>().concat(a.slice::<2, 2>()).sum()\n}\nconst assert E[2].1 == 30 && E[2].0 == 2 && Z[1].0 == 2 && !Z[1].1 && C[1][0] == 252\nconst assert J[5] == 2 && J.sum() == 241 && B == b\"abcd\" && K == [-1, 0]\nconst assert total(A) == 20 + 20 + 3 + 2 + 7 + 10",
        "out += E[1].1 + Z[0].0 + total(A)",
    );
}

#[test]
fn generic_const_fns_keep_symbolic_lengths() {
    accepted(
        "const fn head<const N: u32, const K: u32>(a: [u32; N]) -> [u32; K] { a.take::<K>() }\nconst fn mid<const N: u32>(a: [u32; N]) -> [u32; 2] { a.slice::<1, 2>() }\nconst fn dot<const N: u32>(a: [u32; N], b: [u32; N]) -> u32 {\n  let mut t = 0\n  for (x, y) in a.zip(b) { t += x * y }\n  for (i, x) in a.enumerate() { t += i * x }\n  for (x, y) in a.slice::<1, N - 1>().zip(a.take::<N - 1>()) { t += x - y }\n  for (i, pair) in a.chunks::<2>().enumerate() { t += i * pair[0] }\n  t\n}\nconst fn twice<const N: u32>(a: [u32; N]) -> [u32; N + N] { a.concat(a) }\nconst fn rows<const N: u32>(a: [[u32; N]; 2]) -> [u32; N + N] { a.flatten() }\nconst H: [u32; 2] = head::<4, 2>(A)\nconst assert H == [1, 2] && mid(A) == [2, 3] && dot(A, A) == 30 + 20 + 3 + 3\nconst assert twice([1, 2]) == [1, 2, 1, 2] && rows([[1, 2], [3, 4]]) == [1, 2, 3, 4]",
        "out += H[0]",
    );
    rejected(
        "const fn head<const N: u32, const K: u32>(a: [u32; N]) -> [u32; K] { a.take::<K>() }\nconst X = head::<4, 5>(A)",
        "`.take::<5>()` is out of bounds for length 4",
    );
}

#[test]
fn const_argument_and_argument_counts_are_checked() {
    for (declaration, message) in [
        (
            "const X = A.slice::<1>()",
            "built-in method `.slice` expects 2 const argument(s), found 1",
        ),
        (
            "const X = A.slice()",
            "built-in method `.slice` expects 2 const argument(s), found 0",
        ),
        (
            "const X = A.take()",
            "built-in method `.take` expects 1 const argument(s), found 0",
        ),
        (
            "const X = A.chunks::<1, 2>()",
            "built-in method `.chunks` expects 1 const argument(s), found 2",
        ),
        (
            "const X = A.windows()",
            "built-in method `.windows` expects 1 const argument(s), found 0",
        ),
        (
            "const X = A.take::<1>(2)",
            "built-in method `.take` expects 0 argument(s), found 1",
        ),
        (
            "const X = A.concat()",
            "built-in method `.concat` expects 1 argument(s), found 0",
        ),
        (
            "const X = A.zip(A, A)",
            "built-in method `.zip` expects 1 argument(s), found 2",
        ),
        (
            "const X = A.flatten::<1>()",
            "built-in method `.flatten` takes no const arguments",
        ),
        (
            "const X = A.enumerate::<1>()",
            "built-in method `.enumerate` takes no const arguments",
        ),
        (
            "const X = A.zip::<1>(A)",
            "built-in method `.zip` takes no const arguments",
        ),
        (
            "const X = A.concat::<1>(A)",
            "built-in method `.concat` takes no const arguments",
        ),
        (
            "const X = A.len::<1>()",
            "built-in method `.len` takes no const arguments",
        ),
        (
            "const FLAG: bool = true\nconst X = A.take::<FLAG>()",
            "expected a u32 const argument",
        ),
        (
            "const fn f(a: [u32; 4], k: u32) -> u32 { a.take::<k>()[0] }",
            "const fn argument must be constant",
        ),
    ] {
        rejected(declaration, message);
    }
}

#[test]
fn bounds_and_shapes_are_checked_without_overflow() {
    for (declaration, message) in [
        (
            "const X = A.slice::<4294967295, 1>()",
            "`.slice::<4294967295, 1>()` is out of bounds for length 4",
        ),
        (
            "const X = A.slice::<1, 4294967295>()",
            "is out of bounds for length 4",
        ),
        (
            "const X = A.slice::<4294967295, 4294967295>()",
            "is out of bounds for length 4",
        ),
        (
            "const X = b\"ab\".slice::<4294967295, 4294967295>()",
            "is out of bounds for length 2",
        ),
        (
            "const X = A.slice::<2, 3>()",
            "`.slice::<2, 3>()` is out of bounds for length 4",
        ),
        (
            "const X = A.slice::<5, 0>()",
            "is out of bounds for length 4",
        ),
        (
            "const X = A.take::<5>()",
            "`.take::<5>()` is out of bounds for length 4",
        ),
        (
            "const X = b\"ab\".take::<3>()",
            "`.take::<3>()` is out of bounds for length 2",
        ),
        (
            "const X = A.take::<0>()",
            "`.take()` would produce a zero-length array",
        ),
        (
            "const X = A.slice::<4, 0>()",
            "`.slice()` would produce a zero-length array",
        ),
        (
            "const X = A.chunks::<3>()",
            "`.chunks::<3>()` requires a length divisible by 3, found 4",
        ),
        (
            "const X = A.chunks::<0>()",
            "`.chunks::<0>()` requires a length of at least 1",
        ),
        (
            "const X = A.windows::<0>()",
            "`.windows::<0>()` requires a length of at least 1",
        ),
        (
            "const X = A.windows::<5>()",
            "`.windows::<5>()` is longer than the array length 4",
        ),
        (
            "const X = b\"abc\".chunks::<2>()",
            "requires a length divisible by 2, found 3",
        ),
        (
            "const X = b\"\".chunks::<1>()",
            "`.chunks()` cannot take an empty byte string",
        ),
        (
            "const X = b\"\".enumerate()",
            "`.enumerate()` cannot take an empty byte string",
        ),
        (
            "const X = b\"\".zip(b\"\")",
            "`.zip()` cannot take an empty byte string",
        ),
        (
            "const X = [0; 1024].windows::<512>()",
            "`.windows()` result exceeds 1024 scalar leaves",
        ),
        (
            "const X = [0; 1024].concat([0])",
            "`.concat()` result exceeds 1024 scalar leaves",
        ),
        (
            "const X = [0; 1024].enumerate()",
            "`.enumerate()` result exceeds 1024 scalar leaves",
        ),
    ] {
        rejected(declaration, message);
    }
}

#[test]
fn receivers_and_element_types_are_checked() {
    for (declaration, message) in [
        (
            "const X = A.flatten()",
            "`.flatten()` requires a two-dimensional array receiver",
        ),
        (
            "const X = b\"ab\".flatten()",
            "`.flatten()` requires a two-dimensional array receiver",
        ),
        (
            "const X = PS.flatten()",
            "`.flatten()` requires a two-dimensional array receiver",
        ),
        (
            "const X = 5.flatten()",
            "`.flatten()` requires a two-dimensional array receiver",
        ),
        (
            "const X = 5.take::<1>()",
            "`.take()` requires a constant array or byte string receiver",
        ),
        (
            "const X = F[0].enumerate()",
            "`.enumerate()` requires a constant array or byte string receiver",
        ),
        (
            "const X = A.concat(b\"ab\")",
            "`.concat()` cannot mix an array with a byte string",
        ),
        (
            "const X = b\"ab\".concat(A)",
            "`.concat()` cannot mix an array with a byte string",
        ),
        (
            "const X = A.concat(F)",
            "`.concat()` requires arrays of the same element type",
        ),
        (
            "const X = N8.concat(S)",
            "`.concat()` requires arrays of the same element type",
        ),
        (
            "const X = A.concat(PS)",
            "`.concat()` requires arrays of the same element type",
        ),
        (
            "const X = G.concat([[1, 2, 3]])",
            "`.concat()` requires arrays of the same element type",
        ),
        (
            "const X = A.concat(5)",
            "`.concat()` requires a constant array or byte string argument",
        ),
        (
            "const X = N8.concat([300])",
            "constant is outside the scalar type range",
        ),
        (
            "const X = A.zip([1, 2])",
            "cannot zip arrays of different lengths (4 vs 2)",
        ),
        (
            "const X = b\"abc\".zip(b\"ab\")",
            "cannot zip arrays of different lengths (3 vs 2)",
        ),
        (
            "const X = A.zip(5)",
            "`.zip()` requires a constant array or byte string argument",
        ),
        (
            "const X: [u32; 3] = A.take::<2>()",
            "constant array length mismatch",
        ),
        ("const X: [(u32, bool); 4] = A.enumerate()", "mismatch"),
    ] {
        rejected(declaration, message);
    }
}

#[test]
fn skip_stays_a_reserved_statement_keyword() {
    for declaration in [
        "const skip = 1",
        "const X = skip",
        "const X = A. skip::<1>()",
        "struct S { skip: u32 }",
    ] {
        let errors = parse_checked(&source(declaration, "out += 1")).unwrap_err();
        assert!(errors.iter().any(|e| e.code == Code::Syntax), "{errors:?}");
    }
    accepted("const X = A.skip::<1>()", "skip\n  out += 1");
    holds(&["A.slice::<1, A.len() - 1>() == [2, 3, 4] && A.skip::<1>() == [2, 3, 4]"]);
    let legacy = "const A: [u32; 2] = [1, 2]\nconst X = A.skip\nout: u32\nprocedure main\n  skip\n";
    let errors = parse_checked(legacy).unwrap_err();
    assert!(errors.iter().any(|e| e.code == Code::Syntax), "{errors:?}");
}

#[test]
fn edition_2026_sources_are_unaffected() {
    let source = "const A: [u32; 2] = [1, 2]\nconst X = A.take::<1>()\nout: u32\nprocedure main\n  out += 1\n";
    assert!(parse_checked(source).is_err());
}
