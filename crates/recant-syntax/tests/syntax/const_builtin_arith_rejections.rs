//! Consolidated arithmetic, shift, overflow, widening, and cast rejection tests.

use crate::check_harness::reject_const;

const TYPES: &str = concat!(
    "edition \"2027\"\n",
    "struct Point { x: u32, y: u32 }\n",
    "const WS: [u32; 4] = [10, 20, 30, 40]\n",
    "const FLAGS: [[bool; 2]; 2] = [[true, false], [false, false]]\n",
);

fn rejected(decls: &str, needle: &str) {
    reject_const(TYPES, decls, needle);
}

fn probe(expr: &str, needle: &str) {
    let decl = format!(
        "const fn probe(a: u8, s: i8, w: u64, flag: bool, p: Point) -> u32 {{\n  let value = {expr}\n  1\n}}"
    );
    rejected(&decl, needle);
}

fn fails(expr: &str, needle: &str) {
    rejected(&format!("const K = {expr}"), needle);
    let decl = format!(
        "const fn probe(n: u32) -> u32 {{\n  let value = {expr}\n  n\n}}\nconst K = probe(1)"
    );
    rejected(&decl, needle);
}

#[test]
fn overflowing_carry_and_euclid_methods_reject_bad_operands() {
    let scalar = "integer scalar receiver";
    let unknown = "unknown const receiver method";
    let no_const = "takes no const arguments";
    let one_of_zero = "expects 1 argument(s), found 0";
    let one_of_two = "expects 1 argument(s), found 2";
    for method in [
        "overflowing_add",
        "overflowing_sub",
        "overflowing_mul",
        "div_euclid",
        "rem_euclid",
    ] {
        probe(&format!("flag.{method}(a)"), "not bool");
        probe(&format!("a.{method}(flag)"), "not bool");
        probe(&format!("a.{method}(s)"), "type");
        probe(&format!("a.{method}()"), one_of_zero);
        probe(&format!("a.{method}(a, a)"), one_of_two);
        probe(&format!("a.{method}::<1>(a)"), no_const);
        probe(&format!("[a, a].{method}(a)"), scalar);
    }
    for method in ["overflowing_add", "overflowing_sub", "overflowing_mul"] {
        probe(&format!("(a, flag).{method}(a)"), unknown);
    }
    probe("flag.overflowing_neg()", "not bool");
    probe("a.overflowing_neg(a)", "expects 0 argument(s), found 1");
    probe("a.overflowing_neg::<1>()", no_const);
    probe("[a].overflowing_neg()", scalar);
    for (method, flag) in [("carrying_add", "carry"), ("borrowing_sub", "borrow")] {
        let unsigned = format!("`.{method}()` requires an unsigned u8, u16, u32, or u64 receiver");
        let boolean = format!("`.{method}(rhs, {flag})` requires a bool {flag}");
        probe(&format!("s.{method}(s, flag)"), &unsigned);
        probe(&format!("(1 as i64).{method}(2, true)"), &unsigned);
        probe(&format!("3.{method}(s, flag)"), &unsigned);
        probe(&format!("flag.{method}(a, flag)"), "not bool");
        probe(&format!("a.{method}(flag, flag)"), "not bool");
        probe(&format!("a.{method}(a, a)"), &boolean);
        probe(&format!("a.{method}(a, 1)"), &boolean);
        probe(&format!("a.{method}(a, [flag])"), &boolean);
        probe(&format!("a.{method}(w, flag)"), "type");
        probe(&format!("a.{method}(a)"), "expects 2 argument(s), found 1");
        let extra = format!("a.{method}(a, flag, flag)");
        probe(&extra, "expects 2 argument(s), found 3");
        probe(&format!("a.{method}::<1>(a, flag)"), no_const);
        probe(&format!("[a].{method}(a, flag)"), scalar);
        rejected(&format!("const K = (1 as u8).{method}(1, 1)"), &boolean);
        let signed_decl = format!("const K = (1 as i16).{method}(1, true)");
        rejected(&signed_decl, &unsigned);
    }
    rejected(
        "const K = (1 as u8).overflowing_add(1 as u16)",
        "type mismatch",
    );
    rejected(
        "const K = (1 as u8).overflowing_add(256)",
        "outside the scalar type range",
    );
    for method in ["div_euclid", "rem_euclid"] {
        let typed = format!("`.{method}()` needs a typed integer receiver");
        for decl in [
            format!("const K = (-7).{method}(2)"),
            format!("const K = 7.{method}(-2)"),
            format!("const K = 0x100000000.{method}(2)"),
            format!("const K = 2.{method}(0x100000000)"),
        ] {
            rejected(&decl, &typed);
        }
        for recv in ["7", "(7 as u8)", "(7 as i64)", "u64::MAX", "i8::MIN"] {
            rejected(&format!("const K = {recv}.{method}(0)"), "zero divisor");
        }
        for ty in ["i8", "i16", "i32", "i64"] {
            let ovf = format!("const K = {ty}::MIN.{method}(-1)");
            rejected(&ovf, "overflows the receiver type");
        }
        let mis = format!("const K = (1 as i8).{method}(1 as i16)");
        rejected(&mis, "type mismatch");
        let oob = format!("const K = (1 as u8).{method}(256)");
        rejected(&oob, "outside the scalar type range");
        rejected(&format!("const K = WS.{method}(1)"), scalar);
        probe(&format!("s.{method}(w)"), "type");
        probe(&format!("p.{method}(a)"), unknown);
    }
}

