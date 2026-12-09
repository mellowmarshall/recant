use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const KERNEL: &str = r#"edition "2027"

type Key = [u8; 3]

const N = 2
const S = b"abc"
const T = b"ab"
const K: Key = S
const A: [u8; 3] = [1, 2, 3]
const B: [u8; 3] = A
const WIDE: [u64; 2] = [0x100000000, 5]
const WIDE2: [u64; 2] = WIDE
const NEG: [i16; 2] = [-1, 2]
const NEG2: [i16; 2] = NEG
const ROW: [u32; 2] = [10, 20]
const MAT: [[u32; 2]; N] = [ROW; N]
const MIX: [[u32; 2]; 2] = [ROW, [30, 40]]
const G: [[u8; 2]; 2] = [T, [1, 2]]
const CUBE: [[[u8; 2]; 2]; 2] = [G, G]
const M: [[u32; 2]; 2] = [[1, 2], [3, 4]]
const R: [u32; 2] = M[0]
const PLANE: [[u8; 2]; 2] = CUBE[1]
const X: u32 = M[0][1]
const Y = M[1][1]
const assert K == b"abc" && B == A && WIDE2 == WIDE && NEG2[0] == -1
const assert MAT == [[10, 20], [10, 20]] && MIX[1] == [30, 40] && PLANE == G && R == [1, 2]
out: u32
total: u32
fn main() {
  out += K[0] as u32 + B[2] as u32 + R[1] + MAT[1][0] + MIX[1][1] + X + Y
  total += G[0][1] as u32 + CUBE[1][1][0] as u32 + PLANE[0][0] as u32 + WIDE2[1] as u32 + NEG2[1] as u32
}
// run: [0, 0] -> [158, 203]
"#;

fn expect_lines(out: &str, lines: &[&str]) {
    for line in lines {
        assert!(out.contains(line), "missing `{line}` in:\n{out}");
    }
}

