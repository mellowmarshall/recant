#![doc = "Edition 2027 const built-ins v11: widening and carrying multiplication, wrapping and overflowing abs, wrapping, overflowing and unbounded shifts, and the transpose of a 2D+ array through the source compiler."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const TYPES: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nenum Mode { Off, On }\nconst WS: [u32; 4] = [10, 20, 30, 40]\nconst GRID: [[u32; 3]; 2] = [[1, 2, 3], [4, 5, 6]]\nconst SQUARE: [[u8; 2]; 2] = [[1, 2], [3, 4]]\nconst CUBIC: [[i64; 3]; 3] = [[-1, 2, 3], [4, -5, 6], [7, 8, -9]]\nconst ROW: [[u8; 4]; 1] = [[1, 2, 3, 4]]\nconst FLAGS: [[bool; 2]; 2] = [[true, false], [false, false]]\nconst WIDE: [[u64; 1]; 2] = [[0x100000000], [5]]\nconst PG: [[Point; 2]; 2] = [[Point { x: 1, y: 2 }, Point { x: 3, y: 4 }], [Point { x: 5, y: 6 }, Point { x: 7, y: 8 }]]\nconst MG: [[Mode; 3]; 1] = [[Mode::Off, Mode::On, Mode::Off]]\nconst TG: [[(u8, bool); 2]; 2] = [[(1, true), (2, false)], [(3, false), (4, true)]]\nconst CUBE: [[[u16; 2]; 3]; 4] = [[[1, 2], [3, 4], [5, 6]], [[7, 8], [9, 10], [11, 12]], [[13, 14], [15, 16], [17, 18]], [[19, 20], [21, 22], [23, 24]]]\n";

fn source(declarations: &str) -> String {
    format!("{TYPES}{declarations}\nout: u32\nfn main() {{\n  out += 1\n}}\n")
}

fn accepted(declarations: &str) {
    parse_checked(&source(declarations)).unwrap_or_else(|e| panic!("{declarations}\n{e:?}"));
}

fn holds(assertion: &str) {
    accepted(&format!("const assert {assertion}"));
}

fn rejected(declarations: &str, message: &str) {
    let errors = parse_checked(&source(declarations)).expect_err(declarations);
    assert!(
        errors
            .iter()
            .any(|e| e.code == Code::InvalidConst && e.message.contains(message)),
        "{declarations}\n{errors:?}"
    );
}

fn invalid(expression: &str, message: &str) {
    rejected(
        &format!(
            "const fn probe(a: u8, s: i8, w: u64, flag: bool, p: Point) -> u32 {{\n  let value = {expression}\n  1\n}}"
        ),
        message,
    );
}

fn all_hold(ty: &str, terms: &[String]) {
    let declarations: String = terms
        .chunks(16)
        .map(|chunk| format!("const assert {}\n", chunk.join(" && ")))
        .collect();
    parse_checked(&source(&declarations)).unwrap_or_else(|e| panic!("{ty}: {e:?}\n{declarations}"));
}

macro_rules! literal {
    ($t:ty, $value:expr) => {{
        let value: $t = $value;
        if value == <$t>::MIN && <$t>::MIN != 0 {
            format!("{}::MIN", stringify!($t))
        } else if value == <$t>::MAX {
            format!("{}::MAX", stringify!($t))
        } else {
            format!("({value} as {})", stringify!($t))
        }
    }};
}

