#![doc = "Edition 2027 integer byte-order constructors: `T::from_le_bytes` and `T::from_be_bytes`."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const TYPES: &str = concat!(
    "edition \"2027\"\n",
    "struct Point { x: u32, y: u32 }\n",
    "const B4: [u8; 4] = [0x78, 0x56, 0x34, 0x12]\n",
    "const B2: [u8; 2] = [0xFE, 0xFF]\n",
    "const W4: [u16; 4] = [1, 2, 3, 4]\n",
    "const PS: [Point; 1] = [Point { x: 1, y: 2 }]\n",
    "const TS: [(u8, u8); 2] = [(1, 2), (3, 4)]\n",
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

fn fails(declaration: &str, body: &str, message: &str) {
    let errors = parse_checked(&source(declaration, body)).expect_err(declaration);
    assert!(
        errors
            .iter()
            .any(|e| e.code == Code::InvalidConst && e.message.contains(message)),
        "{declaration}\n{body}\n{errors:?}"
    );
}

fn rejected(declaration: &str, message: &str) {
    fails(declaration, "out += 1", message);
}

#[test]
fn every_width_reads_both_byte_orders() {
    holds(&[
        "u8::from_le_bytes([0xAB]) == 0xAB && u8::from_be_bytes([0xAB]) == 0xAB",
        "i8::from_le_bytes([0xFF]) == -1 && i8::from_be_bytes([0x80]) == i8::MIN",
        "u16::from_le_bytes([2, 1]) == 0x0102 && u16::from_be_bytes([2, 1]) == 0x0201",
        "i16::from_le_bytes([0xFE, 0xFF]) == -2 && i16::from_be_bytes([0x80, 0]) == i16::MIN",
        "u32::from_le_bytes([4, 3, 2, 1]) == 0x01020304",
        "u32::from_be_bytes([4, 3, 2, 1]) == 0x04030201",
        "i32::from_le_bytes([254, 255, 255, 255]) == -2",
        "i32::from_be_bytes([0x80, 0, 0, 0]) == i32::MIN",
        "u64::from_le_bytes([8, 7, 6, 5, 4, 3, 2, 1]) == 0x0102030405060708",
        "u64::from_be_bytes([8, 7, 6, 5, 4, 3, 2, 1]) == 0x0807060504030201",
        "i64::from_le_bytes([255, 255, 255, 255, 255, 255, 255, 255]) == -1",
        "i64::from_be_bytes([0x80, 0, 0, 0, 0, 0, 0, 0]) == i64::MIN",
        "u64::from_be_bytes([255, 255, 255, 255, 255, 255, 255, 255]) == u64::MAX",
    ]);
}

#[test]
fn typed_arrays_untyped_literals_and_byte_strings_are_bytes() {
    holds(&[
        "u32::from_le_bytes(B4) == 0x12345678 && u32::from_be_bytes(B4) == 0x78563412",
        "i16::from_le_bytes(B2) == -2 && u16::from_be_bytes(B2) == 0xFEFF",
        "u32::from_le_bytes(b\"expa\") == 0x61707865",
        "u32::from_be_bytes(b\"\\xde\\xad\\xbe\\xef\") == 0xDEADBEEF",
        "u8::from_le_bytes(b\"A\") == 65 && i8::from_be_bytes(b\"\\xff\") == -1",
        "u16::from_be_bytes(b\"AB\") == 0x4142 && i16::from_le_bytes(b\"\\x00\\x80\") == i16::MIN",
        "u64::from_le_bytes(b\"12345678\") == 0x3837363534333231",
        "i64::from_be_bytes(b\"\\xff\\xff\\xff\\xff\\xff\\xff\\xff\\xd6\") == -42",
        "u32::from_le_bytes([4 as u8, 0, 0, 0]) == 4",
        "u32::from_le_bytes([4, 0 as u8, 0, 0]) == 4",
        "u16::from_le_bytes([1 + 1, 0x10 >> 4]) == 0x0102",
        "u32::from_le_bytes(B4.reverse()) == u32::from_be_bytes(B4)",
        "u16::from_be_bytes(B4.take::<2>()) == 0x7856",
        "u16::from_le_bytes(B4.slice::<2, 2>()) == 0x1234",
    ]);
    accepted("const K: u32 = u32::from_le_bytes(B4)", "out += K");
    accepted("const K: i8 = i8::from_le_bytes([200])", "out += 1");
    accepted("const K = u32::from_be_bytes(b\"ABCD\")", "out += K");
}