#[test]
fn widening_and_shift_methods_reject_bad_operands() {
    let scalar = "integer scalar receiver";
    let unknown = "unknown const receiver method";
    let no_const = "takes no const arguments";
    for (method, args, extra, short) in [
        ("widening_mul", "a", "a, a", ""),
        ("carrying_mul", "a, a", "a, a, a", "a"),
    ] {
        let unsigned = format!("`.{method}()` requires an unsigned u8, u16, u32, or u64 receiver");
        let typed = format!("`.{method}()` needs a typed integer receiver");
        let ones = args.replace('a', "1");
        for ty in ["i8", "i16", "i32", "i64"] {
            let signed_lit = format!("const K = (5 as {ty}).{method}({ones})");
            rejected(&signed_lit, &unsigned);
            rejected(&format!("const K = {ty}::MIN.{method}({ones})"), &unsigned);
        }
        let s_args = args.replace('a', "s");
        let flag_args = args.replacen('a', "flag", 1);
        let w_args = args.replace('a', "w");
        probe(&format!("s.{method}({s_args})"), &unsigned);
        probe(&format!("7.{method}({s_args})"), &unsigned);
        probe(&format!("flag.{method}({args})"), "not bool");
        probe(&format!("a.{method}({flag_args})"), "not bool");
        probe(&format!("a.{method}({w_args})"), "type");
        probe(&format!("w.{method}({args})"), "type");
        probe(&format!("a.{method}({s_args})"), "type");
        probe(&format!("[a, a].{method}({args})"), scalar);
        probe(&format!("p.{method}({args})"), unknown);
        probe(&format!("a.{method}({extra})"), "argument(s), found");
        probe(&format!("a.{method}({short})"), "argument(s), found");
        probe(&format!("a.{method}::<1>({args})"), no_const);
        rejected(&format!("const K = (-5).{method}({ones})"), &typed);
        rejected(&format!("const K = 0x100000000.{method}({ones})"), &typed);
        let big = ones.replacen('1', "0x100000000", 1);
        rejected(&format!("const K = 5.{method}({big})"), &typed);
        let wide = ones.replacen('1', "(1 as u16)", 1);
        let mis = format!("const K = (5 as u8).{method}({wide})");
        rejected(&mis, "type mismatch");
        let oob = ones.replacen('1', "256", 1);
        let range = format!("const K = (5 as u8).{method}({oob})");
        rejected(&range, "outside the scalar type range");
        rejected(&format!("const K = WS.{method}({ones})"), scalar);
        rejected(&format!("const K = 5.{method}::<1>({ones})"), no_const);
    }
    probe("a.carrying_mul(a, flag)", "not bool");
    probe("a.carrying_mul(a, w)", "type");
    rejected("const K = 5.carrying_mul(1, true)", "not bool");
    rejected(
        "const K = 5.carrying_mul(1, 0x100000000)",
        "needs a typed integer receiver",
    );
    rejected(
        "const K = 5.widening_mul()",
        "expects 1 argument(s), found 0",
    );
    rejected(
        "const K = 5.carrying_mul(1)",
        "expects 2 argument(s), found 1",
    );
    probe("a.widening_mul(a).count_ones()", "");
    probe("a.widening_mul(a).2", "");

    let range_msg = "const argument is outside u32 range";
    let u32_msg = "expected a u32 const argument";
    let scalar_arg = "expected a constant scalar";
    let fn_mis = "const fn scalar type mismatch";
    for method in [
        "wrapping_shl",
        "wrapping_shr",
        "overflowing_shl",
        "overflowing_shr",
        "unbounded_shl",
        "unbounded_shr",
    ] {
        let typed = format!("`.{method}()` needs a typed integer receiver");
        for recv in ["7", "(7 as u8)", "(7 as i64)", "u64::MAX", "i8::MIN"] {
            for count in ["-1", "(-1)", "4294967296", "0x100000000"] {
                rejected(&format!("const K = {recv}.{method}({count})"), range_msg);
            }
            for count in ["(1 as i32)", "(1 as u8)", "(1 as u64)", "(1 as i8)", "true"] {
                rejected(&format!("const K = {recv}.{method}({count})"), u32_msg);
            }
            rejected(&format!("const K = {recv}.{method}([1])"), scalar_arg);
        }
        for count in ["s", "a", "w", "flag"] {
            probe(&format!("a.{method}({count})"), fn_mis);
            probe(&format!("s.{method}({count})"), fn_mis);
        }
        probe(&format!("a.{method}([1])"), scalar_arg);
        probe(&format!("a.{method}(p)"), scalar_arg);
        probe(&format!("flag.{method}(1)"), "not bool");
        probe(&format!("[a, a].{method}(1)"), scalar);
        probe(&format!("p.{method}(1)"), unknown);
        probe(&format!("a.{method}()"), "expects 1 argument(s), found 0");
        let two = format!("a.{method}(1, 2)");
        probe(&two, "expects 1 argument(s), found 2");
        probe(&format!("a.{method}::<1>(1)"), no_const);
        rejected(&format!("const K = (-5).{method}(1)"), &typed);
        rejected(&format!("const K = 0x100000000.{method}(1)"), &typed);
        rejected(&format!("const K = WS.{method}(1)"), scalar);
        rejected(&format!("const K = FLAGS[0][0].{method}(1)"), "not bool");
        rejected(&format!("const K = 5.{method}::<1>(1)"), no_const);
    }
    probe("a.overflowing_shl(1).wrapping_shl(1)", "");
    probe("a.overflowing_shr(1).1.wrapping_shr(1)", "not bool");
    for method in ["rotate_left", "rotate_right"] {
        rejected(&format!("const K = (7 as u8).{method}(-1)"), range_msg);
        rejected(&format!("const K = (7 as u8).{method}(1 as u8)"), u32_msg);
        probe(&format!("a.{method}(s)"), fn_mis);
    }
}