macro_rules! widening {
    ($($t:ty),*) => {$(
        let edges: [$t; 7] = [0, 1, 2, 7, <$t>::MAX / 3, <$t>::MAX - 1, <$t>::MAX];
        let half = |wide: u128| literal!($t, wide as $t);
        let mut terms = Vec::new();
        for a in edges {
            for b in edges {
                let (x, y) = (literal!($t, a), literal!($t, b));
                let product = u128::from(a) * u128::from(b);
                terms.push(format!(
                    "{x}.widening_mul({y}) == ({}, {})",
                    half(product),
                    half(product >> <$t>::BITS)
                ));
                for carry in [0, 1, <$t>::MAX] {
                    let sum = product + u128::from(carry);
                    terms.push(format!(
                        "{x}.carrying_mul({y}, {}) == ({}, {})",
                        literal!($t, carry),
                        half(sum),
                        half(sum >> <$t>::BITS)
                    ));
                }
            }
        }
        all_hold(stringify!($t), &terms);
        accepted(&format!(
            "const fn full(x: {t}, y: {t}) -> ({t}, {t}) {{ x.widening_mul(y) }}\nconst fn step(x: {t}, y: {t}, carry: {t}) -> {t} {{\n  let pair: ({t}, {t}) = x.carrying_mul(y, carry)\n  let (low, high) = x.carrying_mul(y, carry)\n  if pair.0 == low && pair.1 == high {{ high }} else {{ 0 }}\n}}\nconst assert full({t}::MAX, {t}::MAX) == (1, {t}::MAX - 1) && full(3, 5).0 == 15 && full(3, 5).1 == 0\nconst assert step({t}::MAX, {t}::MAX, {t}::MAX) == {t}::MAX && step(2, 3, 4) == 0\nconst assert {t}::MAX.carrying_mul({t}::MAX, {t}::MAX) == (0, {t}::MAX)\nconst assert {t}::MAX.widening_mul(2).1.count_ones() == 1 && {t}::MAX.widening_mul(2).0.trailing_zeros() == 1",
            t = stringify!($t)
        ));
        rejected(
            &format!("const fn bad(x: {t}) -> {t} {{ x.widening_mul(x) }}", t = stringify!($t)),
            "",
        );
        rejected(
            &format!("const fn bad(x: {t}) -> ({t}, bool) {{ x.carrying_mul(x, x) }}", t = stringify!($t)),
            "",
        );
    )*};
}

macro_rules! absolute {
    ($($t:ty),*) => {$(
        let edges: [$t; 9] = [<$t>::MIN, <$t>::MIN + 1, -5, -1, 0, 1, 5, <$t>::MAX - 1, <$t>::MAX];
        let mut terms = Vec::new();
        for a in edges {
            let x = literal!($t, a);
            let (value, flag) = a.overflowing_abs();
            terms.push(format!("{x}.wrapping_abs() == {}", literal!($t, a.wrapping_abs())));
            terms.push(format!("{x}.overflowing_abs() == ({}, {flag})", literal!($t, value)));
        }
        all_hold(stringify!($t), &terms);
        accepted(&format!(
            "const fn size(x: {t}) -> {t} {{\n  let value: {t} = x.wrapping_abs()\n  value\n}}\nconst fn checked(x: {t}) -> {t} {{\n  let pair: ({t}, bool) = x.overflowing_abs()\n  let (value, wrapped) = x.overflowing_abs()\n  if wrapped || pair.1 {{ {t}::MAX }} else {{ value }}\n}}\nconst assert size({t}::MIN) == {t}::MIN && size(-5) == 5 && size(5) == 5 && size(0) == 0\nconst assert checked({t}::MIN) == {t}::MAX && checked(-5) == 5 && checked({t}::MAX) == {t}::MAX\nconst assert {t}::MIN.wrapping_abs().is_negative() && {t}::MIN.overflowing_abs().0.wrapping_abs() == {t}::MIN",
            t = stringify!($t)
        ));
        rejected(
            &format!("const fn bad(x: {t}) -> {t} {{ x.overflowing_abs() }}", t = stringify!($t)),
            "",
        );
    )*};
}