#[test]
fn const_typed_array_refs_check_run_and_test_on_both_engines() {
    let file = Temp::with("const-typed-array-refs.rc", KERNEL);
    let path = file.path().to_str().unwrap();
    for args in [
        vec!["check", path],
        vec!["test", path, "--engine", "both", "--opt"],
        vec!["fmt", "--check", path],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let both = recant(&["run", path, "--engine", "both"]);
    assert_eq!(both.code, Exit::Ok, "{both:?}");
    assert_eq!(
        both.out.trim(),
        "mir: [158, 203]\nemu: [158, 203]\nengines: match"
    );
    let mir = recant(&["mir", path]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    expect_lines(
        &mir.out,
        &[
            "+= ((((((97 + 3) + 2) + 10) + 40) + 2) + 4)",
            "+= ((((98 + 1) + 97) + 5) + ",
            "vars out total",
        ],
    );
}

#[test]
fn const_typed_array_refs_export_through_bindgen_consts() {
    let file = Temp::with("const-typed-array-refs-bindgen.rc", KERNEL);
    let path = file.path().to_str().unwrap();
    let c = recant(&[
        "bindgen", path, "--lang", "c", "--name", "kernel", "--consts",
    ]);
    assert_eq!(c.code, Exit::Ok, "{c:?}");
    expect_lines(
        &c.out,
        &[
            "static const uint8_t kernel_K[3] = { 97u, 98u, 99u };\n",
            "static const uint8_t kernel_B[3] = { 1u, 2u, 3u };\n",
            "static const int16_t kernel_NEG2[2] = { -1, 2 };\n",
            "static const uint32_t kernel_MAT[2][2] = { { 10u, 20u }, { 10u, 20u } };\n",
            "static const uint32_t kernel_MIX[2][2] = { { 10u, 20u }, { 30u, 40u } };\n",
            "static const uint8_t kernel_G[2][2] = { { 97u, 98u }, { 1u, 2u } };\n",
            "static const uint32_t kernel_R[2] = { 1u, 2u };\n",
            "static const uint8_t kernel_PLANE[2][2] = { { 97u, 98u }, { 1u, 2u } };\n",
        ],
    );
    let rust = recant(&[
        "bindgen", path, "--lang", "rust", "--name", "kernel", "--consts",
    ]);
    assert_eq!(rust.code, Exit::Ok, "{rust:?}");
    expect_lines(
        &rust.out,
        &[
            "pub const K: [u8; 3] = [97, 98, 99];\n",
            "pub const B: [u8; 3] = [1, 2, 3];\n",
            "pub const WIDE2: [u64; 2] = [4294967296, 5];\n",
            "pub const NEG2: [i16; 2] = [-1, 2];\n",
            "pub const MAT: [[u32; 2]; 2] = [[10, 20], [10, 20]];\n",
            "pub const CUBE: [[[u8; 2]; 2]; 2] = [[[97, 98], [1, 2]], [[97, 98], [1, 2]]];\n",
            "pub const R: [u32; 2] = [1, 2];\n",
            "pub const PLANE: [[u8; 2]; 2] = [[97, 98], [1, 2]];\n",
        ],
    );
}

#[test]
fn const_typed_array_refs_read_imported_constants() {
    let library = Temp::with(
        "const-typed-array-refs-lib.rc",
        "edition \"2027\"\nconst S = b\"abc\"\nconst T = b\"ab\"\nconst ROW: [u32; 2] = [10, 20]\nconst M: [[u32; 2]; 2] = [[1, 2], [3, 4]]\n",
    );
    let name = library.path().file_name().unwrap().to_str().unwrap();
    let source = format!(
        "edition \"2027\"\nimport \"{name}\" as lib\nconst K: [u8; 3] = lib::S\nconst G: [[u8; 2]; 2] = [lib::T; 2]\nconst B: [u32; 2] = lib::ROW\nconst MAT: [[u32; 2]; 2] = [lib::ROW; 2]\nconst R: [u32; 2] = lib::M[1]\nconst X: u32 = lib::M[0][1]\nconst assert K == b\"abc\" && G[1] == b\"ab\" && R == [3, 4]\nout: u32\nfn main() {{\n  out += K[2] as u32 + G[1][0] as u32 + B[1] + MAT[1][0] + R[0] + X\n}}\n// run: [0] -> [231]\n"
    );
    let file = Temp::with("const-typed-array-refs-import.rc", &source);
    let path = file.path().to_str().unwrap();
    for args in [
        vec!["check", path],
        vec!["test", path, "--engine", "both", "--opt"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let run = recant(&["run", path, "--engine", "both"]);
    assert_eq!(
        run.out.trim(),
        "mir: [231]\nemu: [231]\nengines: match",
        "{run:?}"
    );
}

#[test]
fn const_typed_array_refs_report_diagnostics() {
    for (declarations, code, message) in [
        (
            "const S = b\"ab\"\nconst K: [u8; 3] = S",
            "R-WF-017",
            "constant array length mismatch",
        ),
        (
            "const A: [u16; 2] = [1, 2]\nconst B: [u8; 2] = A",
            "R-WF-017",
            "const fn scalar type mismatch",
        ),
        (
            "const S = b\"ab\"\nconst K: [u16; 2] = S",
            "R-WF-017",
            "constant structural type mismatch",
        ),
        (
            "const A: [u32; 4] = [1, 2, 3, 4]\nconst M: [[u32; 2]; 2] = A",
            "R-WF-017",
            "constant array length mismatch",
        ),
        (
            "const M: [[u32; 2]; 2] = [[1, 2], [3, 4]]\nconst R: [u32; 2] = M[9]",
            "R-WF-017",
            "constant index out of bounds",
        ),
        (
            "const X: u8 = 5\nconst A: [u8; 1] = X",
            "R-WF-017",
            "constant structural type mismatch",
        ),
        (
            "const E = b\"\"\nconst K: [u8; 0] = E",
            "R-WF-017",
            "constant array requires 1..=1024 scalar leaves",
        ),
        (
            "const ROW64: [u8; 64] = [1; 64]\nconst BIG: [[u8; 64]; 17] = [ROW64; 17]",
            "R-WF-017",
            "constant array exceeds 1024 scalar leaves",
        ),
        (
            "const A: [u8; 1] = [256]",
            "R-WF-027",
            "const element 256 is outside u8",
        ),
        (
            "const A: [u8; 3] = [1, 2]",
            "R-WF-014",
            "const array axis length differs from its declared shape",
        ),
    ] {
        let source =
            format!("edition \"2027\"\n{declarations}\nout: u32\nfn main() {{\n  out += 1\n}}\n");
        let file = Temp::with("const-typed-array-refs-bad.rc", &source);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_eq!(result.code, Exit::Diagnostics, "{declarations}: {result:?}");
        let text = format!("{}{}", result.out, result.err);
        assert!(
            text.contains(code) && text.contains(message),
            "{declarations}: {text}"
        );
    }
}
