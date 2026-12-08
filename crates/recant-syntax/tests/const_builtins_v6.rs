#![doc = "Edition 2027 const built-ins v6: leading_ones, trailing_ones, is_multiple_of, midpoint, isqrt, ilog10, ilog and repeat::<K>()."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const TYPES: &str = concat!(
    "edition \"2027\"\n",
    "struct Point { x: u32, y: u32 }\n",
    "enum Mode { Fast, Slow }\n",
    "const A: [u32; 2] = [1, 2]\n",
    "const G: [[u8; 2]; 2] = [[1, 2], [3, 4]]\n",
    "const PS: [Point; 2] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]\n",
    "const TS: [(u8, bool); 2] = [(1, true), (2, false)]\n",
    "const P: Point = Point { x: 1, y: 2 }\n",
    "const B: bool = true\n",
    "const U64MAX: u64 = 0xFFFFFFFFFFFFFFFF\n",
    "const I64MIN: i64 = -9223372036854775808\n",
    "const I64MAX: i64 = 9223372036854775807\n",
);

fn source(declaration: &str) -> String {
    format!("{TYPES}{declaration}\nout: u32\nfn main() {{\n  out += 1\n}}\n")
}

fn holds(assertions: &[&str]) {
    for assertion in assertions {
        let program = source(&format!("const assert {assertion}"));
        parse_checked(&program).unwrap_or_else(|e| panic!("{assertion}\n{e:?}"));
    }
}

fn rejected(declaration: &str, message: &str) {
    let errors = parse_checked(&source(declaration)).expect_err(declaration);
    assert!(
        errors
            .iter()
            .any(|e| e.code == Code::InvalidConst && e.message.contains(message)),
        "{declaration}\n{errors:?}"
    );
}

#[test]
fn leading_and_trailing_ones_count_at_the_receiver_width() {
    holds(&[
        "(0xF0 as u8).leading_ones() == 4 && (0xFF as u8).leading_ones() == 8 && (0 as u8).leading_ones() == 0",
        "(0x0F as u8).trailing_ones() == 4 && (0xFF as u8).trailing_ones() == 8 && (0 as u8).trailing_ones() == 0",
        "(-1 as i8).leading_ones() == 8 && (-1 as i8).trailing_ones() == 8 && (-128 as i8).leading_ones() == 1",
        "(0xFFFF as u16).leading_ones() == 16 && (-2 as i16).leading_ones() == 15 && (-2 as i16).trailing_ones() == 0",
        "(0xFFFFFFFF as u32).leading_ones() == 32 && (0x7 as u32).trailing_ones() == 3",
        "(-1 as i32).leading_ones() == 32 && (0xFFFFFFFF as word).trailing_ones() == 32",
        "U64MAX.leading_ones() == 64 && U64MAX.trailing_ones() == 64 && (0 as u64).leading_ones() == 0",
        "I64MIN.leading_ones() == 1 && I64MAX.trailing_ones() == 63 && I64MAX.leading_ones() == 0",
        "(-1 as i64).leading_ones() == 64 && (-1 as i64).trailing_ones() == 64",
        "0xFFFFFFFF.leading_ones() == 32 && 7.trailing_ones() == 3 && 0.leading_ones() == 0",
        "0xFFFFFFFFFFFFFFFF.leading_ones() == 64 && 0xFFFFFFFFFFFFFFFF.trailing_ones() == 64",
    ]);
}

#[test]
fn is_multiple_of_follows_std_semantics() {
    holds(&[
        "(0 as u32).is_multiple_of(0) && !(5 as u32).is_multiple_of(0) && (6 as u8).is_multiple_of(3)",
        "!(7 as u16).is_multiple_of(2) && (0 as u64).is_multiple_of(7) && U64MAX.is_multiple_of(U64MAX)",
        "U64MAX.is_multiple_of(5) && !U64MAX.is_multiple_of(2) && (12 as word).is_multiple_of(4)",
        "12.is_multiple_of(4) && 0.is_multiple_of(0) && !1.is_multiple_of(0)",
        "0xFFFFFFFFFFFFFFFF.is_multiple_of(3) && 9.is_multiple_of(3 as u8)",
    ]);
}

#[test]
fn midpoint_rounds_toward_zero_without_overflow() {
    holds(&[
        "(-1 as i32).midpoint(0) == 0 && (0 as i32).midpoint(-1) == 0 && (1 as i32).midpoint(0) == 0",
        "(-3 as i32).midpoint(0) == -1 && (-1 as i32).midpoint(-2) == -1",
        "I64MIN.midpoint(I64MAX) == 0 && I64MIN.midpoint(I64MIN) == I64MIN && I64MAX.midpoint(I64MAX) == I64MAX",
        "U64MAX.midpoint(U64MAX) == U64MAX && U64MAX.midpoint(0) == 0x7FFFFFFFFFFFFFFF",
        "(255 as u8).midpoint(254) == 254 && (-128 as i8).midpoint(127) == 0 && (-128 as i8).midpoint(-128) == -128",
        "(65535 as u16).midpoint(1) == 32768 && (-32768 as i16).midpoint(-1) == -16384",
        "(0xFFFFFFFF as word).midpoint(1) == 0x80000000 && 0xFFFFFFFF.midpoint(0xFFFFFFFF) == 0xFFFFFFFF",
        "3.midpoint(4) == 3 && 0.midpoint(0) == 0 && 10.midpoint(3 as u8) == 6",
        "(1 as u16).midpoint(3).to_le_bytes() == [2, 0]",
    ]);
}

