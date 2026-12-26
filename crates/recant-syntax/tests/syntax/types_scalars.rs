//! Scalar type erasure, signed/unsigned operators, literal ranges, shifts, and bool rules.

use crate::check_harness::{check_ok, reject_msg};
use recant_ast::diag::{Code, Diagnostic};
use recant_syntax::parse_checked;

pub(super) fn check_type_err(src: &str, needle: &str) -> Vec<Diagnostic> {
    reject_msg(src, Code::TypeMismatch, needle)
}

#[test]
fn all_seven_scalar_types_erase_identically_to_untyped_core() {
    let typed = "\
struct Rec { bool flag, i8 a, u8 b, i16 c, i16 c2, u16 d, i32 e, u32 f, array u8 buf[2] }
struct Rec r
u32 out
procedure step(struct Rec p, u32 acc)
  if p.flag then
    if p.a <$ 0 then p.c2 += p.c >>$ 1 fi;
    if p.b < 200 then p.d += 1 fi;
    p.e += 1000;
    p.f rotl= 3;
    acc ^= p.f;
    local u8 t = 0 do
      t ^= p.buf[0];
      p.buf[1] += t;
      t ^= p.buf[0]
    delocal t = 0
  fi
procedure main
  call step(r, out)
";
    let untyped = "\
struct Rec { flag, a, b, c, c2, d, e, f, array buf[2] }
struct Rec r
out
procedure step(struct Rec p, acc)
  if p.flag then
    if p.a <$ 0 then p.c2 += p.c >>$ 1 fi;
    if p.b < 200 then p.d += 1 fi;
    p.e += 1000;
    p.f rotl= 3;
    acc ^= p.f;
    local t = 0 do
      t ^= p.buf[0];
      p.buf[1] += t;
      t ^= p.buf[0]
    delocal t = 0
  fi
procedure main
  call step(r, out)
";
    let p_typed = parse_checked(typed).expect("typed parses");
    let p_untyped = parse_checked(untyped).expect("untyped parses");
    assert_eq!(
        p_typed.unspanned(),
        p_untyped.unspanned(),
        "scalar types must erase with zero hidden mask/sign-extend ops (Law L4)"
    );
}

#[test]
fn signed_and_unsigned_comparison_and_shift_rules() {
    // Signed types require signed comparisons and arithmetic right shift.
    check_ok(
        "\
i8 a i8 b
i16 c i16 d
i32 e i32 f
bool out
procedure main
  out ^= (a <$ b) ^ (a <=$ 0 - 10) ^ (c >$ d) ^ (e >=$ f);
  a += b >>$ 2;
  c += d >>$ 4;
  e += f >>$ 8
",
    );
    check_type_err(
        "i8 a\nbool o\nprocedure main\n  o ^= a < 5\n",
        "unsigned `<` cannot be used on signed `i8`",
    );
    check_type_err(
        "i16 a i16 b\nprocedure main\n  a += b >> 1\n",
        "logical right shift `>>` cannot be used on signed `i16`",
    );

    // Unsigned types require unsigned `<` and logical `>>`.
    check_ok(
        "\
u8 a u8 b
u16 c u16 d
u32 e u32 f
bool out
procedure main
  out ^= (a < b) ^ (c < 1000) ^ (e < f);
  a += b >> 2;
  c += d >> 4;
  e += f >> 8
",
    );
    check_type_err(
        "u8 a\nbool o\nprocedure main\n  o ^= a <$ 5\n",
        "signed `<$` cannot be used on unsigned `u8`",
    );
    check_type_err(
        "u16 a\nbool o\nprocedure main\n  o ^= a >=$ 5\n",
        "signed `>=$` cannot be used on unsigned `u16`",
    );
    check_type_err(
        "u32 a u32 b\nprocedure main\n  a += b >>$ 1\n",
        "arithmetic right shift `>>$` cannot be used on unsigned `u32`",
    );

    // Mixing distinct scalar types (or mixing typed with untyped word) is refused.
    check_type_err(
        "u8 a\nu16 b\nprocedure main\n  a += b\n",
        "expected `u8`, found `u16`",
    );
    check_type_err(
        "i8 a\nu8 b\nprocedure main\n  a <=> b\n",
        "cannot swap `i8` and `u8`",
    );
    check_type_err(
        "i32 a\nu32 b\nbool o\nprocedure main\n  o ^= a == b\n",
        "comparison `==` cannot compare `i32` and `u32`",
    );
    check_type_err(
        "u32 a\nw\nprocedure main\n  a += w\n",
        "expected `u32`, found `word`",
    );
    check_type_err(
        "u8 a\nu16 b\nprocedure main\n  a += a + b\n",
        "operator `+` cannot combine `u8` and `u16`",
    );
}

