//! Consolidated rejection tests for edition 2027 const built-in methods.

use crate::check_harness::{reject_const, reject_const_code};
use recant_syntax::parse_checked;

const TYPES: &str = concat!(
    "edition \"2027\"\n",
    "struct Point { x: u32, y: u32 }\n",
    "enum Mode { Fast, Slow }\n",
    "const A: [u32; 3] = [1, 2, 3]\n",
    "const ONE: [u32; 1] = [7]\n",
    "const BY: [u8; 4] = [0x41, 0x62, 0x30, 0x20]\n",
    "const W: [u16; 2] = [0x41, 0x61]\n",
    "const I: [i8; 2] = [0x41, 0x61]\n",
    "const LONG: [i64; 2] = [-1, 5]\n",
    "const FLAGS: [bool; 2] = [true, false]\n",
    "const GRID: [[u32; 3]; 2] = [[1, 2, 3], [4, 5, 6]]\n",
    "const G: [[u8; 2]; 2] = [[1, 2], [3, 4]]\n",
    "const CUBIC: [[i64; 3]; 3] = [[-1, 0, 1], [2, 3, 4], [5, 6, 7]]\n",
    "const CUBE: [[[u32; 2]; 2]; 1] = [[[1, 2], [3, 4]]]\n",
    "const PS: [Point; 2] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]\n",
    "const TS: [(u8, u16); 2] = [(1, 10), (2, 20)]\n",
    "const MS: [Mode; 2] = [Mode::Fast, Mode::Slow]\n",
    "const P: Point = Point { x: 1, y: 2 }\n",
    "const T: (u8, u16) = (1, 2)\n",
    "const B: bool = true\n",
    "const C: u8 = 0x61\n",
    "const U16: u16 = 0x61\n",
    "const WD: word = 0x61\n",
);

fn rejected(decls: &str, needle: &str) {
    reject_const(TYPES, decls, needle);
}

fn invalid_const(decls: &str) {
    reject_const_code(TYPES, decls);
}

fn probe(expr: &str, needle: &str) {
    let decl = format!(
        "const fn probe(a: u8, s: i8, w: u64, flag: bool, p: Point) -> u32 {{\n  let value = {expr}\n  1\n}}"
    );
    rejected(&decl, needle);
}

#[test]
fn edition_2026_and_struct_enum_receivers_are_rejected() {
    for expr in [
        "(5 as u8).wrapping_add(1)",
        "(5 as u8).midpoint(1)",
        "[1, 2].set(0, 3)",
        "(65 as u8).is_ascii_digit()",
        "(5 as u8).overflowing_add(1)",
        "(7 as u8).div_euclid(2)",
        "(5 as u8).widening_mul(2)",
        "(5 as u8).wrapping_pow(2)",
        "(5 as u8).cast_signed()",
        "[1, 2].split_first()",
        "[[1, 2]].transpose()",
    ] {
        let legacy =
            format!("edition \"2026\"\nconst N = {expr}\nu32 out\nprocedure main\n  out += 1\n");
        assert!(parse_checked(&legacy).is_err(), "{expr}");
    }
    for decl in [
        "const K = P.wrapping_add(1)",
        "const K = Mode::Fast.saturating_add(1)",
        "const K = P.midpoint(1)",
        "const K = Mode::Fast.isqrt()",
        "const fn f(x: i32) -> i32 { x.div_ceil(2) }",
        "const fn g(x: bool) -> bool { x.wrapping_neg() }",
        "const fn h(x: [u32; 2]) -> u32 { x.wrapping_add(1) }",
        "const fn k(x: u8, y: u16) -> u8 { x.saturating_add(y) }",
        "const fn f(x: i32) -> bool { x.is_multiple_of(2) }",
        "const fn g(x: bool) -> u32 { x.leading_ones() }",
        "const fn h(x: [u32; 2]) -> u32 { x.ilog10() }",
        "const fn k(x: u8, y: u16) -> u8 { x.midpoint(y) }",
        "const fn r<const N: u32>(a: [u32; N]) -> u32 { a.repeat::<0>().len() }",
        "const fn s(x: u32) -> u32 { x.repeat::<2>() }",
    ] {
        invalid_const(decl);
    }
}