macro_rules! shifts {
    ($(($t:ty, $edges:expr)),*) => {$(
        let edges: Vec<$t> = $edges;
        let bits = <$t>::BITS;
        let mut terms = Vec::new();
        for a in edges {
            let x = literal!($t, a);
            for n in [0, 1, 3, bits - 1, bits, bits + 1, 2 * bits + 3, u32::MAX - 1, u32::MAX] {
                let value = |v: $t| literal!($t, v);
                let (left, spilled) = a.overflowing_shl(n);
                let (right, dropped) = a.overflowing_shr(n);
                assert_eq!((spilled, dropped), (n >= bits, n >= bits));
                terms.push(format!("{x}.wrapping_shl({n}) == {}", value(a.wrapping_shl(n))));
                terms.push(format!("{x}.wrapping_shr({n}) == {}", value(a.wrapping_shr(n))));
                terms.push(format!("{x}.overflowing_shl({n}) == ({}, {spilled})", value(left)));
                terms.push(format!("{x}.overflowing_shr({n}) == ({}, {dropped})", value(right)));
                terms.push(format!("{x}.unbounded_shl({n}) == {}", value(a.unbounded_shl(n))));
                terms.push(format!("{x}.unbounded_shr({n}) == {}", value(a.unbounded_shr(n))));
            }
        }
        all_hold(stringify!($t), &terms);
        accepted(&format!(
            "const fn left(x: {t}, n: u32) -> {t} {{\n  let value: {t} = x.wrapping_shl(n)\n  let pair: ({t}, bool) = x.overflowing_shl(n)\n  let (same, spilled) = x.overflowing_shl(n)\n  if spilled && pair.1 {{ x.unbounded_shl(n) }} else if same == pair.0 {{ value }} else {{ {t}::MAX }}\n}}\nconst fn right(x: {t}, n: u32) -> {t} {{\n  let (value, dropped) = x.overflowing_shr(n)\n  if dropped {{ x.unbounded_shr(n) }} else {{ value + x.wrapping_shr(n) * 0 }}\n}}\nconst assert left(1, 1) == 2 && left(1, {t}::BITS) == 0 && left({t}::MAX, u32::MAX) == 0\nconst assert right(4, 1) == 2 && right({t}::MAX, {t}::BITS) == 0 && right({t}::MAX, 1 as u32) == {t}::MAX.unbounded_shr(1)\nconst assert (1 as {t}).wrapping_shl({t}::BITS + 1) == 2 && (1 as {t}).overflowing_shl({t}::BITS).1\nconst assert (1 as {t}).unbounded_shl({t}::BITS - 1).unbounded_shl(1) == 0 && (1 as {t}).wrapping_shl(u32::MAX).count_ones() == 1",
            t = stringify!($t)
        ));
        rejected(
            &format!("const fn bad(x: {t}) -> {t} {{ x.overflowing_shl(1) }}", t = stringify!($t)),
            "",
        );
        rejected(
            &format!("const fn bad(x: {t}) -> ({t}, bool) {{ x.unbounded_shr(1) }}", t = stringify!($t)),
            "",
        );
    )*};
}

#[test]
fn widening_and_carrying_multiplication_match_rust_on_every_unsigned_type() {
    widening!(u8, u16, u32, u64);
    for assertion in [
        "(200 as u8).widening_mul(200) == (64, 156) && (200 as u8).carrying_mul(200, 255) == (63, 157)",
        "u64::MAX.carrying_mul(u64::MAX, u64::MAX) == (0, u64::MAX)",
        "u64::MAX.widening_mul(u64::MAX) == (1, 18446744073709551614)",
        "7.widening_mul(3) == (21, 0) && 0xffffffff.widening_mul(0xffffffff) == (1, 0xfffffffe)",
        "0xffffffff.carrying_mul(0xffffffff, 0xffffffff) == (0, 0xffffffff) && 2.carrying_mul(3, 4) == (10, 0)",
        "7.widening_mul(40 as u8) == (24, 1) && 7.carrying_mul(3, 4 as u16).0 == 25",
        "WS[3].widening_mul(WS[3]).0 == 1600 && 0x10000.widening_mul(0x10000).1 == 1",
        "(255 as u8).widening_mul(255).1.widening_mul(2) == (252, 1)",
    ] {
        holds(assertion);
    }
    accepted(
        "const fn scale(limbs: [u32; 4], by: u32) -> [u32; 4] {\n  let mut result = limbs\n  let mut carry: u32 = 0\n  let mut at = 0\n  while at < 4 {\n    let (low, high) = limbs[at].carrying_mul(by, carry)\n    result[at] = low\n    carry = high\n    at += 1\n  }\n  result\n}\nconst assert scale([0xffffffff, 0xffffffff, 0, 0], 0xffffffff) == [1, 0xffffffff, 0xfffffffe, 0]\nconst LOW: u64 = u64::MAX.widening_mul(3).0\nconst PARTS: (u16, u16) = (300 as u16).widening_mul(300)\nconst assert LOW == u64::MAX - 2 && PARTS.0 == 24464 && PARTS.1 == 1",
    );
}