#[test]
fn round_trips_invert_the_serializers_at_every_width() {
    for (ty, values) in [
        ("u8", &["0", "1", "0x7F", "u8::MAX"][..]),
        ("i8", &["0", "-1", "i8::MIN", "i8::MAX", "-42"][..]),
        ("u16", &["0", "1", "0x1234", "u16::MAX"][..]),
        ("i16", &["0", "-1", "i16::MIN", "i16::MAX", "-300"][..]),
        ("u32", &["0", "1", "0x12345678", "u32::MAX"][..]),
        ("i32", &["0", "-1", "i32::MIN", "i32::MAX", "-42"][..]),
        ("u64", &["0", "1", "0x0102030405060708", "u64::MAX"][..]),
        ("i64", &["0", "-1", "i64::MIN", "i64::MAX", "-42"][..]),
    ] {
        for value in values {
            let x = format!("({value} as {ty})");
            holds(&[
                &format!("{ty}::from_le_bytes({x}.to_le_bytes()) == {x}"),
                &format!("{ty}::from_be_bytes({x}.to_be_bytes()) == {x}"),
                &format!("{ty}::from_le_bytes({x}.to_be_bytes().reverse()) == {x}"),
                &format!(
                    "{ty}::from_be_bytes({x}.to_be_bytes()).to_le_bytes() == {x}.to_le_bytes()"
                ),
            ]);
        }
    }
    accepted(
        "const ROUNDTRIP: i64 = i64::from_le_bytes((-42 as i64).to_le_bytes())\nconst assert ROUNDTRIP == -42",
        "out += 1",
    );
}

#[test]
fn narrow_signed_results_sign_extend_as_their_type() {
    holds(&[
        "i8::from_le_bytes([0x80]) <$ 0 && i8::from_le_bytes([0x7F]) >$ 0",
        "i16::from_be_bytes([0xFF, 0xFE]) <$ 0 && i16::from_be_bytes([0xFF, 0xFE]) == -2",
        "(i8::from_le_bytes([0xFF]) as i32) == -1 && (i16::from_le_bytes([0, 0x80]) as i32) == -32768",
        "(i8::from_le_bytes([0xFF]) as u32) == 0xFFFFFFFF",
        "(u8::from_le_bytes([0xFF]) as u32) == 255 && (u16::from_le_bytes([255, 255]) as u32) == 65535",
        "(i32::from_le_bytes([0, 0, 0, 0x80]) as i64) == -2147483648",
        "i8::from_le_bytes([0x80]).abs_diff(0) == 128",
    ]);
}

#[test]
fn comprehensions_over_chunks_build_word_tables() {
    accepted(
        concat!(
            "const SIGMA: [u32; 4] = [u32::from_le_bytes(w) for w in b\"expand 32-byte k\".chunks::<4>()]\n",
            "const assert SIGMA == [0x61707865, 0x3320646e, 0x79622d32, 0x6b206574]\n",
            "const BE: [u16; 2] = [u16::from_be_bytes(p) for p in B4.chunks::<2>()]\n",
            "const assert BE == [0x7856, 0x3412]\n",
            "const WIDE: [u64; 2] = [u64::from_le_bytes(w) for w in b\"expand 32-byte k\".chunks::<8>()]\n",
            "const assert WIDE[0] == 0x3320646e61707865 && WIDE[1] == 0x6b20657479622d32",
        ),
        "out += SIGMA[0]",
    );
    holds(&[
        "[u32::from_le_bytes(w) for w in b\"expand 32-byte k\".chunks::<4>()] == [0x61707865, 0x3320646e, 0x79622d32, 0x6b206574]",
        "[i8::from_le_bytes(w) for w in b\"\\xff\\x01\".chunks::<1>()] == [-1, 1]",
    ]);
}

#[test]
fn postfix_suffixes_chain_from_the_constructor() {
    holds(&[
        "u32::from_be_bytes(b\"ABCD\").swap_bytes() == u32::from_le_bytes(b\"ABCD\")",
        "u32::from_le_bytes(b\"expa\").to_be_bytes() == [0x61, 0x70, 0x78, 0x65]",
        "u32::from_le_bytes(b\"expa\").to_le_bytes()[0] == 0x65",
        "u32::from_le_bytes([1, 0, 0, 0]).rotate_left(4).count_ones() == 1",
        "u16::from_be_bytes([0x12, 0x34]).to_le_bytes().reverse() == [0x12, 0x34]",
        "(u32::from_le_bytes([1, 0, 0, 0]) + 1) == 2 && -i32::from_le_bytes([1, 0, 0, 0]) == -1",
        "u32::MAX == 0xFFFFFFFF && i32::MIN <$ 0 && u8::MAX == 255 && i64::MAX >$ 0",
    ]);
}