#[test]
fn ascii_and_sequence_update_methods_reject_bad_receivers_and_arities() {
    for call in [
        "is_ascii()",
        "to_ascii_uppercase()",
        "to_ascii_lowercase()",
        "eq_ignore_ascii_case(65)",
        "is_ascii_digit()",
        "is_ascii_alphabetic()",
        "is_ascii_alphanumeric()",
        "is_ascii_hexdigit()",
        "is_ascii_uppercase()",
        "is_ascii_lowercase()",
        "is_ascii_whitespace()",
        "is_ascii_control()",
        "is_ascii_graphic()",
        "is_ascii_punctuation()",
    ] {
        let method = call.split('(').next().unwrap();
        let byte_msg = format!("`.{method}()` requires a u8, [u8; N], or byte string receiver");
        for recv in [
            "65",
            "b\"hi\"[0]",
            "(65 as i8)",
            "(65 as u16)",
            "(300 as u16)",
            "U16",
            "(65 as u32)",
            "(65 as i32)",
            "(65 as u64)",
            "(65 as i64)",
            "WD",
            "B",
            "W",
            "I",
            "A",
            "G",
            "GRID",
            "FLAGS",
            "LONG",
            "PS",
            "TS",
            "MS",
            "[65, 66]",
        ] {
            rejected(&format!("const K = {recv}.{call}"), &byte_msg);
        }
        for recv in ["P", "T", "Mode::Fast"] {
            invalid_const(&format!("const K = {recv}.{call}"));
        }
        for param in [
            "i8",
            "u16",
            "u32",
            "i32",
            "u64",
            "i64",
            "word",
            "bool",
            "[u16; 2]",
            "[i8; 2]",
            "[u32; 2]",
            "[Point; 2]",
        ] {
            let decl = format!("const fn f(x: {param}) -> u32 {{ let y = x.{call}\n 1 }}");
            rejected(&decl, &byte_msg);
        }
        let generic =
            format!("const fn f<const N: u32>(x: [u16; N]) -> u32 {{ let y = x.{call}\n 1 }}");
        rejected(&generic, &byte_msg);
    }
    let zero_args = "expects 0 argument(s), found 1";
    let no_const = "takes no const arguments";
    for name in [
        "is_ascii",
        "to_ascii_uppercase",
        "to_ascii_lowercase",
        "is_ascii_digit",
        "is_ascii_alphabetic",
        "is_ascii_alphanumeric",
        "is_ascii_hexdigit",
        "is_ascii_uppercase",
        "is_ascii_lowercase",
        "is_ascii_whitespace",
        "is_ascii_control",
        "is_ascii_graphic",
        "is_ascii_punctuation",
    ] {
        rejected(&format!("const K = C.{name}(1)"), zero_args);
        rejected(&format!("const K = BY.{name}(BY)"), zero_args);
        rejected(&format!("const K = C.{name}::<1>()"), no_const);
        let pred_msg = format!("`.{name}()` requires a u8, [u8; N], or byte string receiver");
        for recv in ["[w, w]", "[flag]", "[s]", "(1 as u16)"] {
            probe(&format!("{recv}.{name}()"), &pred_msg);
        }
        probe(&format!("p.{name}()"), "unknown const receiver method");
        probe(&format!("a.{name}(a)"), zero_args);
        probe(&format!("a.{name}::<1>()"), no_const);
        rejected(
            &format!("const fn f(u: u32) -> u32 {{ let y = u.{name}()\n 1 }}\nconst K: u32 = f(1)"),
            &pred_msg,
        );
        rejected(
            &format!(
                "const fn f(w: [u16; 2]) -> u32 {{ let y = w.{name}()\n 1 }}\nconst K: u32 = f(W)"
            ),
            &pred_msg,
        );
    }
    let seq_msg = "requires a constant array or byte string receiver";
    for method in ["set(0, 1)", "swap(0, 1)", "fill(1)"] {
        for recv in ["5", "C", "(5 as u32)", "WD", "B"] {
            rejected(&format!("const K = {recv}.{method}"), seq_msg);
        }
        for recv in ["P", "T", "Mode::Fast", "MS[0]"] {
            invalid_const(&format!("const K = {recv}.{method}"));
        }
        let decl = format!("const fn f(x: u32) -> u32 {{ x.{method} }}");
        rejected(&decl, seq_msg);
    }
    for call in [
        "A.set::<1>(0, 1)",
        "A.swap::<1>(0, 1)",
        "A.fill::<1>(1)",
        "b\"a\".to_ascii_lowercase::<1>()",
        "C.eq_ignore_ascii_case::<1>(C)",
    ] {
        rejected(&format!("const K = {call}"), no_const);
    }
    for (call, msg) in [
        ("A.set(0)", "expects 2 argument(s), found 1"),
        ("A.set(0, 1, 2)", "expects 2 argument(s), found 3"),
        ("A.set()", "expects 2 argument(s), found 0"),
        ("A.swap(0)", "expects 2 argument(s), found 1"),
        ("b\"ab\".swap(0, 1, 1)", "expects 2 argument(s), found 3"),
        ("A.fill()", "expects 1 argument(s), found 0"),
        ("A.fill(1, 2)", "expects 1 argument(s), found 2"),
        (
            "b\"a\".to_ascii_lowercase(1)",
            "expects 0 argument(s), found 1",
        ),
        ("C.eq_ignore_ascii_case()", "expects 1 argument(s), found 0"),
        (
            "C.eq_ignore_ascii_case(C, C)",
            "expects 1 argument(s), found 2",
        ),
    ] {
        rejected(&format!("const K = {call}"), msg);
    }
}