#[test]
fn isqrt_and_logarithms_are_exact() {
    holds(&[
        "U64MAX.isqrt() == 4294967295 && I64MAX.isqrt() == 3037000499 && (0 as u64).isqrt() == 0",
        "(255 as u8).isqrt() == 15 && (127 as i8).isqrt() == 11 && (0 as i8).isqrt() == 0",
        "(65535 as u16).isqrt() == 255 && (24 as u32).isqrt() == 4 && (25 as word).isqrt() == 5",
        "0xFFFFFFFFFFFFFFFF.isqrt() == 4294967295 && 1.isqrt() == 1 && 99.isqrt() == 9",
        "U64MAX.ilog10() == 19 && I64MAX.ilog10() == 18 && (1 as u8).ilog10() == 0",
        "(255 as u8).ilog10() == 2 && (100 as i8).ilog10() == 2 && (9 as u32).ilog10() == 0",
        "(10 as u32).ilog10() == 1 && 1000.ilog10() == 3 && 0xFFFFFFFFFFFFFFFF.ilog10() == 19",
        "U64MAX.ilog(2) == 63 && U64MAX.ilog(U64MAX) == 1 && (81 as u32).ilog(3) == 4",
        "(80 as u32).ilog(3) == 3 && (1 as i64).ilog(2) == 0 && I64MAX.ilog(2) == 62",
        "(127 as i8).ilog(2) == 6 && 1000.ilog(10) == 3 && (255 as word).ilog(16) == 1",
    ]);
}

