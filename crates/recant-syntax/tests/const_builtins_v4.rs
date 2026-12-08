#![doc = "Edition 2027 const built-ins v4: byte serialization, array rotation, ordering, sorting, and product."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const TYPES: &str = concat!(
    "edition \"2027\"\n",
    "struct Point { x: u32, y: u32 }\n",
    "const A: [u32; 4] = [1, 2, 3, 4]\n",
    "const N8: [u8; 4] = [250, 3, 252, 1]\n",
    "const S8: [i8; 3] = [-5, 3, -10]\n",
    "const S16: [i16; 3] = [300, -300, 0]\n",
    "const U16: [u16; 3] = [300, 65535, 2]\n",
    "const S32: [i32; 3] = [-2, 7, -9]\n",
    "const W: [u64; 3] = [0x100000000, 2, 0xFFFFFFFFFFFFFFFF]\n",
    "const S64: [i64; 3] = [-1, 5, -7]\n",
    "const F: [bool; 2] = [true, false]\n",
    "const G: [[u8; 2]; 3] = [[1, 2], [3, 4], [5, 6]]\n",
    "const PS: [Point; 3] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }, Point { x: 5, y: 6 }]\n",
    "const TS: [(u32, bool); 2] = [(1, true), (2, false)]\n",
);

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
fn byte_order_serialization_covers_every_width() {
    holds(&[
        "(0x01 as u8).to_le_bytes() == [1] && (0xAB as u8).to_be_bytes() == [0xAB]",
        "(-1 as i8).to_le_bytes() == [255] && (-2 as i8).to_be_bytes() == [254]",
        "(0x0102 as u16).to_le_bytes() == [2, 1] && (0x0102 as u16).to_be_bytes() == [1, 2]",
        "(-1 as i16).to_le_bytes() == [255, 255] && (-2 as i16).to_be_bytes() == [255, 254]",
        "(0x01020304 as u32).to_le_bytes() == [4, 3, 2, 1]",
        "(0x01020304 as u32).to_be_bytes() == [1, 2, 3, 4]",
        "(-2 as i32).to_le_bytes() == [254, 255, 255, 255]",
        "(-2 as i32).to_be_bytes() == [255, 255, 255, 254]",
        "(0x0102030405060708 as u64).to_le_bytes() == [8, 7, 6, 5, 4, 3, 2, 1]",
        "(0x0102030405060708 as u64).to_be_bytes() == [1, 2, 3, 4, 5, 6, 7, 8]",
        "(-1 as i64).to_le_bytes() == [255, 255, 255, 255, 255, 255, 255, 255]",
        "(0x01020304).to_be_bytes() == [1, 2, 3, 4] && 0x12345678.to_le_bytes() == [0x78, 0x56, 0x34, 0x12]",
        "(0x01020304 as u32).to_be_bytes().reverse() == (0x01020304 as u32).to_le_bytes()",
        "(-1).to_le_bytes() == [255, 255, 255, 255] && (0 as u64).to_be_bytes().len() == 8",
        "(0x01020304 as u32).to_be_bytes().len() == 4 && (7 as u16).to_le_bytes().sum() == 7",
    ]);
}

#[test]
fn rotation_turns_arrays_and_byte_strings() {
    holds(&[
        "A.rotate_left(1) == [2, 3, 4, 1] && A.rotate_right(1) == [4, 1, 2, 3]",
        "A.rotate_left(0) == A && A.rotate_left(4) == A && A.rotate_left(9) == [2, 3, 4, 1]",
        "A.rotate_right(6) == [3, 4, 1, 2] && [7].rotate_left(5) == [7]",
        "b\"abc\".rotate_left(1) == b\"bca\" && b\"abc\".rotate_right(1) == b\"cab\"",
        "b\"\".rotate_left(3) == b\"\" && b\"\".rotate_right(0) == b\"\"",
        "S8.rotate_left(1) == [3, -10, -5] && W.rotate_right(1)[0] == 0xFFFFFFFFFFFFFFFF",
        "G.rotate_left(1) == [[3, 4], [5, 6], [1, 2]] && G.rotate_right(4)[0] == [5, 6]",
        "PS.rotate_left(2)[0].x == 5 && PS.rotate_right(1)[0].y == 6",
        "TS.rotate_left(1)[0].0 == 2 && TS.rotate_left(1)[1].1",
        "F.rotate_left(1) == [false, true]",
        "(0x80000001 as u32).rotate_left(1) == 3 && 1.rotate_right(1) == 0x80000000",
    ]);
}

