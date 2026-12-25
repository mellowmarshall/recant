#![doc = "Edition 2027 const powers, wrapping divisions, sign casts, and chained index-after-field reads (v12)."]

use crate::check_harness::{check_decls, ed2027_with, reject_const, reject_msg};
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const TYPES: &str = "edition \"2027\"\nstruct Arr { arr: [u32; 2], n: u8 }\nconst ROWS: [([u32; 2], u8); 2] = [([1, 2], 3), ([4, 5], 6)]\nconst PS: [Arr; 2] = [Arr { arr: [1, 2], n: 3 }, Arr { arr: [4, 5], n: 6 }]\nconst DEEP: [([[u32; 3]; 2], u8); 1] = [([[1, 2, 3], [4, 5, 6]], 7)]\nconst NEST: [(([u32; 2], u8), u8); 1] = [(([7, 8], 1), 2)]\n";

fn source(declarations: &str) -> String {
    ed2027_with(TYPES, declarations, "out += 1")
}

fn accepted(declarations: &str) {
    check_decls(TYPES, declarations);
}

fn holds(assertion: &str) {
    accepted(&format!("const assert {assertion}"));
    accepted(&format!(
        "const fn probe(n: u32) -> bool {{\n  {assertion}\n}}\nconst assert probe(1)"
    ));
}

fn holds_with(prelude: &str, assertion: &str) {
    accepted(&format!("{prelude}\nconst assert {assertion}"));
    accepted(&format!(
        "{prelude}\nconst fn probe(n: u32) -> bool {{\n  {assertion}\n}}\nconst assert probe(1)"
    ));
}

fn rejected_with(text: &str, code: Code, message: &str) {
    reject_msg(text, code, message);
}

fn rejected(declarations: &str, message: &str) {
    reject_const(TYPES, declarations, message);
}

fn invalid(expression: &str, message: &str) {
    rejected(&format!("const K = {expression}"), message);
    rejected(
        &format!("const fn probe(n: u32) -> u32 {{\n  let value = {expression}\n  1\n}}"),
        message,
    );
}

macro_rules! literal {
    ($t:ident, $v:expr) => {{
        let v: $t = $v;
        if v == <$t>::MIN && <$t>::MIN != 0 {
            format!("{}::MIN", stringify!($t))
        } else {
            format!("({v} as {})", stringify!($t))
        }
    }};
}

macro_rules! samples {
    ($t:ident) => {{
        let zero: $t = 0;
        vec![
            <$t>::MIN,
            <$t>::MIN + 1,
            <$t>::MIN / 2,
            zero.wrapping_sub(7),
            zero.wrapping_sub(2),
            zero.wrapping_sub(1),
            0,
            1,
            2,
            3,
            4,
            7,
            10,
            <$t>::MAX / 2,
            <$t>::MAX - 1,
            <$t>::MAX,
        ]
    }};
}

const EXPONENTS: [u32; 18] = [
    0,
    1,
    2,
    3,
    5,
    7,
    8,
    9,
    15,
    16,
    31,
    32,
    33,
    63,
    64,
    65,
    u32::MAX - 1,
    u32::MAX,
];

macro_rules! powers_and_divisions {
    ($($t:ident)*) => {$({
        let mut lines = String::new();
        for a in samples!($t) {
            let x = literal!($t, a);
            for e in EXPONENTS {
                let (low, overflow) = a.overflowing_pow(e);
                lines += &format!(
                    "const assert {x}.wrapping_pow({e}) == {} && {x}.saturating_pow({e}) == {} && {x}.overflowing_pow({e}) == ({}, {overflow})\n",
                    literal!($t, a.wrapping_pow(e)),
                    literal!($t, a.saturating_pow(e)),
                    literal!($t, low),
                );
            }
            for b in samples!($t) {
                let y = literal!($t, b);
                if b == 0 {
                    for method in ["wrapping_div", "wrapping_rem", "wrapping_div_euclid", "wrapping_rem_euclid"] {
                        rejected(
                            &format!("const K = {x}.{method}({y})"),
                            &format!("`.{method}()` with a zero divisor is undefined"),
                        );
                    }
                    continue;
                }
                lines += &format!(
                    "const assert {x}.wrapping_div({y}) == {} && {x}.wrapping_rem({y}) == {} && {x}.wrapping_div_euclid({y}) == {} && {x}.wrapping_rem_euclid({y}) == {}\n",
                    literal!($t, a.wrapping_div(b)),
                    literal!($t, a.wrapping_rem(b)),
                    literal!($t, a.wrapping_div_euclid(b)),
                    literal!($t, a.wrapping_rem_euclid(b)),
                );
            }
        }
        accepted(&lines);
    })*};
}

