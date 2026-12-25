#![doc = "Edition 2027 const built-ins (v2 and v4): sequence queries, serialization, rotation, ordering, sorting, and product."]

use crate::check_harness::{check_decls, check_holds, check_ok, ed2027_with, reject_const};

const TYPES_V2: &str =
    "edition \"2027\"\nstruct P { x: u32, y: u32 }\nenum Color { Red, Green, Blue }\n";

const TYPES_V4: &str = concat!(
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

fn accepted(declaration: &str, body: &str) {
    check_ok(&ed2027_with(TYPES_V4, declaration, body));
}

fn holds(assertions: &[&str]) {
    check_holds(TYPES_V4, assertions);
}

fn rejected(declaration: &str, message: &str) {
    reject_const(TYPES_V4, declaration, message);
}

#[test]
fn array_and_byte_string_methods_evaluate_everywhere() {
    for declaration in [
        "const A: [u32; 3] = [1, 2, 3]\nconst assert A.first() == 1 && A.last() == 3 && A.sum() == 6\nconst assert A.reverse() == [3, 2, 1] && A.reverse().first() == 3\nconst assert A.reverse().starts_with([3, 2]) && A.ends_with([2, 3]) && !A.starts_with([1, 2, 3, 4])\nconst assert A.contains(2) && !A.contains(9) && A.count(2) == 1",
        "const U: [u8; 2] = [200, 100]\nconst I: [i8; 2] = [-100, -100]\nconst W: [u64; 2] = [0xffffffffffffffff, 2]\nconst S: [i64; 2] = [9223372036854775807, 1]\nconst assert U.sum() == 44 && I.sum() == 56 && W.sum() == 1 && S.sum() == -9223372036854775808",
        "const G: [[u32; 2]; 3] = [[1, 2], [3, 4], [5, 6]]\nconst assert G.reverse() == [[5, 6], [3, 4], [1, 2]] && G.first() == [1, 2] && G.contains([3, 4]) && G.starts_with([[1, 2]])",
        "const PS: [P; 2] = [P { x: 1, y: 2 }, P { x: 3, y: 4 }]\nconst assert PS.contains(P { x: 1, y: 2 }) && PS.last().x == 3 && PS.reverse().first().y == 4",
        "const T: [(u32, bool); 2] = [(1, true), (2, false)]\nconst C: [Color; 3] = [Color::Red, Color::Green, Color::Red]\nconst assert T.contains((2, false)) && C.count(Color::Red) == 2 && C.reverse().last() == Color::Red",
        "const B = b\"hello\"\nconst E = b\"\"\nconst assert B.first() == 104 && B.last() == 111 && B.reverse() == b\"olleh\" && E.reverse() == b\"\"\nconst assert B.contains(108) && B.count(108) == 2 && B.starts_with(b\"he\") && B.ends_with(b\"lo\")\nconst assert B.starts_with(b\"\") && E.starts_with(b\"\") && !B.starts_with(b\"helloo\")",
        "const fn flip<const N: u32>(a: [u32; N]) -> [u32; N] { a.reverse() }\nconst fn head<const N: u32>(a: [P; N]) -> P { a.reverse().first() }\nconst fn total<const N: u32>(a: [u32; N]) -> u32 { a.sum() + a.count(1) }\nconst assert flip([1, 2, 3]) == [3, 2, 1] && head([P { x: 1, y: 2 }, P { x: 5, y: 6 }]).x == 5 && total([1, 1, 3]) == 7",
        "const fn dead() -> u8 { let e = b\"\"; if e.len() == 0 { 0 } else { e.first() } }\nconst assert dead() == 0",
    ] {
        check_decls(TYPES_V2, declaration);
    }
}

#[test]
fn integer_methods_use_the_exact_receiver_width() {
    for declaration in [
        "const N: i8 = -3\nconst B: u8 = 2\nconst T: u64 = 2\nconst Z: u32 = 0\nconst W = 16\nconst assert N.pow(3) == -27 && B.pow(8) == 0 && T.pow(32) == 0x100000000 && Z.pow(0) == 1 && W.pow(2) == 256",
        "const fn wrapped() -> u8 { let mut y: u8 = 255; y += 3; y.pow(3) }\nconst assert wrapped() == 8",
        "const Z: u32 = 0\nconst B: u8 = 128\nconst H: u64 = 0x8000000000000000\nconst M: u8 = 255\nconst assert !Z.is_power_of_two() && B.is_power_of_two() && H.is_power_of_two()\nconst assert Z.next_power_of_two() == 1 && B.next_power_of_two() == 128 && M.ilog2() == 7 && H.ilog2() == 63",
        "const A: i8 = -128\nconst L: i64 = -9223372036854775808\nconst R: i64 = 9223372036854775807\nconst U: u32 = 3\nconst assert A.abs_diff(127) == 255 && L.abs_diff(R) == 0xffffffffffffffff && U.abs_diff(10) == 7",
        "const A: i8 = -128\nconst N: i32 = -42\nconst Z: i16 = 0\nconst R: i64 = 9223372036854775807\nconst assert A.signum() == -1 && N.signum() == -1 && Z.signum() == 0 && R.signum() == 1",
    ] {
        check_decls(TYPES_V2, declaration);
    }
}

#[test]
fn invalid_builtin_calls_are_invalid_const() {
    for (declaration, message) in [
        (
            "const E = b\"\"\nconst K = E.first()",
            "cannot take .first() of an empty byte string",
        ),
        (
            "const A: [u8; 2] = [1, 2]\nconst K = A.contains(256)",
            "outside the scalar type range",
        ),
        (
            "const A: [u8; 2] = [1, 2]\nconst K = A.starts_with([256])",
            "outside the scalar type range",
        ),
        (
            "const S = b\"abc\"\nconst K = S.contains(256)",
            "requires a u8 argument",
        ),
        (
            "const A: [bool; 1] = [true]\nconst K = A.sum()",
            "requires an integer array receiver",
        ),
        (
            "const fn f(xs: [u32; 2], y: i32) -> bool { xs.contains(y) }",
            "scalar type mismatch",
        ),
        (
            "const fn f(xs: [u32; 2]) -> bool { xs.starts_with(1) }",
            "requires an array argument",
        ),
        (
            "const A: u32 = 5\nconst K = A.pow(-1)",
            "requires a u32 exponent",
        ),
        (
            "const A: i32 = 4\nconst K = A.ilog2()",
            "requires an unsigned u8, u16, u32, or u64",
        ),
        (
            "const A: u8 = 129\nconst K = A.next_power_of_two()",
            "overflows the receiver type",
        ),
        (
            "const A: u32 = 0\nconst K = A.ilog2()",
            "of zero is undefined",
        ),
        (
            "const A: u32 = 1\nconst K = A.signum()",
            "requires a signed i8, i16, i32, or i64",
        ),
    ] {
        reject_const(TYPES_V2, declaration, message);
    }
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