#[test]
fn ordering_sorting_and_product_are_signed_aware() {
    holds(&[
        "A.min() == 1 && A.max() == 4 && N8.min() == 1 && N8.max() == 252",
        "S8.min() == -10 && S8.max() == 3 && S16.min() == -300 && S16.max() == 300",
        "U16.min() == 2 && U16.max() == 65535 && S32.min() == -9 && S32.max() == 7",
        "W.min() == 2 && W.max() == 0xFFFFFFFFFFFFFFFF && S64.min() == -7 && S64.max() == 5",
        "b\"cab\".min() == 97 && b\"cab\".max() == 99 && b\"z\".min() == 122",
        "3.min(5) == 3 && (-2 as i8).max(1) == 1 && 7.max(2) == 7",
        "A.sort() == A && N8.sort() == [1, 3, 250, 252] && S8.sort() == [-10, -5, 3]",
        "S16.sort() == [-300, 0, 300] && U16.sort() == [2, 300, 65535]",
        "S32.sort() == [-9, -2, 7] && W.sort() == [2, 0x100000000, 0xFFFFFFFFFFFFFFFF]",
        "S64.sort() == [-7, -1, 5] && [3, 1, 2].sort() == [1, 2, 3]",
        "b\"cab\".sort() == b\"abc\" && b\"\".sort() == b\"\"",
        "S8.sort().rotate_left(1) == [-5, 3, -10]",
        "A.is_sorted() && !N8.is_sorted() && S8.sort().is_sorted() && !S8.is_sorted()",
        "[5].is_sorted() && b\"\".is_sorted() && b\"abc\".is_sorted() && !b\"cab\".is_sorted()",
        "[-1, 0, 1].is_sorted() && !S16.is_sorted() && S64.sort().is_sorted()",
        "A.product() == 24 && N8.product() == 72 && S8.product() == -106",
        "S16.product() == 0 && U16.product() == 64936 && S32.product() == 126",
        "W.product() == 0xFFFFFFFE00000000 && S64.product() == 35",
        "[2, 3, 4].product() == 24 && [-3, 2].product() == -6",
        "A.sum() + A.product() == 34",
    ]);
}

#[test]
fn generic_const_fns_and_runtime_positions_use_the_methods() {
    let functions = concat!(
        "const fn top<const N: u32>(a: [i8; N]) -> i8 {\n  a.max()\n}\n",
        "const fn ordered<const N: u32>(a: [u32; N]) -> [u32; N] {\n  a.sort()\n}\n",
        "const fn spin<const N: u32>(a: [u32; N], k: u32) -> [u32; N] {\n  a.rotate_left(k)\n}\n",
        "const fn weight<const N: u32>(a: [u32; N]) -> u32 {\n  a.product() + a.min() + a.max()\n}\n",
        "const fn le(x: u32) -> [u8; 4] {\n  x.to_le_bytes()\n}\n",
        "const fn pick(x: u32, y: u32) -> u32 {\n  x.min(y)\n}\n",
        "const assert top::<3>(S8) == 3 && ordered::<4>([4, 1, 3, 2]) == A\n",
        "const assert spin::<4>(A, 1) == [2, 3, 4, 1] && le(0x01020304) == [4, 3, 2, 1]\n",
        "const assert pick(4, 9) == 4 && ordered::<4>(A).is_sorted()\n",
        "const B4: [u8; 4] = (0x0A0B0C0D as u32).to_be_bytes()\n",
        "const R: [u32; 4] = A.rotate_right(1)\n",
        "const assert B4 == [10, 11, 12, 13] && R == [4, 1, 2, 3]",
    );
    accepted(
        functions,
        "out += A.max() + A.rotate_left(1)[0] + A.product() + (B4[0] as u32)",
    );
}