#[test]
fn powers_and_wrapping_divisions_match_rust_on_each_integer_type() {
    powers_and_divisions!(u8 i8 u16 i16 u32 i32 u64 i64);
}

macro_rules! sign_casts {
    ($($u:ident $i:ident)*) => {$({
        let mut lines = String::new();
        for a in samples!($u) {
            lines += &format!(
                "const assert {}.cast_signed() == {}\n",
                literal!($u, a),
                literal!($i, a as $i),
            );
        }
        for a in samples!($i) {
            lines += &format!(
                "const assert {}.cast_unsigned() == {} && {}.cast_unsigned().cast_signed() == {}\n",
                literal!($i, a),
                literal!($u, a as $u),
                literal!($i, a),
                literal!($i, a),
            );
        }
        accepted(&lines);
    })*};
}

#[test]
fn sign_casts_keep_the_bits_on_each_width() {
    sign_casts!(u8 i8 u16 i16 u32 i32 u64 i64);
}

#[test]
fn integer_built_ins_hold_in_each_constant_position() {
    for assertion in [
        "(255 as u8).cast_signed() == (-1 as i8) && u64::MAX.cast_signed() == (-1 as i64)",
        "(0x80 as u8).cast_signed() == i8::MIN && u32::MAX.cast_signed() == (-1 as i32)",
        "(-1 as i8).cast_unsigned() == (255 as u8) && (-1 as i32).cast_unsigned() == u32::MAX",
        "i64::MIN.cast_unsigned() == (0x8000000000000000 as u64) && i16::MIN.cast_unsigned() == 32768",
        "(0 as u8).wrapping_pow(0) == 1 && (-2 as i8).wrapping_pow(7) == -128",
        "(-2 as i8).wrapping_pow(8) == 0 && (2 as u64).wrapping_pow(64) == 0",
        "(-2 as i8).saturating_pow(8) == 127 && (-2 as i8).saturating_pow(9) == -128",
        "(-1 as i8).saturating_pow(u32::MAX) == -1 && (0 as i8).saturating_pow(0) == 1",
        "(1 as i8).saturating_pow(u32::MAX) == 1 && (3 as u8).saturating_pow(6) == u8::MAX",
        "(-128 as i8).overflowing_pow(1) == (-128, false) && (-128 as i8).overflowing_pow(2) == (0, true)",
        "(1 as u8).overflowing_pow(u32::MAX) == (1, false) && (2 as u8).overflowing_pow(8) == (0, true)",
        "i8::MIN.wrapping_div(-1) == i8::MIN && i64::MIN.wrapping_div(-1) == i64::MIN",
        "i8::MIN.wrapping_rem(-1) == 0 && i64::MIN.wrapping_rem(-1) == 0",
        "i8::MIN.wrapping_div_euclid(-1) == i8::MIN && (-7 as i8).wrapping_div_euclid(4) == -2",
        "(-7 as i8).wrapping_div_euclid(-4) == 2 && i8::MIN.wrapping_rem_euclid(-1) == 0",
        "(-7 as i8).wrapping_rem_euclid(4) == 1 && (-7 as i8).wrapping_rem_euclid(-4) == 1",
        "u8::MAX.cast_signed().wrapping_div(-1).cast_unsigned() == 1",
        "(-2 as i8).overflowing_pow(8).0.cast_unsigned() == 0 && (-2 as i8).overflowing_pow(8).1",
        "i8::MIN.wrapping_div(-1).unsigned_abs() == 128 && u8::MAX.cast_signed().is_negative()",
        "GRID[0][1].cast_signed() == -1 && GRID[1][0].wrapping_pow(3) == 27 && PAIR.0.wrapping_pow(3) == 125",
        "PAIR.1.cast_unsigned() == 253 && PAIR.1.wrapping_div_euclid(2) == -2 && PAIR.1.saturating_pow(9) == i8::MIN",
        "u8::BITS.wrapping_pow(2) == 64 && u64::BYTES.wrapping_div(3) == 2 && i16::BITS.cast_signed() == 16",
        "(2 as u8).wrapping_pow(SHIFT) == 0 && (2 as u8).overflowing_pow(SHIFT + 1) == (0, true)",
        "(7 as u32).wrapping_div(2) == 3 && (7 as u32).wrapping_rem(SHIFT) == 7",
    ] {
        holds_with(
            "const GRID: [[u8; 2]; 2] = [[1, 255], [3, 4]]\nconst PAIR: (u16, i8) = (5, -3)\nconst SHIFT: u32 = 8",
            assertion,
        );
    }
    let mut state = 3u64;
    for round in 0..4u32 {
        let (raised, lost) = state.overflowing_pow(round + 2);
        state = raised
            .wrapping_div(3)
            .wrapping_rem(u64::MAX - u64::from(round));
        if lost {
            state = state.saturating_pow(2);
        }
    }
    let expected = (state as i64)
        .wrapping_div_euclid(-7)
        .wrapping_rem_euclid(1000);
    accepted(&format!(
        "const fn hash(seed: u64, rounds: u32) -> i64 {{\n  let mut state = seed\n  let mut round = 0\n  while round < rounds {{\n    let (raised, lost) = state.overflowing_pow(round + 2)\n    state = raised.wrapping_div(3).wrapping_rem(u64::MAX - round as u64)\n    if lost {{ state = state.saturating_pow(2) }}\n    round += 1\n  }}\n  state.cast_signed().wrapping_div_euclid(-7).wrapping_rem_euclid(1000)\n}}\nconst fn each(values: [i16; 3], exp: u32) -> [u16; 3] {{\n  [v.wrapping_pow(exp).cast_unsigned() for v in values]\n}}\nconst assert hash(3, 4) == {expected}\nconst assert each([-2, 3, i16::MIN], 3) == [65528, 27, 0]"
    ));
}