#[test]
fn const_fn_bodies_and_generic_instances_construct_integers() {
    accepted(
        concat!(
            "const fn word(b: [u8; 4]) -> u32 { u32::from_le_bytes(b) }\n",
            "const fn load<const N: u32>(b: [u8; N]) -> u32 { u32::from_be_bytes(b) }\n",
            "const fn sum<const N: u32>(b: [u8; N]) -> u32 {\n",
            "  let mut total: u32 = 0\n",
            "  for w in b.chunks::<2>() { total += u16::from_le_bytes(w) as u32 }\n",
            "  total\n",
            "}\n",
            "const fn pick(big: bool) -> i16 {\n",
            "  if big { i16::from_be_bytes([0xFF, 0xFE]) } else { i16::from_le_bytes([0xFF, 0xFE]) }\n",
            "}\n",
            "const assert word(B4) == 0x12345678 && word([1, 0, 0, 0]) == 1\n",
            "const assert load::<4>(B4) == 0x78563412 && load(B4) == 0x78563412\n",
            "const assert sum::<4>(B4) == 0x5678 + 0x1234\n",
            "const assert pick(true) == -2 && pick(false) == -257",
        ),
        "out += word(B4)",
    );
    rejected(
        "const fn load<const N: u32>(b: [u8; N]) -> u32 { u32::from_be_bytes(b) }\nconst K = load::<2>(B2)",
        "`u32::from_be_bytes` expects 4 byte(s), found 2",
    );
    rejected(
        "const fn load<const N: u32>(b: [u16; N]) -> u32 { u32::from_be_bytes(b) }",
        "`u32::from_be_bytes` requires a [u8; 4] array or a 4-byte byte string",
    );
}

#[test]
fn array_lengths_and_const_arguments_accept_constructors() {
    accepted(
        concat!(
            "const fn fill<const N: u32>(v: u32) -> [u32; N] { [v; N] }\n",
            "const Z: [u32; u32::from_le_bytes([4, 0, 0, 0])] = [7; 4]\n",
            "const F = fill::<u32::from_le_bytes([3, 0, 0, 0])>(9)\n",
            "const assert len(Z) == 4 && F == [9, 9, 9]",
        ),
        "out += Z[0]",
    );
}

#[test]
fn procedure_operands_fold_and_refuse_run_time_bytes() {
    accepted("", "out ^= u32::from_le_bytes(b\"expa\")");
    accepted("", "out += u32::from_be_bytes(B4).swap_bytes()");
    accepted(
        "",
        "out += u32::from_le_bytes([1, 0, 0, 0]) + (u8::from_le_bytes([2]) as u32)",
    );
    fails(
        "x: u32",
        "out += u32::from_le_bytes(x)",
        "argument or value is not constant",
    );
    fails(
        "",
        "out += u32::from_le_bytes(out)",
        "argument or value is not constant",
    );
}

#[test]
fn match_patterns_accept_constructors_and_scalar_limits() {
    accepted(
        "x: u32",
        "match x { u32::from_le_bytes([1, 0, 0, 0]) => { out += 1 }, u32::MAX => { out += 2 }, _ => { out += 3 } }",
    );
}

#[test]
fn invalid_targets_and_arities_are_reported() {
    for (declaration, message) in [
        (
            "const K = bool::from_le_bytes([1])",
            "`bool::from_le_bytes` requires an integer scalar type, not bool",
        ),
        (
            "const K = bool::from_be_bytes(b\"a\")",
            "`bool::from_be_bytes` requires an integer scalar type, not bool",
        ),
        (
            "const K = u32::unknown([1, 2, 3, 4])",
            "unknown scalar associated function `u32::unknown`",
        ),
        (
            "const K = u32::nope()",
            "unknown scalar associated function `u32::nope`",
        ),
        (
            "const K = u32::MAX(1)",
            "unknown scalar associated function `u32::MAX`",
        ),
        (
            "const K = u32::from_le_bytes()",
            "`u32::from_le_bytes` expects 1 argument, found 0",
        ),
        (
            "const K = u32::from_le_bytes(B4, B4)",
            "`u32::from_le_bytes` expects 1 argument, found 2",
        ),
        (
            "const K = u32::from_le_bytes::<4>(b\"expa\")",
            "`u32::from_le_bytes` takes no const arguments",
        ),
        (
            "const K = i64::from_be_bytes::<1>(b\"12345678\")",
            "`i64::from_be_bytes` takes no const arguments",
        ),
    ] {
        rejected(declaration, message);
    }
}