#[test]
fn invalid_receivers_and_arities_are_rejected() {
    for (declaration, message) in [
        (
            "const K = F[0].to_le_bytes()",
            "requires an integer receiver, not bool",
        ),
        (
            "const K = A.to_le_bytes()",
            "`.to_le_bytes()` requires an integer scalar receiver",
        ),
        (
            "const K = b\"ab\".to_be_bytes()",
            "`.to_be_bytes()` requires an integer scalar receiver",
        ),
        (
            "const K = PS[0].to_le_bytes()",
            "unknown const receiver method",
        ),
        (
            "const K = 0x0102030405060708.to_le_bytes()",
            "needs a cast such as `as u64`",
        ),
        (
            "const K = A.to_le_bytes(1)",
            "expects 0 argument(s), found 1",
        ),
        ("const K = A.rotate_left(-1)", "outside u32 range"),
        ("const K = A.rotate_left(1 as u8)", "u32"),
        (
            "const K = A.rotate_left()",
            "expects 1 argument(s), found 0",
        ),
        (
            "const K = b\"\".min()",
            "cannot take .min() of an empty byte string",
        ),
        (
            "const K = b\"\".max()",
            "cannot take .max() of an empty byte string",
        ),
        (
            "const K = F.min()",
            "`.min()` requires an integer array or byte string receiver",
        ),
        (
            "const K = G.max()",
            "`.max()` requires an integer array or byte string receiver",
        ),
        (
            "const K = PS.min()",
            "`.min()` requires an integer array or byte string receiver",
        ),
        (
            "const K = TS.max()",
            "`.max()` requires an integer array or byte string receiver",
        ),
        (
            "const K = [1, 2].min(3)",
            "built-in method `.min` expects 0 argument(s), found 1",
        ),
        (
            "const K = 5.min()",
            "built-in method `.min` expects 1 argument(s), found 0",
        ),
        (
            "const K = (5 as u8).max()",
            "built-in method `.max` expects 1 argument(s), found 0",
        ),
        (
            "const K = F.sort()",
            "`.sort()` requires an integer array or byte string receiver",
        ),
        (
            "const K = G.sort()",
            "`.sort()` requires an integer array or byte string receiver",
        ),
        (
            "const K = PS.sort()",
            "`.sort()` requires an integer array or byte string receiver",
        ),
        (
            "const K = 5.sort()",
            "`.sort()` requires an integer array or byte string receiver",
        ),
        (
            "const K = F.is_sorted()",
            "`.is_sorted()` requires an integer array or byte string receiver",
        ),
        (
            "const K = TS.is_sorted()",
            "`.is_sorted()` requires an integer array or byte string receiver",
        ),
        (
            "const K = F.product()",
            "`.product()` requires an integer array receiver",
        ),
        (
            "const K = b\"ab\".product()",
            "`.product()` requires an integer array receiver",
        ),
        (
            "const K = G.product()",
            "`.product()` requires an integer array receiver",
        ),
        ("const K = A.sort(1)", "expects 0 argument(s), found 1"),
        ("const K = A.product::<1>()", "takes no const arguments"),
        (
            "const fn f(a: [bool; 2]) -> bool {\n  a.is_sorted()\n}",
            "`.is_sorted()` requires an integer array or byte string receiver",
        ),
        (
            "const fn g(a: [u32; 2]) -> u32 {\n  a.min(1)\n}",
            "built-in method `.min` expects 0 argument(s), found 1",
        ),
        (
            "const fn h(a: [u32; 2]) -> [u32; 2] {\n  a.rotate_left(true)\n}",
            "const fn scalar type mismatch",
        ),
    ] {
        rejected(declaration, message);
    }
}