#[test]
fn widening_multiplication_rejects_signed_bool_and_mismatched_operands() {
    for (method, args, extra, short) in [
        ("widening_mul", "a", "a, a", ""),
        ("carrying_mul", "a, a", "a, a, a", "a"),
    ] {
        let unsigned = format!("`.{method}()` requires an unsigned u8, u16, u32, or u64 receiver");
        let typed = format!("`.{method}()` needs a typed integer receiver");
        let ones = args.replace('a', "1");
        for ty in ["i8", "i16", "i32", "i64"] {
            rejected(
                &format!("const K = (5 as {ty}).{method}({ones})"),
                &unsigned,
            );
            rejected(&format!("const K = {ty}::MIN.{method}({ones})"), &unsigned);
        }
        invalid(
            &format!("s.{method}({})", args.replace('a', "s")),
            &unsigned,
        );
        invalid(
            &format!("7.{method}({})", args.replace('a', "s")),
            &unsigned,
        );
        invalid(&format!("flag.{method}({args})"), "not bool");
        invalid(
            &format!("a.{method}({})", args.replacen('a', "flag", 1)),
            "not bool",
        );
        invalid(&format!("a.{method}({})", args.replace('a', "w")), "type");
        invalid(&format!("w.{method}({args})"), "type");
        invalid(&format!("a.{method}({})", args.replace('a', "s")), "type");
        invalid(
            &format!("[a, a].{method}({args})"),
            "integer scalar receiver",
        );
        invalid(
            &format!("p.{method}({args})"),
            "unknown const receiver method",
        );
        invalid(&format!("a.{method}({extra})"), "argument(s), found");
        invalid(&format!("a.{method}({short})"), "argument(s), found");
        invalid(
            &format!("a.{method}::<1>({args})"),
            "takes no const arguments",
        );
        rejected(&format!("const K = (-5).{method}({ones})"), &typed);
        rejected(&format!("const K = 0x100000000.{method}({ones})"), &typed);
        rejected(
            &format!(
                "const K = 5.{method}({})",
                ones.replacen('1', "0x100000000", 1)
            ),
            &typed,
        );
        rejected(
            &format!(
                "const K = (5 as u8).{method}({})",
                ones.replacen('1', "(1 as u16)", 1)
            ),
            "type mismatch",
        );
        rejected(
            &format!(
                "const K = (5 as u8).{method}({})",
                ones.replacen('1', "256", 1)
            ),
            "outside the scalar type range",
        );
        rejected(
            &format!("const K = WS.{method}({ones})"),
            "integer scalar receiver",
        );
        rejected(
            &format!("const K = 5.{method}::<1>({ones})"),
            "takes no const arguments",
        );
    }
    invalid("a.carrying_mul(a, flag)", "not bool");
    invalid("a.carrying_mul(a, w)", "type");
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
    invalid("a.widening_mul(a).count_ones()", "");
    invalid("a.widening_mul(a).2", "");
}