#[test]
fn signed_methods_reject_unsigned_untyped_and_bool_receivers() {
    let scalar = "integer scalar receiver";
    let unknown = "unknown const receiver method";
    let zero_args = "expects 0 argument(s), found 1";
    let no_const = "takes no const arguments";
    for method in [
        "is_positive",
        "is_negative",
        "saturating_abs",
        "saturating_neg",
        "unsigned_abs",
        "wrapping_abs",
        "overflowing_abs",
        "cast_unsigned",
    ] {
        let signed = format!("`.{method}()` requires a signed i8, i16, i32, or i64 receiver");
        for recv in ["a", "w", "5", "(-5)", "(1 as u16)", "(1 as u32)"] {
            probe(&format!("{recv}.{method}()"), &signed);
        }
        for recv in ["5", "(-5)", "0x100000000", "(5 as u8)", "u64::MAX", "A[0]"] {
            rejected(&format!("const K = {recv}.{method}()"), &signed);
        }
        probe(&format!("flag.{method}()"), "not bool");
        probe(&format!("[s].{method}()"), scalar);
        probe(&format!("p.{method}()"), unknown);
        probe(&format!("s.{method}(s)"), zero_args);
        probe(&format!("s.{method}::<1>()"), no_const);
        rejected(&format!("const K = LONG.{method}()"), scalar);
        rejected(&format!("const K = CUBIC.{method}()"), scalar);
        rejected(&format!("const K = FLAGS[0].{method}()"), "not bool");
    }
    probe("s.unsigned_abs().is_negative()", "requires a signed");
    probe("s.is_positive().is_negative()", "not bool");
    probe("s.overflowing_abs().wrapping_abs()", "");
    probe("s.overflowing_abs().1.wrapping_abs()", "not bool");
    probe("s.unsigned_abs().wrapping_abs()", "requires a signed");
}

