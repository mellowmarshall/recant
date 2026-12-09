#![doc = "Top-level typed array constants initialized from byte-string constants, array constants, rows built from them and rows read from a matrix constant, through the source compiler."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const LIB: &str = "edition \"2027\"\nconst S = b\"abc\"\nconst T = b\"ab\"\nconst ROW: [u32; 2] = [10, 20]\nconst M: [[u32; 2]; 2] = [[1, 2], [3, 4]]\n";

fn source(declarations: &str) -> String {
    format!("edition \"2027\"\n{declarations}\nout: u32\nfn main() {{\n  out += 1\n}}\n")
}

fn accepted(declarations: &str) {
    parse_checked(&source(declarations)).unwrap_or_else(|e| panic!("{declarations}\n{e:?}"));
}

fn imported(declarations: &str) -> Result<(), String> {
    let text =
        format!("edition \"2027\"\nimport \"lib.rc\" as lib\n{declarations}\nfn main() {{}}");
    let read = |path: &std::path::Path| -> std::io::Result<String> {
        if path.file_name().unwrap() == "lib.rc" {
            Ok(LIB.into())
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    };
    recant_syntax::contracts::parse_file_with(std::path::Path::new("main.rc"), &text, &read)
        .map(|_| ())
        .map_err(|e| format!("{declarations}\n{e:?}"))
}

fn rejected(declarations: &str, code: Code, message: &str) {
    let text = source(declarations);
    let errors = parse_checked(&text).expect_err(&text);
    assert!(
        errors
            .iter()
            .any(|e| e.code == code && e.message.contains(message)),
        "{text}\n{errors:?}"
    );
}

fn invalid(declarations: &str, message: &str) {
    rejected(declarations, Code::InvalidConst, message);
}

const LENGTH: &str = "constant array length mismatch";
const STRUCTURE: &str = "constant structural type mismatch";
const SCALAR: &str = "const fn scalar type mismatch";
const BOUNDS: &str = "constant index out of bounds";

#[test]
fn byte_string_constants_initialize_declared_u8_arrays() {
    accepted(
        "const S = b\"abc\"\nconst K: [u8; 3] = S\nconst assert K == [97, 98, 99] && K == b\"abc\" && K.len() == 3",
    );
    accepted(
        "const S = b\"ab\"\nconst G: [[u8; 2]; 2] = [S, S]\nconst G2: [[u8; 2]; 2] = [S; 2]\nconst assert G == G2 && G == [b\"ab\", b\"ab\"] && G[1][0] == 97",
    );
    accepted(
        "const S = b\"ab\"\nconst MIX: [[u8; 2]; 2] = [S, [1, 2]]\nconst XIM: [[u8; 2]; 2] = [[1, 2], S]\nconst assert MIX == [[97, 98], [1, 2]] && XIM == [[1, 2], [97, 98]]",
    );
    accepted(
        "type Key = [u8; 3]\ntype Keys = [Key; 2]\nconst S = b\"abc\"\nconst K: Key = S\nconst KS: Keys = [S, K]\nconst assert K == b\"abc\" && KS[1] == K",
    );
}

#[test]
fn array_constants_initialize_the_same_declared_type() {
    accepted(
        "const A: [u8; 3] = [1, 2, 3]\nconst B: [u8; 3] = A\nconst assert B == A && B == [1, 2, 3]",
    );
    accepted(
        "const A: [i16; 2] = [-1, 2]\nconst B: [i16; 2] = A\nconst assert B == A && B[0] == -1 && B[1] == 2",
    );
    accepted(
        "const A: [u64; 2] = [0x100000000, 2]\nconst B: [u64; 2] = A\nconst assert B == A && B[0] == 0x100000000",
    );
    accepted(
        "const A: [i64; 2] = [-1, 5]\nconst B: [i64; 2] = A\nconst assert B == A && B[0] == -1",
    );
    accepted(
        "const A: [bool; 2] = [true, false]\nconst B: [bool; 2] = A\nconst assert B == A && B[0] && !B[1]",
    );
    accepted(
        "type Pair = [u32; 2]\nconst A: Pair = [1, 2]\nconst B: Pair = A\nconst C: [u32; 2] = B\nconst assert C == [1, 2]",
    );
}

#[test]
fn rows_and_repeats_build_nested_arrays() {
    accepted(
        "const ROW: [u32; 2] = [10, 20]\nconst MAT: [[u32; 2]; 2] = [ROW, ROW]\nconst MAT2: [[u32; 2]; 2] = [ROW; 2]\nconst assert MAT == MAT2 && MAT == [[10, 20], [10, 20]]",
    );
    accepted(
        "const ROW: [u32; 2] = [10, 20]\nconst A: [[u32; 2]; 2] = [ROW, [30, 40]]\nconst B: [[u32; 2]; 2] = [[30, 40], ROW]\nconst assert A == [[10, 20], [30, 40]] && B == [[30, 40], [10, 20]]",
    );
    accepted(
        "const N = 3\nconst ROW: [i8; 2] = [-1, 1]\nconst S = b\"ab\"\nconst MAT: [[i8; 2]; N] = [ROW; N]\nconst G: [[u8; 2]; N] = [S; N]\nconst assert MAT[2][0] == -1 && G[2] == b\"ab\" && MAT.len() == 3",
    );
    accepted(
        "const S = b\"ab\"\nconst G: [[u8; 2]; 2] = [S, S]\nconst CUBE: [[[u8; 2]; 2]; 2] = [G, G]\nconst TILE: [[[u8; 2]; 2]; 2] = [G; 2]\nconst MIXED: [[[u8; 2]; 2]; 2] = [[S, [1, 2]], G]\nconst assert CUBE == TILE && CUBE[1][0][1] == 98 && MIXED[0][1][1] == 2 && MIXED[1] == G",
    );
}

#[test]
fn rows_of_a_matrix_constant_initialize_arrays_and_scalars() {
    accepted(
        "const M: [[u32; 2]; 2] = [[1, 2], [3, 4]]\nconst R: [u32; 2] = M[0]\nconst X: u32 = M[0][1]\nconst Y = M[1][1]\nconst BACK: [[u32; 2]; 2] = [M[1], M[0]]\nconst assert R == [1, 2] && X == 2 && Y == 4 && BACK == [[3, 4], [1, 2]]",
    );
    accepted(
        "const M: [[u8; 2]; 2] = [b\"ab\", b\"cd\"]\nconst R: [u8; 2] = M[1]\nconst assert R == b\"cd\"",
    );
    accepted(
        "const CUBE: [[[u16; 2]; 2]; 2] = [[[1, 2], [3, 4]], [[5, 6], [7, 8]]]\nconst PLANE: [[u16; 2]; 2] = CUBE[0]\nconst ROW: [u16; 2] = CUBE[1][0]\nconst I = 1\nconst LAST: [u16; 2] = CUBE[I][I]\nconst assert PLANE == [[1, 2], [3, 4]] && ROW == [5, 6] && LAST == [7, 8]",
    );
}

#[test]
fn imported_constants_initialize_typed_arrays() {
    imported(
        "const K: [u8; 3] = lib::S\nconst G: [[u8; 2]; 2] = [lib::T; 2]\nconst B: [u32; 2] = lib::ROW\nconst MAT: [[u32; 2]; 2] = [lib::ROW; 2]\nconst MIX: [[u32; 2]; 2] = [lib::ROW, [1, 2]]\nconst R: [u32; 2] = lib::M[0]\nconst X: u32 = lib::M[0][1]\nconst Y = lib::M[1][0]\nconst assert K == b\"abc\" && G[1] == b\"ab\" && B == [10, 20] && MAT[1][1] == 20 && MIX[1][0] == 1 && R == [1, 2] && X == 2 && Y == 3",
    )
    .unwrap();
    for declarations in [
        "const K: [u8; 2] = lib::S",
        "const B: [u8; 2] = lib::ROW",
        "const R: [u32; 2] = lib::M[2]",
        "const B: [u32; 2] = lib::MISSING",
    ] {
        let error = imported(declarations).unwrap_err();
        assert!(error.contains("InvalidConst"), "{error}");
    }
}

#[test]
fn top_level_constants_agree_with_const_fn_let_bindings() {
    accepted(
        "const S = b\"ab\"\nconst ROW: [u8; 2] = [1, 2]\nconst M: [[u8; 2]; 2] = [S, ROW]\nconst K: [u8; 2] = S\nconst R: [u8; 2] = M[1]\nconst G: [[u8; 2]; 2] = [ROW; 2]\nconst fn same(n: u32) -> bool {\n  let k: [u8; 2] = S\n  let r: [u8; 2] = M[1]\n  let g: [[u8; 2]; 2] = [ROW; 2]\n  k == K && r == R && g == G\n}\nconst assert same(1)",
    );
}

#[test]
fn literal_arrays_keep_their_diagnostics() {
    accepted(
        "const N = 2\nconst A: [u8; 3] = [1, 2, 3]\nconst B: [u8; 2] = [N, N + 1]\nconst C: [[u8; 1]; 2] = [[N], [N]]\nconst D: [u32; N] = [7; N]\nconst assert A[2] == 3 && B[1] == 3 && C[1][0] == 2 && D == [7, 7]",
    );
    rejected(
        "const A: [u8; 1] = [256]",
        Code::TypeMismatch,
        "const element 256 is outside u8",
    );
    rejected(
        "const A: [u8; 1] = [-1]",
        Code::TypeMismatch,
        "const element -1 is outside u8",
    );
    rejected(
        "const A: [u8; 3] = [1, 2]",
        Code::ArraySize,
        "const array axis length differs from its declared shape",
    );
    rejected(
        "const A: [[u8; 2]; 2] = [[1, 2], [3]]",
        Code::ArraySize,
        "const array axis length differs from its declared shape",
    );
    rejected(
        "const A: [u8; 0] = []",
        Code::ArraySize,
        "const arrays require positive axes and at most 1024 scalar elements",
    );
    rejected(
        "const A: [u8; 2] = 5",
        Code::TypeMismatch,
        "const initializer does not match its declared type",
    );
    assert_eq!(Code::TypeMismatch.id(), "R-WF-027");
    assert_eq!(Code::InvalidConst.id(), "R-WF-017");
}

#[test]
fn other_lengths_are_rejected() {
    for declarations in [
        "const S = b\"ab\"\nconst K: [u8; 3] = S",
        "const A: [u8; 2] = [1, 2]\nconst B: [u8; 3] = A",
        "const A: [u8; 3] = [1, 2, 3]\nconst B: [u8; 2] = A",
        "const E = b\"\"\nconst K: [u8; 1] = E",
        "const ROW: [u32; 2] = [1, 2]\nconst M: [[u32; 2]; 3] = [ROW, ROW]",
        "const ROW: [u32; 2] = [1, 2]\nconst M: [[u32; 2]; 3] = [ROW; 2]",
        "const ROW: [u32; 3] = [1, 2, 3]\nconst M: [[u32; 2]; 2] = [ROW; 2]",
        "const S2 = b\"ab\"\nconst S3 = b\"cde\"\nconst G: [[u8; 2]; 2] = [S2, S3]",
        "const S3 = b\"cde\"\nconst G: [[u8; 2]; 2] = [[1, 2], S3]",
        "const M: [[u32; 3]; 2] = [[1, 2, 3], [4, 5, 6]]\nconst R: [u32; 2] = M[0]",
    ] {
        invalid(declarations, LENGTH);
    }
}

#[test]
fn other_element_types_are_rejected() {
    for declarations in [
        "const A: [u16; 2] = [1, 2]\nconst B: [u8; 2] = A",
        "const A: [i8; 2] = [1, 2]\nconst B: [u8; 2] = A",
        "const A: [u8; 2] = [1, 2]\nconst B: [i8; 2] = A",
        "const A: [bool; 2] = [true, false]\nconst B: [u8; 2] = A",
        "const A: [u32; 2] = [1, 2]\nconst B: [u64; 2] = A",
        "const ROW: [u16; 2] = [1, 2]\nconst M: [[u32; 2]; 2] = [ROW; 2]",
        "const M: [[u16; 2]; 2] = [[1, 2], [3, 4]]\nconst R: [u32; 2] = M[0]",
    ] {
        invalid(declarations, SCALAR);
    }
    for declarations in [
        "const S = b\"ab\"\nconst K: [u16; 2] = S",
        "const S = b\"ab\"\nconst K: [i8; 2] = S",
        "const S = b\"ab\"\nconst G: [[u32; 2]; 2] = [S; 2]",
    ] {
        invalid(declarations, STRUCTURE);
    }
}

#[test]
fn other_dimensions_are_rejected() {
    for declarations in [
        "const A: [u32; 4] = [1, 2, 3, 4]\nconst M: [[u32; 2]; 2] = A",
        "const M: [[u32; 2]; 2] = [[1, 2], [3, 4]]\nconst F: [u32; 4] = M",
    ] {
        invalid(declarations, LENGTH);
    }
    for declarations in [
        "const A: [u32; 2] = [1, 2]\nconst M: [[u32; 2]; 2] = A",
        "const S = b\"ab\"\nconst G: [[u8; 2]; 2] = S",
        "const X: u8 = 5\nconst A: [u8; 1] = X",
        "const X = 5\nconst A: [u8; 1] = X",
        "const X = 5\nconst A: [[u8; 1]; 1] = [X]",
        "const M: [[u8; 1]; 1] = [[5]]\nconst A: [u8; 1] = M[0][0]",
        "const P = (1, 2)\nconst A: [u32; 2] = P",
    ] {
        invalid(declarations, STRUCTURE);
    }
    invalid(
        "const M: [[u32; 2]; 2] = [[1, 2], [3, 4]]\nconst F: [u32; 2] = M",
        "expected a constant scalar",
    );
}

#[test]
fn row_indices_are_checked() {
    for declarations in [
        "const M: [[u32; 2]; 2] = [[1, 2], [3, 4]]\nconst R: [u32; 2] = M[9]",
        "const M: [[u32; 2]; 2] = [[1, 2], [3, 4]]\nconst R: [u32; 2] = M[2]",
        "const M: [[u32; 2]; 2] = [[1, 2], [3, 4]]\nconst R: [u32; 2] = M[-1]",
        "const M: [[u32; 2]; 2] = [[1, 2], [3, 4]]\nconst G: [[u32; 2]; 2] = [M[0], M[2]]",
        "const C: [[[u8; 1]; 1]; 1] = [[[1]]]\nconst R: [u8; 1] = C[0][1]",
    ] {
        invalid(declarations, BOUNDS);
    }
}

#[test]
fn empty_and_oversized_arrays_are_rejected() {
    invalid(
        "const E = b\"\"\nconst K: [u8; 0] = E",
        "constant array requires 1..=1024 scalar leaves",
    );
    invalid(
        "const A: [u8; 1] = [1]\nconst K: [[u8; 1]; 0] = [A; 0]",
        "constant array requires 1..=1024 scalar leaves",
    );
    invalid(
        "const ROW64: [u8; 64] = [1; 64]\nconst BIG: [[u8; 64]; 17] = [ROW64; 17]",
        "constant array exceeds 1024 scalar leaves",
    );
    accepted(
        "const ROW64: [u8; 64] = [1; 64]\nconst FULL: [[u8; 64]; 16] = [ROW64; 16]\nconst assert FULL[15][63] == 1",
    );
}

#[test]
fn unknown_names_are_rejected_without_panicking() {
    for declarations in [
        "const A: [u8; 2] = MISSING",
        "const A: [[u8; 2]; 2] = [MISSING; 2]",
        "const A: [u8; 2] = MISSING[0]",
        "const A: [u8; 2] = A",
    ] {
        let text = source(declarations);
        let errors = parse_checked(&text).expect_err(&text);
        assert!(
            errors.iter().any(|e| e.code == Code::InvalidConst),
            "{text}\n{errors:?}"
        );
    }
}