#[test]
fn wrapping_and_overflowing_abs_match_rust_on_every_signed_type() {
    absolute!(i8, i16, i32, i64);
    for assertion in [
        "i8::MIN.wrapping_abs() == i8::MIN && i8::MIN.overflowing_abs() == (i8::MIN, true)",
        "(-5 as i8).overflowing_abs() == (5, false) && (5 as i8).overflowing_abs() == (5, false)",
        "(0 as i8).overflowing_abs() == (0, false) && i64::MIN.overflowing_abs() == (i64::MIN, true)",
        "i64::MIN.wrapping_abs() == i64::MIN && (-9223372036854775807 as i64).wrapping_abs() == i64::MAX",
        "CUBIC[1][1].wrapping_abs() == 5 && !CUBIC[2][2].overflowing_abs().1",
        "i16::MIN.wrapping_abs().unsigned_abs() == 32768 && (-7 as i32).overflowing_abs().0.wrapping_abs() == 7",
    ] {
        holds(assertion);
    }
}

#[test]
fn wrapping_and_overflowing_abs_reject_unsigned_untyped_and_bool_receivers() {
    for method in ["wrapping_abs", "overflowing_abs"] {
        let signed = format!("`.{method}()` requires a signed i8, i16, i32, or i64 receiver");
        for receiver in ["a", "w", "5", "(-5)", "(1 as u16)", "(1 as u32)"] {
            invalid(&format!("{receiver}.{method}()"), &signed);
        }
        for receiver in ["5", "(-5)", "0x100000000", "(5 as u8)", "u64::MAX", "WS[0]"] {
            rejected(&format!("const K = {receiver}.{method}()"), &signed);
        }
        invalid(&format!("flag.{method}()"), "not bool");
        invalid(&format!("[s].{method}()"), "integer scalar receiver");
        invalid(&format!("p.{method}()"), "unknown const receiver method");
        invalid(&format!("s.{method}(s)"), "expects 0 argument(s), found 1");
        invalid(&format!("s.{method}::<1>()"), "takes no const arguments");
        rejected(
            &format!("const K = CUBIC.{method}()"),
            "integer scalar receiver",
        );
        rejected(&format!("const K = FLAGS[0][0].{method}()"), "not bool");
    }
    invalid("s.overflowing_abs().wrapping_abs()", "");
    invalid("s.overflowing_abs().1.wrapping_abs()", "not bool");
    invalid("s.unsigned_abs().wrapping_abs()", "requires a signed");
}

#[test]
fn shifts_match_rust_on_every_integer_type() {
    shifts!(
        (u8, vec![0, 1, 2, 0x5a, u8::MAX - 1, u8::MAX]),
        (u16, vec![0, 1, 2, 0x5aa5, u16::MAX - 1, u16::MAX]),
        (u32, vec![0, 1, 2, 0x5aa5_c33c, u32::MAX - 1, u32::MAX]),
        (
            u64,
            vec![0, 1, 2, 0x5aa5_c33c_0ff0_9669, u64::MAX - 1, u64::MAX]
        ),
        (i8, vec![i8::MIN, i8::MIN + 1, -5, -1, 0, 1, 5, i8::MAX]),
        (i16, vec![i16::MIN, i16::MIN + 1, -5, -1, 0, 1, 5, i16::MAX]),
        (i32, vec![i32::MIN, i32::MIN + 1, -5, -1, 0, 1, 5, i32::MAX]),
        (i64, vec![i64::MIN, i64::MIN + 1, -5, -1, 0, 1, 5, i64::MAX])
    );
    for assertion in [
        "(1 as u8).wrapping_shl(9) == 2 && (-8 as i8).wrapping_shr(1) == -4 && (-8 as i8).wrapping_shr(9) == -4",
        "(0x80 as u8).wrapping_shr(7) == 1 && i8::MIN.wrapping_shr(7) == -1 && i8::MIN.wrapping_shl(1) == 0",
        "(1 as u8).overflowing_shl(8) == (1, true) && (1 as u8).overflowing_shl(7) == (128, false)",
        "(-1 as i8).unbounded_shr(8) == -1 && (1 as i8).unbounded_shr(8) == 0 && (-1 as i8).unbounded_shl(8) == 0",
        "i64::MIN.unbounded_shr(64) == -1 && i64::MAX.unbounded_shr(64) == 0 && u64::MAX.unbounded_shr(64) == 0",
        "i64::MIN.unbounded_shr(63) == -1 && u64::MAX.unbounded_shl(63) == 0x8000000000000000",
        "1.wrapping_shl(33) == 2 && 1.overflowing_shl(32) == (1, true) && 1.unbounded_shl(32) == 0",
        "0xffffffff.wrapping_shr(4) == 0x0fffffff && 0xffffffff.unbounded_shr(32) == 0 && 1.unbounded_shl(31) == 0x80000000",
        "0xffffffff.overflowing_shr(31) == (1, false) && 6.wrapping_shl(1 as u32) == 12 && 6.wrapping_shr(u32::MAX) == 0",
        "(1 as u16).wrapping_shl(u8::BITS) == 256 && (1 as u64).unbounded_shl(u32::BITS).wrapping_shr(u32::BITS) == 1",
        "WS[0].wrapping_shl(WS.len()) == 160 && CUBIC[0][0].unbounded_shr(WS[3]) == -1",
    ] {
        holds(assertion);
    }
    let mixed = (0..40).fold(1u32, |state, round| {
        state.wrapping_shl(round) ^ state.unbounded_shr(round) ^ 0x9e37_79b9
    });
    accepted(&format!(
        "const fn mix(x: u32, key: u32) -> u32 {{\n  let mut state = x\n  let mut round = 0\n  while round < 40 {{\n    state = state.wrapping_shl(round) ^ state.unbounded_shr(round) ^ key\n    round += 1\n  }}\n  state\n}}\nconst fn sign(x: i32) -> i32 {{ x.unbounded_shr(i32::BITS) }}\nconst assert mix(1, 0x9e3779b9) == {mixed} && sign(-9) == -1 && sign(9) == 0"
    ));
}