#[test]
fn chained_reads_need_no_parentheses_in_constant_positions() {
    for assertion in [
        "ROWS[0].0[1] == 2",
        "ROWS[1].0[0] == 4 && ROWS[1].0[1] == 5",
        "PS[0].arr[1] == 2 && PS[1].arr[0] == 4",
        "DEEP[0].0[1][2] == 6 && DEEP[0].0[0][1] == 2",
        "NEST[0].0.0[1] == 8",
        "ROWS[0].0[1] == (ROWS[0].0)[1]",
        "ROWS[0].0[1] + ROWS[1].0[0] == 6",
        "ROWS[1].0[1] as u8 == 5 && -(ROWS[0].0[0] as i32) == -1",
        "ROWS[0].0[1].count_ones() == 1 && PS[1].arr[1].pow(2) == 25",
        "DEEP[0].0[1].len() == 3 && DEEP[0].0[1] == [4, 5, 6]",
        "DEEP[0].0[1].reverse()[0] == 6",
        "ROWS[ROWS[0].0[0]].0[ROWS[0].0[0] - 1] == 4",
        "[ROWS[0].0[1], PS[0].arr[0]] == [2, 1]",
        "(ROWS[0].0[1], PS[1].arr[1]) == (2, 5)",
        "len(DEEP[0].0[1]) == 3",
    ] {
        holds(assertion);
    }
    accepted(
        "const K = ROWS[0].0[1]\nconst L: u32 = PS[0].arr[1]\nconst M = DEEP[0].0[1][2]\nconst A: [u32; ROWS[0].0[1]] = [K, L]\nconst R: [u32; 3] = DEEP[0].0[1]\nconst assert K == 2 && L == 2 && M == 6 && A == [2, 2] && R[2] == 6",
    );
    accepted(
        "const fn pick(i: u32, j: u32) -> u32 {\n  let rows = ROWS\n  let ps = PS\n  let cell = rows[i].0[j]\n  let lengths: [u32; ROWS[0].0[1]] = [cell; 2]\n  let size = match ps[i].arr[j] {\n    ROWS[1].0[1] => 50,\n    _ => 0,\n  }\n  if rows[i].0[j] != ROWS[i].0[j] { return 0 }\n  let mut total = 0\n  for step in 0..ps[0].arr[1] { total += step + rows[i].0[j].count_ones() }\n  while total < rows[1].0[1] { total += 1 }\n  cell + lengths[1] + size + total\n}\nconst assert pick(1, 1) == 5 + 5 + 50 + 5 && pick(0, 0) == 1 + 1 + 0 + 5",
    );
    parse_checked(&format!(
        "{TYPES}struct Cell {{ n: u32 }}\ncells: [Cell; 2]\nout: u32\nfn main() {{\n  out += ROWS[0].0[1] + PS[1].arr[0] + DEEP[0].0[1][2]\n  if ROWS[0].0[1] == 2 {{ out += cells[0].n }}\n  for i in 0..PS[0].arr[1] {{ out += i }}\n  match PS[0].arr[1] {{ 2 => {{ out += 1 }}, _ => {{ out += 2 }} }}\n  cells[0].n += ROWS[1].0[1]\n  out <=> cells[1].n\n}}\n"
    ))
    .unwrap();
}

