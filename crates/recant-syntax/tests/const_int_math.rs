#![doc = "Edition 2027 const integer arithmetic built-ins: wrapping, saturating, div_ceil and next_multiple_of."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const TYPES: &str = concat!(
    "edition \"2027\"\n",
    "struct Point { x: u32, y: u32 }\n",
    "enum Mode { Fast, Slow }\n",
    "const A: [u32; 2] = [1, 2]\n",
    "const P: Point = Point { x: 1, y: 2 }\n",
    "const T: (u32, bool) = (1, true)\n",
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
fn wrapping_methods_wrap_at_every_width() {
    holds(&[
        "(250 as u8).wrapping_add(10) == 4 && (3 as u8).wrapping_sub(5) == 254",
        "(16 as u8).wrapping_mul(17) == 16 && (0 as u8).wrapping_neg() == 0",
        "(1 as u8).wrapping_neg() == 255 && (255 as u8).wrapping_add(1).to_le_bytes() == [0]",
        "(127 as i8).wrapping_add(1) == -128 && (-128 as i8).wrapping_sub(1) == 127",
        "(-128 as i8).wrapping_neg() == -128 && (-128 as i8).wrapping_mul(-1) == -128",
        "(65535 as u16).wrapping_add(2) == 1 && (0 as u16).wrapping_sub(1) == 65535",
        "(-5 as i16).wrapping_neg() == 5 && (32767 as i16).wrapping_mul(2) == -2",
        "(0xFFFFFFFF as u32).wrapping_add(1) == 0 && (0 as u32).wrapping_neg() == 0",
        "(0x10000 as u32).wrapping_mul(0x10000) == 0 && (2 as u32).wrapping_sub(3) == 0xFFFFFFFF",
        "(-2147483648 as i32).wrapping_neg() == -2147483648 && (2147483647 as i32).wrapping_add(1) == -2147483648",
        "U64MAX.wrapping_mul(U64MAX) == 1 && U64MAX.wrapping_add(1) == 0",
        "(0 as u64).wrapping_sub(1) == U64MAX && (1 as u64).wrapping_neg() == U64MAX",
        "I64MIN.wrapping_neg() == I64MIN && I64MIN.wrapping_sub(1) == I64MAX",
        "I64MAX.wrapping_add(1) == I64MIN && I64MIN.wrapping_mul(I64MIN) == 0",
        "(5 as word).wrapping_sub(6) == 0xFFFFFFFF && (1 as word).wrapping_neg() == 0xFFFFFFFF",
        "5.wrapping_add(3) == 8 && 0xFFFFFFFF.wrapping_add(1) == 0 && 0.wrapping_sub(1) == 0xFFFFFFFF",
        "0x10000.wrapping_mul(0x10000) == 0 && 1.wrapping_neg() == 0xFFFFFFFF && 0.wrapping_neg() == 0",
        "(250 as u8).wrapping_add(10).to_le_bytes() == [4] && (1 as u16).wrapping_add(1).to_le_bytes() == [2, 0]",
        "250.wrapping_add(10 as u8) == 4 && (-1 as i64).wrapping_add(1).to_le_bytes().len() == 8",
    ]);
}

#[test]
fn saturating_methods_clamp_at_every_width() {
    holds(&[
        "(250 as u8).saturating_add(10) == 255 && (3 as u8).saturating_sub(5) == 0",
        "(16 as u8).saturating_mul(17) == 255 && (15 as u8).saturating_mul(17) == 255",
        "(127 as i8).saturating_add(1) == 127 && (-128 as i8).saturating_sub(1) == -128",
        "(-128 as i8).saturating_mul(-1) == 127 && (-100 as i8).saturating_mul(2) == -128",
        "(65535 as u16).saturating_add(2) == 65535 && (-32768 as i16).saturating_add(-1) == -32768",
        "(0xFFFFFFFF as u32).saturating_add(1) == 0xFFFFFFFF && (2 as u32).saturating_sub(3) == 0",
        "(-2147483648 as i32).saturating_sub(1) == -2147483648 && (2147483647 as i32).saturating_mul(2) == 2147483647",
        "U64MAX.saturating_mul(U64MAX) == U64MAX && U64MAX.saturating_add(1) == U64MAX",
        "(0 as u64).saturating_sub(1) == 0 && (7 as u64).saturating_mul(6) == 42",
        "I64MIN.saturating_mul(I64MIN) == I64MAX && I64MIN.saturating_sub(1) == I64MIN",
        "I64MAX.saturating_add(1) == I64MAX && I64MIN.saturating_mul(-1) == I64MAX",
        "(5 as word).saturating_sub(6) == 0 && (0xFFFFFFFF as word).saturating_add(1) == 0xFFFFFFFF",
        "5.saturating_sub(6) == 0 && 0xFFFFFFFF.saturating_add(1) == 0xFFFFFFFF && 0x10000.saturating_mul(0x10000) == 0xFFFFFFFF",
        "(-1 as i8).saturating_add(-1) == -2 && (100 as u8).saturating_mul(2) == 200",
    ]);
}

