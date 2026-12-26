#![doc = "Edition 2027 const built-ins v10: signed-only methods, Euclidean division, split_first and split_last."]

use crate::check_harness::{check_decls, check_terms, reject_const};

const TYPES: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nenum Mode { Off, On }\nconst WS: [u32; 3] = [10, 20, 30]\nconst FLAGS: [bool; 2] = [true, false]\nconst BYTES: [u8; 3] = [1, 2, 3]\nconst WIDE: [u64; 2] = [0x100000000, 5]\nconst LONG: [i64; 2] = [-1, 5]\nconst GRID: [[u8; 2]; 3] = [[1, 2], [3, 4], [5, 6]]\nconst PS: [Point; 3] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }, Point { x: 5, y: 6 }]\nconst MODES: [Mode; 2] = [Mode::Off, Mode::On]\nconst PAIRS: [(u8, bool); 2] = [(1, true), (2, false)]\nconst ONE: [u32; 1] = [7]\n";

fn accepted(declarations: &str) {
    check_decls(TYPES, declarations);
}

fn holds(assertion: &str) {
    accepted(&format!("const assert {assertion}"));
}

fn rejected(declarations: &str, message: &str) {
    reject_const(TYPES, declarations, message);
}

fn all_hold(ty: &str, terms: &[String]) {
    check_terms(TYPES, ty, terms);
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

macro_rules! signed {
    ($(($t:ty, $u:ty)),*) => {$(
        let edges: [$t; 9] = [<$t>::MIN, <$t>::MIN + 1, -5, -1, 0, 1, 5, <$t>::MAX - 1, <$t>::MAX];
        let mut terms = Vec::new();
        for a in edges {
            let x = literal!($t, a);
            terms.push(format!("{x}.is_positive() == {}", a.is_positive()));
            terms.push(format!("{x}.is_negative() == {}", a.is_negative()));
            terms.push(format!("{x}.saturating_abs() == {}", literal!($t, a.saturating_abs())));
            terms.push(format!("{x}.saturating_neg() == {}", literal!($t, a.saturating_neg())));
            terms.push(format!("{x}.unsigned_abs() == {}", literal!($u, a.unsigned_abs())));
        }
        all_hold(stringify!($t), &terms);
        accepted(&format!(
            "const fn magnitude(x: {t}) -> {u} {{\n  let size: {u} = x.unsigned_abs()\n  size\n}}\nconst fn sign(x: {t}) -> i32 {{\n  if x.is_negative() {{ -1 }} else if x.is_positive() {{ 1 }} else {{ 0 }}\n}}\nconst fn clamp(x: {t}) -> {t} {{ x.saturating_neg().saturating_abs() }}\nconst M: {u} = {t}::MIN.unsigned_abs()\nconst assert magnitude({t}::MIN) == M && M.count_ones() == 1 && M.is_power_of_two()\nconst assert sign({t}::MIN) == -1 && sign(0) == 0 && sign({t}::MAX) == 1\nconst assert clamp({t}::MIN) == {t}::MAX && clamp(-3) == 3 && clamp(3) == 3",
            t = stringify!($t),
            u = stringify!($u)
        ));
        rejected(
            &format!("const fn bad(x: {}) -> {} {{ x.unsigned_abs() }}", stringify!($t), stringify!($t)),
            "type",
        );
    )*};
}

macro_rules! euclid {
    ($(($t:ty, $edges:expr)),*) => {$(
        let edges: Vec<$t> = $edges;
        let mut terms = Vec::new();
        for a in edges.iter().copied() {
            for b in edges.iter().copied() {
                let (x, y) = (literal!($t, a), literal!($t, b));
                match (a.checked_div_euclid(b), a.checked_rem_euclid(b)) {
                    (Some(q), Some(r)) => {
                        terms.push(format!("{x}.div_euclid({y}) == {}", literal!($t, q)));
                        terms.push(format!("{x}.rem_euclid({y}) == {}", literal!($t, r)));
                    }
                    _ => {
                        let message = if b == 0 { "zero divisor" } else { "overflows the receiver type" };
                        for method in ["div_euclid", "rem_euclid"] {
                            rejected(&format!("const K = {x}.{method}({y})"), message);
                        }
                    }
                }
            }
        }
        all_hold(stringify!($t), &terms);
        accepted(&format!(
            "const fn wrap(x: {t}, n: {t}) -> {t} {{\n  let r: {t} = x.rem_euclid(n)\n  r + x.div_euclid(n) * 0\n}}\nconst assert wrap(7, 4) == 3 && wrap({t}::MAX, {t}::MAX) == 0",
            t = stringify!($t)
        ));
    )*};
}

#[test]
fn signed_methods_match_rust_on_every_signed_type() {
    signed!((i8, u8), (i16, u16), (i32, u32), (i64, u64));
    for assertion in [
        "i8::MIN.unsigned_abs() == 128 && i64::MIN.unsigned_abs() == 9223372036854775808",
        "(0 as i32).unsigned_abs() == 0 && (-5 as i16).unsigned_abs() == 5",
        "i8::MIN.saturating_abs() == i8::MAX && i8::MIN.saturating_neg() == i8::MAX",
        "i64::MIN.saturating_abs() == i64::MAX && i64::MIN.saturating_neg() == i64::MAX",
        "!(0 as i8).is_positive() && !(0 as i8).is_negative() && LONG[0].is_negative()",
        "i8::MIN.unsigned_abs().leading_zeros() == 0 && i32::MIN.unsigned_abs().ilog2() == 31",
        "(-3 as i8).unsigned_abs().is_ascii_control() && LONG.first().unsigned_abs() == 1",
    ] {
        holds(assertion);
    }
}

#[test]
fn euclidean_division_matches_rust_on_every_integer_type() {
    euclid!(
        (u8, vec![0, 1, 2, 7, u8::MAX - 1, u8::MAX]),
        (u16, vec![0, 1, 2, 7, u16::MAX - 1, u16::MAX]),
        (u32, vec![0, 1, 2, 7, u32::MAX - 1, u32::MAX]),
        (u64, vec![0, 1, 2, 7, u64::MAX - 1, u64::MAX]),
        (i8, vec![i8::MIN, i8::MIN + 1, -7, -1, 0, 1, 4, i8::MAX]),
        (i16, vec![i16::MIN, i16::MIN + 1, -7, -1, 0, 1, 4, i16::MAX]),
        (i32, vec![i32::MIN, i32::MIN + 1, -7, -1, 0, 1, 4, i32::MAX]),
        (i64, vec![i64::MIN, i64::MIN + 1, -7, -1, 0, 1, 4, i64::MAX])
    );
    for assertion in [
        "(-7 as i32).div_euclid(4) == -2 && (-7 as i32).rem_euclid(4) == 1",
        "(7 as i32).div_euclid(-4) == -1 && (7 as i32).rem_euclid(-4) == 3",
        "(-7 as i32).div_euclid(-4) == 2 && (-7 as i32).rem_euclid(-4) == 1",
        "7.div_euclid(2) == 3 && 7.rem_euclid(2) == 1 && 0xffffffff.div_euclid(0xffffffff) == 1",
        "0xffffffff.rem_euclid(7) == 3 && 7.div_euclid(2 as u8) == 3 && 7.rem_euclid(4 as i8) == 3",
        "(-7 as i8).rem_euclid(4).is_positive() && WS[2].div_euclid(WS[0]) == 3",
        "i64::MIN.div_euclid(1) == i64::MIN && i64::MIN.rem_euclid(i64::MAX) == i64::MAX - 1",
    ] {
        holds(assertion);
    }
}

#[test]
fn split_first_and_split_last_cover_every_element_kind() {
    for assertion in [
        "WS.split_first() == (10, [20, 30]) && WS.split_last() == ([10, 20], 30)",
        "FLAGS.split_first() == (true, [false]) && FLAGS.split_last() == ([true], false)",
        "BYTES.split_first() == (1, [2, 3]) && BYTES.split_last() == ([1, 2], 3)",
        "WIDE.split_first() == (0x100000000, [5]) && WIDE.split_last() == ([0x100000000], 5)",
        "LONG.split_first() == (-1, [5]) && LONG.split_last() == ([-1], 5)",
        "GRID.split_first() == ([1, 2], [[3, 4], [5, 6]]) && GRID.split_last() == ([[1, 2], [3, 4]], [5, 6])",
        "PS.split_first().0 == Point { x: 1, y: 2 } && PS.split_first().1 == [Point { x: 3, y: 4 }, Point { x: 5, y: 6 }]",
        "PS.split_last().1 == Point { x: 5, y: 6 } && PS.split_last().0 == [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]",
        "MODES.split_first().0 == Mode::Off && MODES.split_first().1 == [Mode::On]",
        "MODES.split_last().1 == Mode::On && MODES.split_last().0 == [Mode::Off]",
        "PAIRS.split_first() == ((1, true), [(2, false)]) && PAIRS.split_last() == ([(1, true)], (2, false))",
        "[1, 2, 3].split_first() == (1, [2, 3]) && [1, 2, 3].split_last() == ([1, 2], 3)",
        "b\"x\".split_first().0 == 'x' && b\"x\".split_first().1 == b\"\" && b\"x\".split_first().1.len() == 0",
        "b\"x\".split_last().0 == b\"\" && b\"x\".split_last().1 == 'x' && b\"x\".split_last().0.len() == 0",
        "b\"abc\".split_first().0 == 'a' && b\"abc\".split_first().1 == b\"bc\"",
        "b\"abc\".split_last().0 == b\"ab\" && b\"abc\".split_last().1 == 'c'",
        "b\"abc\".split_first().1.split_last().0 == b\"b\" && WS.split_first().1.split_last().0 == [20]",
        "PS.split_first().0.x == 1 && PS.split_first().1.len() == 2",
        "PS.split_last().0.first().x == 1 && PS.split_last().1.x == 5",
        "GRID.split_first().0.len() == 2 && GRID.split_last().0[1][0] == 3 && GRID.split_last().1.sum() == 11",
        "WS.split_first().1.sum() == 50 && WS.split_last().0.concat([WS.split_last().1]) == WS",
        "LONG.split_first().0.unsigned_abs() == 1 && BYTES.split_last().1.is_ascii_control()",
    ] {
        holds(assertion);
    }
}

#[test]
fn split_results_compose_in_const_fn_bodies() {
    accepted(
        "const fn head<const N: u32>(items: [u32; N]) -> u32 {\n  let (first, rest) = items.split_first()\n  first + rest.len()\n}\nconst fn tail<const N: u32>(items: [u32; N]) -> u32 {\n  let (rest, last) = items.split_last()\n  last + rest.first()\n}\nconst fn generic<const N: u32>(ps: [Point; N]) -> Point { ps.split_last().1 }\nconst fn fixed(items: [u32; 3]) -> ([u32; 2], u32) {\n  let pair: (u32, [u32; 2]) = items.split_first()\n  let ends: ([u32; 2], u32) = items.split_last()\n  (pair.1, pair.0 + ends.1 + ends.0.len())\n}\nconst fn points(ps: [Point; 3]) -> u32 {\n  let (first, rest) = ps.split_first()\n  let (lead, last) = ps.split_last()\n  first.x + rest[1].y + lead.first().y + last.x + ps.split_first().0.y + ps.split_last().0.len()\n}\nconst fn text<const N: u32>(bytes: [u8; N]) -> u8 { bytes.split_first().0 + bytes.split_last().1 }\nconst fn sign(bytes: [u8; 2]) -> bool {\n  let (mark, digits) = bytes.split_first()\n  mark.is_ascii_punctuation() && digits.is_ascii_graphic() && !digits.is_ascii_control()\n}\nconst fn folded(items: [u32; 3]) -> u32 {\n  let mut total = 0\n  for item in items.split_first().1 { total += item }\n  total\n}\nconst assert head(WS) == 12 && tail(WS) == 40 && generic(PS).x == 5 && generic(PS.split_first().1).y == 6\nconst assert fixed(WS) == ([20, 30], 42) && points(PS) == 1 + 6 + 2 + 5 + 2 + 2\nconst assert text([1, 2, 3]) == 4 && sign([45, 49]) && !sign([49, 49]) && folded(WS) == 50\nconst HEAD: u32 = WS.split_first().0\nconst REST: [u32; 2] = WS.split_first().1\nconst BOTH: ([u32; 2], u32) = WS.split_last()\nconst assert HEAD == 10 && REST == [20, 30] && BOTH.0 == [10, 20] && BOTH.1 == 30\nbuffer: [u8; WS.split_first().1.len()]",
    );
}