#[test]
fn chained_reads_report_invalid_accesses() {
    invalid("ROWS[0].0[2]", "constant index out of bounds");
    invalid("ROWS[2].0[0]", "constant index out of bounds");
    invalid("ROWS[0].1[0]", "constant index");
    invalid("ROWS[0].0[1][0]", "constant index");
    invalid("ROWS[0].2[0]", "unknown constant field `2`");
    invalid("PS[0].nope[0]", "unknown constant field `nope`");
    invalid("NOPE[0].0[1]", "constant");
    invalid("PS[0].arr[1].len()", "`.len()` requires a constant array");
    rejected_with(
        &format!(
            "{TYPES}struct Cell {{ n: u32 }}\ncells: [Cell; 2]\nout: u32\nfn main() {{\n  out += cells[0].n[1]\n}}\n"
        ),
        Code::InvalidConst,
        "is not constant",
    );
}

#[test]
fn chained_reads_keep_statement_places_calls_and_line_boundaries() {
    let runtime = |body: &str| {
        format!(
            "{TYPES}struct Cell {{ n: u32 }}\nps: [Cell; 2]\ngrid: [[u32; 2]; 2]\nout: u32\nimpl Cell {{ fn bump(&mut self) {{ self.n += 1 }} }}\nfn main() {{\n  {body}\n}}\n"
        )
    };
    parse_checked(&runtime(
        "cant ps[0].bump()\n  recant ps[0].bump()\n  out += ps[1].n + grid[0][1]",
    ))
    .unwrap();
    for body in [
        "cant ps[0].arr[1].bump()",
        "recant ps[0].arr[1].bump()",
        "cant grid[0][1].bump()",
        "cant PS[0].arr[1].bump()",
        "ps[0].n[1] += 1",
        "out <=> ps[0].n[1]",
        "out += ROWS[0].0\n    [1]",
        "out += ROWS[0].0[1]\n    [2]",
    ] {
        rejected_with(&runtime(body), Code::Syntax, "found `[`");
    }
    rejected_with(
        &source("const K = ROWS[0].0\n[1]"),
        Code::Syntax,
        "found `[`",
    );
    accepted(
        "const fn f() -> u32 {\n  let mut rows = ROWS\n  rows[0].0[1] = 9\n  rows[0].0[1]\n}\nconst assert f() == 9",
    );
    accepted(
        "const fn tail() -> [u32; 1] {\n  let rows = ROWS\n  let head = rows[0].0[1]\n  [head]\n}\nconst fn first() -> u32 {\n  let rows = ROWS\n  let row = rows[0].0\n  [row[1], 7][0]\n}\nconst K = ROWS[0]\n  .0[1]\nconst assert tail() == [2] && first() == 2 && K == 2",
    );
    for declaration in [
        "const K = ROWS[0].0[1]",
        "const K = (b\"hi\", 1) == (b\"hi\", 1)",
    ] {
        let text = format!("{declaration}\nx\nprocedure main\n  x += 1\n");
        let errors = parse_checked(&text).expect_err(declaration);
        assert!(errors.iter().any(|e| e.code == Code::Syntax), "{errors:?}");
    }
}