#[test]
fn div_ceil_and_next_multiple_of_round_up() {
    holds(&[
        "(7 as u8).div_ceil(2) == 4 && (255 as u8).div_ceil(2) == 128 && (0 as u8).div_ceil(3) == 0",
        "(65535 as u16).div_ceil(256) == 256 && (8 as u32).div_ceil(4) == 2 && (9 as u32).div_ceil(4) == 3",
        "U64MAX.div_ceil(2) == 0x8000000000000000 && U64MAX.div_ceil(1) == U64MAX",
        "(5 as word).div_ceil(2) == 3 && 10.div_ceil(3) == 4 && 0xFFFFFFFFFFFFFFFF.div_ceil(2) == 0x8000000000000000",
        "0.next_multiple_of(8) == 0 && 9.next_multiple_of(8) == 16 && 16.next_multiple_of(8) == 16",
        "(240 as u8).next_multiple_of(16) == 240 && (17 as u16).next_multiple_of(16) == 32",
        "(0xFFFFFFF0 as u32).next_multiple_of(16) == 0xFFFFFFF0 && (1 as u64).next_multiple_of(U64MAX) == U64MAX",
        "(7 as word).next_multiple_of(4) == 8 && 0xFFFFFFFF.next_multiple_of(2) == 0x100000000",
        "(10 as u8).div_ceil(4).next_multiple_of(8) == 8 && (9 as u32).div_ceil(2).to_le_bytes() == [5, 0, 0, 0]",
        "5.div_ceil(2 as u16) == 3 && (5 as u16).div_ceil(2).to_be_bytes() == [0, 3]",
    ]);
}