#[test]
fn shifts_reject_bool_receivers_and_bad_shift_counts() {
    for method in [
        "wrapping_shl",
        "wrapping_shr",
        "overflowing_shl",
        "overflowing_shr",
        "unbounded_shl",
        "unbounded_shr",
    ] {
        let typed = format!("`.{method}()` needs a typed integer receiver");
        for receiver in ["7", "(7 as u8)", "(7 as i64)", "u64::MAX", "i8::MIN"] {
            for count in ["-1", "(-1)", "4294967296", "0x100000000"] {
                rejected(
                    &format!("const K = {receiver}.{method}({count})"),
                    "const argument is outside u32 range",
                );
            }
            for count in ["(1 as i32)", "(1 as u8)", "(1 as u64)", "(1 as i8)", "true"] {
                rejected(
                    &format!("const K = {receiver}.{method}({count})"),
                    "expected a u32 const argument",
                );
            }
            rejected(
                &format!("const K = {receiver}.{method}([1])"),
                "expected a constant scalar",
            );
        }
        for count in ["s", "a", "w", "flag"] {
            invalid(
                &format!("a.{method}({count})"),
                "const fn scalar type mismatch",
            );
            invalid(
                &format!("s.{method}({count})"),
                "const fn scalar type mismatch",
            );
        }
        invalid(&format!("a.{method}([1])"), "expected a constant scalar");
        invalid(&format!("a.{method}(p)"), "expected a constant scalar");
        invalid(&format!("flag.{method}(1)"), "not bool");
        invalid(&format!("[a, a].{method}(1)"), "integer scalar receiver");
        invalid(&format!("p.{method}(1)"), "unknown const receiver method");
        invalid(&format!("a.{method}()"), "expects 1 argument(s), found 0");
        invalid(
            &format!("a.{method}(1, 2)"),
            "expects 1 argument(s), found 2",
        );
        invalid(&format!("a.{method}::<1>(1)"), "takes no const arguments");
        rejected(&format!("const K = (-5).{method}(1)"), &typed);
        rejected(&format!("const K = 0x100000000.{method}(1)"), &typed);
        rejected(
            &format!("const K = WS.{method}(1)"),
            "integer scalar receiver",
        );
        rejected(&format!("const K = FLAGS[0][0].{method}(1)"), "not bool");
        rejected(
            &format!("const K = 5.{method}::<1>(1)"),
            "takes no const arguments",
        );
    }
    invalid("a.overflowing_shl(1).wrapping_shl(1)", "");
    invalid("a.overflowing_shr(1).1.wrapping_shr(1)", "not bool");
    for method in ["rotate_left", "rotate_right"] {
        rejected(
            &format!("const K = (7 as u8).{method}(-1)"),
            "const argument is outside u32 range",
        );
        rejected(
            &format!("const K = (7 as u8).{method}(1 as u8)"),
            "expected a u32 const argument",
        );
        invalid(&format!("a.{method}(s)"), "const fn scalar type mismatch");
    }
}