#[test]
fn repeat_tiles_arrays_and_byte_strings() {
    holds(&[
        "A.repeat::<3>() == [1, 2, 1, 2, 1, 2] && A.repeat::<1>() == A && A.repeat::<3>().len() == 6",
        "G.repeat::<3>().len() == 6 && G.repeat::<3>()[5] == [3, 4] && G.repeat::<2>() == [[1, 2], [3, 4], [1, 2], [3, 4]]",
        "PS.repeat::<2>().len() == 4 && TS.repeat::<3>().len() == 6",
        "b\"AB\".repeat::<3>() == b\"ABABAB\" && b\"AB\".repeat::<0>() == b\"\" && b\"\".repeat::<4>() == b\"\"",
        "[1, 2].repeat::<512>().len() == 1024 && b\"AB\".repeat::<512>().len() == 1024",
        "A.repeat::<2>().reverse() == [2, 1, 2, 1] && A.repeat::<2>().sum() == 6",
        "A.repeat::<2>().chunks::<2>() == [[1, 2], [1, 2]] && b\"ab\".repeat::<2>().concat(b\"c\") == b\"ababc\"",
    ]);
    let program = source(concat!(
        "const PS2 = PS.repeat::<2>()\n",
        "const TS2 = TS.repeat::<2>()\n",
        "const R: [u8; 6] = [1 as u8, 2].repeat::<3>()\n",
        "const assert PS2[3].x == 3 && PS2[2].y == 2 && TS2[2].0 == 1 && R[5] == 2\n",
        "const fn tile<const N: u32>(a: [u32; N]) -> u32 { a.repeat::<3>().len() }\n",
        "const fn tiled(a: [u32; 2]) -> [u32; 4] { a.repeat::<2>() }\n",
        "const fn bytes() -> u32 { b\"xy\".repeat::<2>().len() }\n",
        "const assert tile::<2>([4, 5]) == 6 && tiled([7, 8]) == [7, 8, 7, 8] && bytes() == 4\n",
    ));
    parse_checked(&program).unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn methods_work_in_const_fn_bodies_and_chains() {
    let program = source(concat!(
        "const fn mix(x: u16, y: u16) -> u32 {\n",
        "  let mid = x.midpoint(y)\n",
        "  let b = (x as u16).midpoint(y).to_le_bytes()\n",
        "  let ok = (mid as u32).is_multiple_of(2)\n",
        "  let r = (mid as u64).isqrt().ilog(2) + mid.leading_ones() + mid.trailing_ones()\n",
        "  if ok { r + (b[0] as u32) } else { r + (mid as u32).ilog10() }\n",
        "}\n",
        "const fn root(x: i64) -> i64 { x.isqrt().midpoint(x) }\n",
        "const K: u8 = (200 as u8).midpoint(100).isqrt()\n",
        "const assert K == 12\n",
        "const assert mix(10, 20) == 6 && mix(0xFFFF, 0xFFFF) == 43\n",
        "const assert root(I64MAX) == 4611686019945888153 && root(0) == 0\n",
    ));
    parse_checked(&program).unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn invalid_receivers_and_operands_are_rejected() {
    for (declaration, message) in [
        (
            "const K = (5 as i32).is_multiple_of(2)",
            "requires an unsigned",
        ),
        (
            "const K = 5.is_multiple_of(2 as i8)",
            "requires an unsigned",
        ),
        (
            "const K = (-5).is_multiple_of(2)",
            "requires non-negative operands",
        ),
        (
            "const K = B.is_multiple_of(1)",
            "requires an integer receiver, not bool",
        ),
        (
            "const K = (5 as u8).is_multiple_of(5 as u16)",
            "type mismatch",
        ),
        ("const K = (5 as u8).midpoint(5 as i8)", "type mismatch"),
        (
            "const K = B.midpoint(1)",
            "requires an integer receiver, not bool",
        ),
        (
            "const K = (-5).midpoint(1)",
            "needs a typed integer receiver",
        ),
        (
            "const K = 0x100000000.midpoint(1)",
            "needs a typed integer receiver",
        ),
        (
            "const K = (-1 as i32).isqrt()",
            "of a negative integer is undefined",
        ),
        (
            "const K = I64MIN.isqrt()",
            "of a negative integer is undefined",
        ),
        (
            "const K = (-4).isqrt()",
            "of a negative integer is undefined",
        ),
        (
            "const K = (0 as u32).ilog10()",
            "of a non-positive integer is undefined",
        ),
        (
            "const K = (-10 as i16).ilog10()",
            "of a non-positive integer is undefined",
        ),
        (
            "const K = 0.ilog10()",
            "of a non-positive integer is undefined",
        ),
        (
            "const K = (0 as u8).ilog(2)",
            "of a non-positive integer is undefined",
        ),
        (
            "const K = (8 as u8).ilog(1)",
            "requires a base of at least 2",
        ),
        (
            "const K = (8 as i8).ilog(-2)",
            "requires a base of at least 2",
        ),
        ("const K = (8 as u8).ilog(2 as u16)", "type mismatch"),
        (
            "const K = B.leading_ones()",
            "requires an integer receiver, not bool",
        ),
        (
            "const K = B.isqrt()",
            "requires an integer receiver, not bool",
        ),
        (
            "const K = A.trailing_ones()",
            "requires an integer scalar receiver",
        ),
        (
            "const K = b\"ab\".ilog10()",
            "requires an integer scalar receiver",
        ),
        ("const K = (-5).leading_ones()", "needs a typed receiver"),
        (
            "const K = (1 as u8).isqrt(1)",
            "expects 0 argument(s), found 1",
        ),
        (
            "const K = (1 as u8).ilog()",
            "expects 1 argument(s), found 0",
        ),
        (
            "const K = (1 as u8).midpoint::<1>(1)",
            "takes no const arguments",
        ),
        (
            "const K = A.repeat::<0>()",
            "`.repeat::<0>()` would produce a zero-length array",
        ),
        ("const K = G.repeat::<0>()", "zero-length array"),
        (
            "const K = A.repeat::<1000000000>()",
            "result exceeds 1024 scalar leaves",
        ),
        (
            "const K = A.repeat::<4294967295>()",
            "result exceeds 1024 scalar leaves",
        ),
        (
            "const K = b\"AB\".repeat::<1000000000>()",
            "result exceeds 1024 scalar leaves",
        ),
        (
            "const K = PS.repeat::<513>()",
            "result exceeds 1024 scalar leaves",
        ),
        (
            "const K = A.repeat()",
            "expects 1 const argument(s), found 0",
        ),
        (
            "const K = A.repeat::<1, 2>()",
            "expects 1 const argument(s), found 2",
        ),
        (
            "const K = A.repeat::<2>(1)",
            "expects 0 argument(s), found 1",
        ),
        (
            "const K = (5 as u32).repeat::<2>()",
            "requires a constant array or byte string",
        ),
    ] {
        rejected(declaration, message);
    }
}

#[test]
fn record_and_enum_receivers_and_const_fn_misuse_are_rejected() {
    for declaration in [
        "const K = P.midpoint(1)",
        "const K = Mode::Fast.isqrt()",
        "const fn f(x: i32) -> bool { x.is_multiple_of(2) }",
        "const fn g(x: bool) -> u32 { x.leading_ones() }",
        "const fn h(x: [u32; 2]) -> u32 { x.ilog10() }",
        "const fn k(x: u8, y: u16) -> u8 { x.midpoint(y) }",
        "const fn r<const N: u32>(a: [u32; N]) -> u32 { a.repeat::<0>().len() }",
        "const fn s(x: u32) -> u32 { x.repeat::<2>() }",
    ] {
        let errors = parse_checked(&source(declaration)).expect_err(declaration);
        assert!(
            errors.iter().any(|e| e.code == Code::InvalidConst),
            "{declaration}\n{errors:?}"
        );
    }
}

#[test]
fn edition_2026_does_not_accept_the_methods() {
    let legacy =
        "edition \"2026\"\nconst N = (5 as u8).midpoint(1)\nu32 out\nprocedure main\n  out += 1\n";
    assert!(parse_checked(legacy).is_err());
}