#[test]
fn const_fn_bodies_and_typed_declarations_use_the_methods() {
    let program = source(concat!(
        "const fn mix(x: u8, y: i16) -> u8 {\n",
        "  let a = x.wrapping_add(200)\n",
        "  let b: i16 = y.saturating_mul(1000)\n",
        "  let c = (b.wrapping_neg() as u16).div_ceil(1000) as u8\n",
        "  a.saturating_sub(3).wrapping_mul(2).wrapping_add(c)\n",
        "}\n",
        "const fn align(n: u32, k: u32) -> u32 { n.next_multiple_of(k).div_ceil(k) }\n",
        "const fn spin(x: i64) -> i64 { x.wrapping_neg().saturating_add(x) }\n",
        "const K: u8 = (250 as u8).wrapping_add(10)\n",
        "const S: i8 = (-128 as i8).saturating_sub(1)\n",
        "const L: [u8; 4] = (0xFF as u32).wrapping_add(1).to_le_bytes()\n",
        "const assert mix(100, -40) == 115 && mix(0, 0) == 138\n",
        "const assert align(9, 4) == 3 && align(0, 8) == 0\n",
        "const assert spin(I64MIN) == I64MIN && spin(5) == 0\n",
        "const assert K == 4 && S == -128 && L == [0, 1, 0, 0]\n",
    ));
    parse_checked(&program).unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn invalid_receivers_and_operands_are_rejected() {
    for (declaration, message) in [
        (
            "const K = (5 as i32).div_ceil(2)",
            "requires an unsigned u8, u16, u32, or u64 receiver",
        ),
        (
            "const K = (5 as i8).next_multiple_of(2)",
            "requires an unsigned u8, u16, u32, or u64 receiver",
        ),
        ("const K = (5 as i64).div_ceil(2)", "requires an unsigned"),
        (
            "const K = (5 as i16).next_multiple_of(2)",
            "requires an unsigned",
        ),
        ("const K = 5.div_ceil(2 as i32)", "requires an unsigned"),
        ("const K = (5 as u32).div_ceil(0)", "zero divisor"),
        ("const K = 5.next_multiple_of(0)", "zero divisor"),
        (
            "const K = (250 as u8).next_multiple_of(16)",
            "overflows the receiver type",
        ),
        (
            "const K = U64MAX.next_multiple_of(2)",
            "overflows the receiver type",
        ),
        (
            "const K = 0xFFFFFFFFFFFFFFFF.next_multiple_of(2)",
            "overflows the receiver type",
        ),
        (
            "const K = (-3).div_ceil(2)",
            "requires non-negative operands",
        ),
        (
            "const K = 3.next_multiple_of(-2)",
            "requires non-negative operands",
        ),
        (
            "const K = B.wrapping_add(1)",
            "requires an integer receiver, not bool",
        ),
        (
            "const K = B.wrapping_neg()",
            "requires an integer receiver, not bool",
        ),
        (
            "const K = (1 as u8).saturating_add(true)",
            "requires an integer receiver, not bool",
        ),
        (
            "const K = A.wrapping_add(1)",
            "requires an integer scalar receiver",
        ),
        (
            "const K = b\"ab\".div_ceil(1)",
            "requires an integer scalar receiver",
        ),
        (
            "const K = T.saturating_mul(2)",
            "unknown const receiver method",
        ),
        (
            "const K = A.wrapping_neg()",
            "requires an integer scalar receiver",
        ),
        (
            "const K = (5 as u8).wrapping_add(5 as u16)",
            "type mismatch",
        ),
        (
            "const K = (5 as u32).saturating_sub(5 as i32)",
            "type mismatch",
        ),
        ("const K = (5 as word).div_ceil(5 as u32)", "type mismatch"),
        (
            "const K = (5 as u8).wrapping_add(300)",
            "outside the scalar type range",
        ),
        (
            "const K = (5 as i8).saturating_add(200)",
            "outside the scalar type range",
        ),
        (
            "const K = (-5).wrapping_add(1)",
            "needs a typed integer receiver",
        ),
        (
            "const K = 1.saturating_sub(-1)",
            "needs a typed integer receiver",
        ),
        (
            "const K = 0x100000000.wrapping_mul(2)",
            "needs a typed integer receiver",
        ),
        (
            "const K = (-5).wrapping_neg()",
            "needs a typed integer receiver",
        ),
        (
            "const K = 0x100000000.wrapping_neg()",
            "needs a typed integer receiver",
        ),
        (
            "const K = (1 as u8).wrapping_neg(1)",
            "expects 0 argument(s), found 1",
        ),
        (
            "const K = (1 as u8).wrapping_add()",
            "expects 1 argument(s), found 0",
        ),
        (
            "const K = (1 as u8).div_ceil(1, 2)",
            "expects 1 argument(s), found 2",
        ),
        (
            "const K = (1 as u8).wrapping_add::<1>(1)",
            "takes no const arguments",
        ),
        (
            "const K = (1 as u8).next_multiple_of::<2>(2)",
            "takes no const arguments",
        ),
    ] {
        rejected(declaration, message);
    }
}

#[test]
fn record_and_enum_receivers_and_const_fn_misuse_are_rejected() {
    for declaration in [
        "const K = P.wrapping_add(1)",
        "const K = Mode::Fast.saturating_add(1)",
        "const fn f(x: i32) -> i32 { x.div_ceil(2) }",
        "const fn g(x: bool) -> bool { x.wrapping_neg() }",
        "const fn h(x: [u32; 2]) -> u32 { x.wrapping_add(1) }",
        "const fn k(x: u8, y: u16) -> u8 { x.saturating_add(y) }",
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
    let legacy = "edition \"2026\"\nconst N = (5 as u8).wrapping_add(1)\nu32 out\nprocedure main\n  out += 1\n";
    assert!(parse_checked(legacy).is_err());
}