#[test]
fn transpose_covers_every_shape_and_element_kind() {
    for assertion in [
        "GRID.transpose() == [[1, 4], [2, 5], [3, 6]] && GRID.transpose().len() == 3 && GRID.transpose()[0].len() == 2",
        "SQUARE.transpose() == [[1, 3], [2, 4]] && CUBIC.transpose() == [[-1, 4, 7], [2, -5, 8], [3, 6, -9]]",
        "ROW.transpose() == [[1], [2], [3], [4]] && ROW.transpose().len() == 4 && ROW.transpose().transpose() == ROW",
        "ROW.transpose().transpose().len() == 1 && [[7]].transpose() == [[7]]",
        "FLAGS.transpose() == [[true, false], [false, false]] && FLAGS.transpose()[0][0]",
        "WIDE.transpose() == [[0x100000000, 5]] && WIDE.transpose()[0][0] == 0x100000000",
        "PG.transpose()[0][1] == Point { x: 5, y: 6 } && PG.transpose()[1][0].y == 4 && PG.transpose().first().first().x == 1",
        "PG.transpose() == [[Point { x: 1, y: 2 }, Point { x: 5, y: 6 }], [Point { x: 3, y: 4 }, Point { x: 7, y: 8 }]]",
        "MG.transpose() == [[Mode::Off], [Mode::On], [Mode::Off]] && MG.transpose()[1][0] == Mode::On",
        "TG.transpose() == [[(1, true), (3, false)], [(2, false), (4, true)]] && TG.transpose()[1][1].1",
        "CUBE.transpose().len() == 3 && CUBE.transpose()[0].len() == 4 && CUBE.transpose()[0][0].len() == 2",
        "CUBE.transpose()[2][3] == [23, 24] && CUBE.transpose()[1][0] == [3, 4] && CUBE.transpose()[0][3][1] == 20",
        "CUBE[0].transpose() == [[1, 3, 5], [2, 4, 6]] && CUBE.transpose().transpose() == CUBE",
        "GRID.transpose().transpose() == GRID && SQUARE.transpose().transpose() == SQUARE",
        "CUBIC.transpose().transpose() == CUBIC && FLAGS.transpose().transpose() == FLAGS",
        "PG.transpose().transpose() == PG && MG.transpose().transpose() == MG && TG.transpose().transpose() == TG",
        "WIDE.transpose().transpose() == WIDE && [[1, 2, 3], [4, 5, 6]].transpose() == [[1, 4], [2, 5], [3, 6]]",
        "GRID.transpose().flatten() == [1, 4, 2, 5, 3, 6] && WS.chunks::<2>().transpose() == [[10, 30], [20, 40]]",
        "GRID.transpose().first().sum() == 5 && GRID.transpose().last() == [3, 6] && GRID.transpose()[1].reverse() == [5, 2]",
        "CUBIC.transpose()[1][1].wrapping_abs() == 5 && [WS, WS].transpose()[3] == [40, 40]",
    ] {
        holds(assertion);
    }
}