#[test]
fn literal_const_range_and_shift_width_checks() {
    // Boundary-valid literals, sign-extended negatives, and consts.
    check_ok(
        "\
const NEG1 = 0xffffffff
const MAX_U8 = 255
bool b
i8 s8 i8 s8b
u8 x8 u8 x8b
i16 s16
u16 x16 u16 x16b
i32 s32 i32 s32b
u32 x32
procedure main
  b ^= 1;
  s8 += 127;
  s8 += 0 - 128;
  s8 += NEG1;
  x8 += MAX_U8;
  s16 += 32767;
  s16 += 0 - 32768;
  x16 += 65535;
  s32 += 0xffffffff;
  x32 += 0xffffffff;
  x8 += x8b << 7;
  s8 += s8b >>$ 7;
  x16 += x16b >> 15;
  s32 += s32b >>$ 31
",
    );

    // Out-of-range literals and consts.
    check_type_err(
        "bool b\nprocedure main\n  b ^= 2\n",
        "literal 2 does not fit in `bool`",
    );
    check_type_err(
        "u8 x\nprocedure main\n  x += 256\n",
        "literal 256 does not fit in `u8`",
    );
    check_type_err(
        "u8 x\nprocedure main\n  x += 0 - 1\n",
        "does not fit in `u8`",
    );
    check_type_err(
        "const TOO_BIG = 300\nu8 x\nprocedure main\n  x ^= TOO_BIG\n",
        "literal 300 does not fit in `u8`",
    );
    check_type_err(
        "i8 x\nprocedure main\n  x += 128\n",
        "literal 128 does not fit in `i8` (-128..=127)",
    );
    check_type_err(
        "i8 x\nprocedure main\n  x += 0 - 129\n",
        "literal -129 does not fit in `i8` (-128..=127)",
    );
    check_type_err(
        "u16 x\nprocedure main\n  x += 65536\n",
        "literal 65536 does not fit in `u16`",
    );
    check_type_err(
        "i16 x\nprocedure main\n  x += 32768\n",
        "literal 32768 does not fit in `i16`",
    );
    check_type_err(
        "i16 x\nprocedure main\n  x += 0 - 32769\n",
        "literal -32769 does not fit in `i16`",
    );

    // Shift amount >= bit width.
    check_type_err(
        "u8 a u8 b\nprocedure main\n  a += b << 8\n",
        "shift amount 8 is out of range for `u8` (must be below 8)",
    );
    check_type_err(
        "i8 a i8 b\nprocedure main\n  a += b >>$ 8\n",
        "shift amount 8 is out of range for `i8` (must be below 8)",
    );
    check_type_err(
        "u16 a u16 b\nprocedure main\n  a += b >> 16\n",
        "shift amount 16 is out of range for `u16` (must be below 16)",
    );
    check_type_err(
        "i32 a i32 b\nprocedure main\n  a += b >>$ 32\n",
        "shift amount 32 is out of range for `i32` (must be below 32)",
    );
}

#[test]
fn bool_complement_rotate_and_condition_restrictions() {
    // Valid bool operations and ~ on signed narrow + 32-bit types.
    check_ok(
        "\
bool a bool b
i8 s8 i8 t8
i16 s16 i16 t16
i32 s32 i32 t32
u32 u u32 k
u8 r
procedure main
  a ^= !b;
  a ^= b & 1;
  a ^= (b == 0);
  if a then b ^= 1 fi;
  s8 ^= ~t8;
  s16 ^= ~t16;
  s32 ^= ~t32;
  u ^= ~k;
  u rotl= 7;
  u rotr= r;
  s32 rotl= 31
",
    );

    // Bool prohibitions.
    check_type_err(
        "bool a\nprocedure main\n  a += 1\n",
        "arithmetic update `+=` cannot be used on `bool`",
    );
    check_type_err(
        "bool a bool b\nprocedure main\n  a ^= b + 1\n",
        "arithmetic operator `+` cannot be used on `bool`",
    );
    check_type_err(
        "bool a bool b bool c\nprocedure main\n  c ^= a < b\n",
        "ordering `<` cannot be used on `bool`",
    );
    check_type_err(
        "bool a bool b bool c\nprocedure main\n  c ^= a <$ b\n",
        "signed `<$` cannot be used on `bool`",
    );
    check_type_err(
        "bool a bool b\nprocedure main\n  a ^= b << 1\n",
        "shift operator cannot be applied to `bool`",
    );
    check_type_err(
        "bool a bool b\nprocedure main\n  a ^= ~b\n",
        "bitwise `~` cannot be applied to `bool`",
    );

    // Bitwise ~ refused on unsigned narrow types; logical ! refused on typed ints.
    check_type_err(
        "u8 a u8 b\nprocedure main\n  a ^= ~b\n",
        "bitwise `~` flips all 32 bits and cannot be applied to `u8`; use `^ 0xFF` instead",
    );
    check_type_err(
        "u16 a u16 b\nprocedure main\n  a ^= ~b\n",
        "bitwise `~` flips all 32 bits and cannot be applied to `u16`; use `^ 0xFFFF` instead",
    );
    check_type_err(
        "u8 a\nbool b\nprocedure main\n  b ^= !a\n",
        "logical `!` cannot be applied to `u8`",
    );

    // Rotation restricted to 32-bit targets with unsigned / < 32 amounts.
    check_type_err(
        "u8 a\nprocedure main\n  a rotl= 1\n",
        "rotation `rotl=` operates on 32-bit words and cannot be used on `u8`",
    );
    check_type_err(
        "i16 a\nprocedure main\n  a rotr= 1\n",
        "rotation `rotr=` operates on 32-bit words and cannot be used on `i16`",
    );
    check_type_err(
        "u32 a\nprocedure main\n  a rotl= 32\n",
        "rotation amount 32 is out of range for `u32` (must be below 32)",
    );
    check_type_err(
        "u32 a\ni8 k\nprocedure main\n  a rotl= k\n",
        "rotation `rotl=` amount must be unsigned, found signed `i8`",
    );
    check_type_err(
        "u32 a\nbool k\nprocedure main\n  a rotl= k\n",
        "rotation `rotl=` cannot take a `bool` amount",
    );

    // Conditions refuse explicitly typed non-bool integers.
    check_type_err(
        "u8 x\nprocedure main\n  if x then skip fi\n",
        "condition cannot have type `u8`",
    );
    check_type_err(
        "i16 x\nprocedure main\n  from x do skip loop skip until x == 0\n",
        "condition cannot have type `i16`",
    );
}