#[test]
fn power_division_and_sign_cast_methods_reject_bad_operands() {
    let unsigned = "requires an unsigned u8, u16, u32, or u64 receiver";
    let signed = "requires a signed i8, i16, i32, or i64 receiver";
    let untyped = "needs a typed integer receiver";
    let scalar = "requires an integer scalar receiver";
    let zero_div = "with a zero divisor is undefined";
    for (expr, msg) in [
        ("(5 as i8).cast_signed()", unsigned),
        ("i64::MIN.cast_signed()", unsigned),
        ("(5 as i16).cast_signed()", unsigned),
        ("(5 as i32).cast_signed()", unsigned),
        ("5.cast_signed()", unsigned),
        ("(-5).cast_signed()", unsigned),
        ("(5 as u8).cast_unsigned()", signed),
        ("u64::MAX.cast_unsigned()", signed),
        ("(5 as u16).cast_unsigned()", signed),
        ("(5 as u32).cast_unsigned()", signed),
        ("5.cast_unsigned()", signed),
        ("(-5).cast_unsigned()", signed),
        ("[1 as u8, 2].cast_signed()", scalar),
        ("b\"hi\".cast_signed()", scalar),
        ("(1 as i8, 2).cast_unsigned()", ""),
        ("(5 as u8).cast_signed(1)", "expects 0 argument(s), found 1"),
        ("(5 as i8).cast_unsigned::<1>()", "takes no const arguments"),
        ("5.wrapping_pow(2)", untyped),
        ("5.saturating_pow(2)", untyped),
        ("(-5).overflowing_pow(2)", untyped),
        ("5.wrapping_div(2)", untyped),
        ("5.wrapping_rem(2 as u8)", untyped),
        ("(-5).wrapping_div_euclid(2)", untyped),
        ("5.wrapping_rem_euclid(2)", untyped),
        ("[1 as u8, 2].saturating_pow(2)", scalar),
        ("b\"hi\".wrapping_div(2)", scalar),
        ("(5 as u8).wrapping_pow(-1)", "requires a u32 exponent"),
        (
            "(5 as u8).saturating_pow(4294967296)",
            "requires a u32 exponent",
        ),
        ("(5 as u8).overflowing_pow(2 as u8)", ""),
        ("(5 as i8).wrapping_pow(2 as i32)", ""),
        ("(5 as i8).wrapping_pow(true)", ""),
        ("(5 as u8).wrapping_pow()", "expects 1 argument(s), found 0"),
        (
            "(5 as u8).wrapping_pow(1, 2)",
            "expects 1 argument(s), found 2",
        ),
        ("(5 as u8).wrapping_div(0)", zero_div),
        ("(5 as i64).wrapping_rem(0)", zero_div),
        ("i8::MIN.wrapping_div_euclid(0)", zero_div),
        ("(5 as u16).wrapping_rem_euclid(0 as u16)", zero_div),
        ("(5 as u8).wrapping_div(2 as u16)", "type mismatch"),
        ("(5 as i8).wrapping_rem(2 as u8)", "type mismatch"),
        (
            "(5 as u8).wrapping_div(300)",
            "outside the scalar type range",
        ),
        (
            "(5 as u8).wrapping_rem_euclid(-1)",
            "outside the scalar type range",
        ),
        ("(5 as u8).wrapping_div(true)", ""),
        ("(5 as u8).wrapping_div()", "expects 1 argument(s), found 0"),
    ] {
        fails(expr, msg);
    }
    for method in [
        "cast_signed()",
        "cast_unsigned()",
        "wrapping_pow(2)",
        "saturating_pow(2)",
        "overflowing_pow(2).0",
        "wrapping_div(flag)",
        "wrapping_rem(flag)",
        "wrapping_div_euclid(flag)",
        "wrapping_rem_euclid(flag)",
    ] {
        let decl = format!("const fn probe(flag: bool) -> bool {{ flag.{method} }}");
        rejected(&decl, "requires an integer receiver, not bool");
    }
}