#[test]
fn split_and_transpose_reject_bad_shapes_and_receivers() {
    let unknown = "unknown const receiver method";
    let zero_args = "expects 0 argument(s), found 1";
    let no_const = "takes no const arguments";
    for method in ["split_first", "split_last"] {
        let zero = format!("`.{method}()` would produce a zero-length array");
        let empty = format!("`.{method}()` cannot take an empty byte string");
        let seq = format!("`.{method}()` requires a constant array or byte string receiver");
        for decl in [
            format!("const K = ONE.{method}()"),
            format!("const K = [1].{method}()"),
            format!("const K = [[1, 2]].{method}()"),
            format!("const K = PS.take::<1>().{method}()"),
            format!(
                "const fn each<const N: u32>(items: [u32; N]) -> u32 {{ items.{method}().0.len() + 1 }}\nconst K = each([1])"
            ),
        ] {
            rejected(&decl, &zero);
        }
        let side = if method == "split_first" { 1 } else { 0 };
        let chain = format!("const K = b\"x\".{method}().{side}.{method}()");
        rejected(&format!("const K = b\"\".{method}()"), &empty);
        rejected(&chain, &empty);
        probe(&format!("[a].{method}()"), &zero);
        for recv in ["a", "s", "w", "flag", "5"] {
            probe(&format!("{recv}.{method}()"), &seq);
        }
        for recv in ["5", "(5 as u8)", "A[0]", "FLAGS[0]", "i8::MIN"] {
            rejected(&format!("const K = {recv}.{method}()"), &seq);
        }
        probe(&format!("p.{method}()"), unknown);
        probe(&format!("(a, flag).{method}()"), unknown);
        probe(&format!("[a, a].{method}(a)"), zero_args);
        probe(&format!("[a, a].{method}::<1>()"), no_const);
        rejected(&format!("const K = A.{method}(1)"), zero_args);
        rejected(&format!("const K = A.{method}::<1>()"), no_const);
        let bad_ret = format!("const fn bad(items: [u32; 3]) -> [u32; 3] {{ items.{method}() }}");
        rejected(&bad_ret, "");
        let let_bad = format!(
            "const fn bad(items: [u32; 3]) -> u32 {{\n  let pair: (u32, [u32; 3]) = items.{method}()\n  1\n}}"
        );
        rejected(&let_bad, "");
    }
    let grid = "`.transpose()` requires a two-dimensional array receiver";
    for recv in [
        "A",
        "[1, 2, 3]",
        "GRID[0]",
        "b\"ab\"",
        "b\"\"",
        "7",
        "(7 as u8)",
        "A[0]",
        "FLAGS[0]",
        "GRID.flatten()",
        "CUBE[0][0]",
    ] {
        rejected(&format!("const K = {recv}.transpose()"), grid);
    }
    for recv in ["a", "s", "w", "flag", "5", "[a, a]", "[flag]", "[p, p]"] {
        probe(&format!("{recv}.transpose()"), grid);
    }
    probe("p.transpose()", unknown);
    probe("(a, flag).transpose()", unknown);
    probe("[[a, a]].transpose(a)", zero_args);
    probe("[[a, a]].transpose::<1>()", no_const);
    rejected("const K = GRID.transpose(1)", zero_args);
    rejected("const K = GRID.transpose::<1>()", no_const);
    rejected("const K = GRID.transpose::<2, 3>()", no_const);
    rejected(
        "const fn each<const N: u32>(a: [u32; N]) -> u32 { a.transpose().len() }",
        grid,
    );
    rejected(
        "const fn bad(a: [[u32; 3]; 2]) -> [[u32; 3]; 2] { a.transpose() }",
        "",
    );
    rejected(
        "const fn bad<const R: u32, const C: u32>(a: [[u32; C]; R]) -> [[u32; C]; R] { a.transpose() }",
        "",
    );
    rejected(
        "const fn bad(a: [[u32; 3]; 2]) -> u32 {\n  let turned: [[u32; 3]; 2] = a.transpose()\n  1\n}",
        "",
    );
    rejected("const K: [[u32; 3]; 2] = GRID.transpose()", "");
    probe("[[a, a]].transpose().count_ones()", "");
}