#[test]
fn wrong_byte_counts_are_reported() {
    for (declaration, message) in [
        (
            "const K = u32::from_le_bytes([1, 2, 3])",
            "`u32::from_le_bytes` expects 4 byte(s), found 3",
        ),
        (
            "const K = u32::from_le_bytes(b\"ab\")",
            "`u32::from_le_bytes` expects 4 byte(s), found 2",
        ),
        (
            "const K = u8::from_be_bytes(b\"\")",
            "`u8::from_be_bytes` expects 1 byte(s), found 0",
        ),
        (
            "const K = u16::from_be_bytes(b\"\")",
            "`u16::from_be_bytes` expects 2 byte(s), found 0",
        ),
        (
            "const K = u16::from_le_bytes(B4)",
            "`u16::from_le_bytes` expects 2 byte(s), found 4",
        ),
        (
            "const K = u64::from_le_bytes(B4)",
            "`u64::from_le_bytes` expects 8 byte(s), found 4",
        ),
        (
            "const K = i8::from_le_bytes([1, 2])",
            "`i8::from_le_bytes` expects 1 byte(s), found 2",
        ),
        (
            "const K = i64::from_be_bytes(b\"123456789\")",
            "`i64::from_be_bytes` expects 8 byte(s), found 9",
        ),
    ] {
        rejected(declaration, message);
    }
}

#[test]
fn non_byte_arguments_are_reported() {
    for (declaration, message) in [
        (
            "const K = u32::from_le_bytes([256, 0, 0, 0])",
            "`u32::from_le_bytes` byte 256 is outside the u8 range 0..=255",
        ),
        (
            "const K = u32::from_le_bytes([-1, 0, 0, 0])",
            "`u32::from_le_bytes` byte -1 is outside the u8 range 0..=255",
        ),
        (
            "const K = u32::from_le_bytes([1 as u16, 2, 3, 4])",
            "`u32::from_le_bytes` requires a [u8; 4] array or a 4-byte byte string",
        ),
        (
            "const K = u16::from_le_bytes([-1 as i8, 0])",
            "`u16::from_le_bytes` requires a [u8; 2] array or a 2-byte byte string",
        ),
        (
            "const K = u16::from_le_bytes([1 as u16, 0])",
            "`u16::from_le_bytes` requires a [u8; 2] array or a 2-byte byte string",
        ),
        (
            "const K = u8::from_le_bytes([true])",
            "`u8::from_le_bytes` requires a [u8; 1] array or a 1-byte byte string",
        ),
        (
            "const K = u32::from_le_bytes(W4)",
            "`u32::from_le_bytes` requires a [u8; 4] array or a 4-byte byte string",
        ),
        (
            "const K = u8::from_le_bytes(PS)",
            "`u8::from_le_bytes` requires a [u8; 1] array or a 1-byte byte string",
        ),
        (
            "const K = u16::from_le_bytes(TS)",
            "`u16::from_le_bytes` requires a [u8; 2] array or a 2-byte byte string",
        ),
        (
            "const K = u16::from_le_bytes([[1, 2], [3, 4]])",
            "`u16::from_le_bytes` requires a [u8; 2] array or a 2-byte byte string",
        ),
        (
            "const K = u32::from_le_bytes(4)",
            "`u32::from_le_bytes` requires a [u8; 4] array or a 4-byte byte string",
        ),
        (
            "const K = u32::from_le_bytes(4 as u32)",
            "`u32::from_le_bytes` requires a [u8; 4] array or a 4-byte byte string",
        ),
        (
            "const K = u32::from_le_bytes((1, 2, 3, 4))",
            "`u32::from_le_bytes` requires a [u8; 4] array or a 4-byte byte string",
        ),
    ] {
        rejected(declaration, message);
    }
}

#[test]
fn edition_2026_has_no_scalar_associated_calls() {
    let source = "const K = u32::from_le_bytes([1, 0, 0, 0])\nout\nprocedure main\n  out += K\n";
    assert!(parse_checked(source).is_err());
}