#[test]
fn transpose_composes_in_const_fn_bodies_and_generic_dimensions() {
    accepted(
        "const fn flip<const R: u32, const C: u32>(a: [[u32; C]; R]) -> [[u32; R]; C] { a.transpose() }\nconst fn twice<const R: u32, const C: u32>(a: [[u32; C]; R]) -> [[u32; C]; R] {\n  let turned: [[u32; R]; C] = a.transpose()\n  turned.transpose()\n}\nconst fn rows<const R: u32>(a: [[u32; 3]; R]) -> [[u32; R]; 3] { a.transpose() }\nconst fn columns<const C: u32>(a: [[u32; C]; 2]) -> [[u32; 2]; C] { a.transpose() }\nconst fn deep<const R: u32, const C: u32, const D: u32>(a: [[[u16; D]; C]; R]) -> [[[u16; D]; R]; C] { a.transpose() }\nconst fn inner<const D: u32>(a: [[[u16; D]; 3]; 4]) -> [[[u16; D]; 4]; 3] { a.transpose() }\nconst fn points<const R: u32, const C: u32>(a: [[Point; C]; R]) -> [[Point; R]; C] { a.transpose() }\nconst fn fixed(a: [[u32; 3]; 2]) -> [[u32; 2]; 3] {\n  let turned: [[u32; 2]; 3] = a.transpose()\n  turned\n}\nconst fn trace(a: [[i64; 3]; 3]) -> i64 {\n  let turned = a.transpose()\n  let mut total = 0\n  for row in turned { total += row.sum() }\n  total + turned[0][2] - a[2][0]\n}\nconst fn corner<const R: u32, const C: u32>(a: [[u32; C]; R]) -> u32 { a.transpose()[0][0] + a.transpose().len() }\nconst assert flip(GRID) == [[1, 4], [2, 5], [3, 6]] && twice(GRID) == GRID && flip(flip(GRID)) == GRID\nconst assert rows(GRID) == flip(GRID) && columns(GRID) == flip(GRID) && fixed(GRID) == flip(GRID)\nconst assert deep(CUBE) == CUBE.transpose() && inner(CUBE) == CUBE.transpose() && deep(CUBE)[2][3] == [23, 24]\nconst assert points(PG) == PG.transpose() && points(PG)[0][1].x == 5 && trace(CUBIC) == 15\nconst assert corner(GRID) == 4 && corner(GRID.transpose()) == 3 && flip([[9]]) == [[9]]\nconst TURNED: [[u32; 2]; 3] = GRID.transpose()\nconst DEEP: [[[u16; 2]; 4]; 3] = CUBE.transpose()\nconst THIN: [[u8; 1]; 4] = ROW.transpose()\nconst assert TURNED[2] == [3, 6] && DEEP[1][2][0] == 15 && THIN[3][0] == 4\nbuffer: [u8; GRID.transpose().len()]",
    );
}

#[test]
fn transpose_rejects_flat_arrays_byte_strings_and_scalars() {
    let grid = "`.transpose()` requires a two-dimensional array receiver";
    for receiver in [
        "WS",
        "[1, 2, 3]",
        "GRID[0]",
        "b\"ab\"",
        "b\"\"",
        "7",
        "(7 as u8)",
        "WS[0]",
        "FLAGS[0][0]",
        "GRID.flatten()",
        "CUBE[0][0]",
    ] {
        rejected(&format!("const K = {receiver}.transpose()"), grid);
    }
    for receiver in ["a", "s", "w", "flag", "5", "[a, a]", "[flag]", "[p, p]"] {
        invalid(&format!("{receiver}.transpose()"), grid);
    }
    invalid("p.transpose()", "unknown const receiver method");
    invalid("(a, flag).transpose()", "unknown const receiver method");
    invalid("[[a, a]].transpose(a)", "expects 0 argument(s), found 1");
    invalid("[[a, a]].transpose::<1>()", "takes no const arguments");
    rejected(
        "const K = GRID.transpose(1)",
        "expects 0 argument(s), found 1",
    );
    rejected(
        "const K = GRID.transpose::<1>()",
        "takes no const arguments",
    );
    rejected(
        "const K = GRID.transpose::<2, 3>()",
        "takes no const arguments",
    );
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
    invalid("[[a, a]].transpose().count_ones()", "");
}
