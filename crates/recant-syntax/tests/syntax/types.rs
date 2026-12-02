//! Tests for explicit integer and boolean scalar types (`bool`, `i8`, `u8`,
//! `i16`, `u16`, `i32`, `u32`, issue #1061, `R-WF-027` `type-mismatch`).

use recant_syntax::diag::{Code, Diagnostic};
use recant_syntax::{parse_checked, parse_file_checked};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

fn check_ok(src: &str) {
    if let Err(ds) = parse_checked(src) {
        panic!("expected clean parse/check, got: {ds:#?}");
    }
}

fn check_type_err(src: &str, needle: &str) -> Vec<Diagnostic> {
    let ds = parse_checked(src).expect_err("expected R-WF-027 type-mismatch");
    assert!(
        ds.iter()
            .any(|d| d.code == Code::TypeMismatch && d.message.contains(needle)),
        "expected TypeMismatch containing {needle:?}, got: {ds:#?}"
    );
    ds
}

fn temp_dir(tag: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("recant-types-{tag}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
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

#[test]
fn typed_arrays_raw_memory_and_index_checks() {
    check_ok(
        "\
array u8 bytes[4]
array bool flags[2]
u8 v u8 idx
bool f
procedure main
  for i = 0 to 3 do
    v ^= bytes[i];
    bytes[idx] += 1;
    v ^= bytes[i]
  rof;
  f <=> flags[0];
  flags[1] ^= f
",
    );

    check_type_err(
        "array u8 a[4]\nu16 x\nprocedure main\n  x <=> a[0]\n",
        "cannot exchange `u16` and `u8`",
    );
    check_type_err(
        "array i8 a[4]\nu8 x\nprocedure main\n  x ^= a[0]\n",
        "cannot xor `u8` and `i8`",
    );
    check_type_err(
        "array u8 a[4]\nprocedure main\n  a[0] += 256\n",
        "literal 256 does not fit in `u8`",
    );
    check_type_err(
        "array u8 a[4]\ni8 i\nprocedure main\n  a[i] += 1\n",
        "array index must be unsigned, found signed `i8`",
    );
    check_type_err(
        "array u8 a[4]\nbool i\nprocedure main\n  a[i] += 1\n",
        "array index must be an unsigned integer, found `bool`",
    );
    check_type_err(
        "u8 x\nprocedure main\n  x <=> m[0]\n",
        "raw memory `m[e]` holds untyped words and cannot be accessed with `u8`",
    );
    check_type_err(
        "w\ni8 idx\nprocedure main\n  w <=> m[idx]\n",
        "array index must be unsigned, found signed `i8`",
    );
}

#[test]
fn typed_locals_params_structs_contracts_and_imports() {
    // Local explicit & inferred type checking (including delocal).
    check_ok(
        "\
u16 a
procedure main
  local t = a + 1 do
    a += 2
  delocal t = a - 1;
  local bool b = (a < 10) do
    skip
  delocal b = (a < 10)
",
    );
    check_type_err(
        "u16 a\nprocedure main\n  local u8 t = a do skip delocal t = 0\n",
        "expected `u8`, found `u16`",
    );
    check_type_err(
        "u16 a\nprocedure main\n  local t = a do skip delocal t = 70000\n",
        "literal 70000 does not fit in `u16`",
    );

    // Parameter and call argument type mismatches (scalar, array element type, untyped vs typed).
    check_type_err(
        "u16 x\nprocedure p(u8 a)\n  a += 1\nprocedure main\n  call p(x)\n",
        "argument `x` has type `u16`, expected `u8` for parameter `a` of `p`",
    );
    check_type_err(
        "u8 x\nprocedure p(a)\n  a += 1\nprocedure main\n  call p(x)\n",
        "argument `x` has type `u8`, expected `word` for parameter `a` of `p`",
    );
    check_type_err(
        "array u8 a[4]\nprocedure p(array i8 buf[4])\n  buf[0] += 1\nprocedure main\n  call p(a)\n",
        "argument `a` has type `array u8[4]`, expected `array i8[4]` for parameter `buf` of `p`",
    );

    // Contract type checking (signedness, old, array element, condition type).
    check_type_err(
        "i8 x\nprocedure main\n  requires x < 10\n  x += 1\n",
        "unsigned `<` cannot be used on signed `i8`",
    );
    check_type_err(
        "u8 x\nprocedure main\n  ensures old(x) == 300\n  x += 1\n",
        "literal 300 does not fit in `u8`",
    );
    check_type_err(
        "array i16 a[2]\nprocedure main\n  requires a[0] < 10\n  a[0] += 1\n",
        "unsigned `<` cannot be used on signed `i16`",
    );
    check_type_err(
        "u8 x\nprocedure main\n  requires x\n  x += 1\n",
        "condition cannot have type `u8`",
    );

    // Multi-file import: exported typed struct + typed proc + anchored imported error.
    let dir = temp_dir("import");
    let lib_path = dir.join("lib.rc");
    let root_path = dir.join("main.rc");
    std::fs::write(
        &lib_path,
        "\
struct Pair { i8 lo, u8 hi }
procedure bump(struct Pair p)
  if p.lo <$ 0 then p.hi += 1 fi
",
    )
    .expect("write lib");
    let ok_root = "\
import \"lib.rc\"
struct Pair item
procedure main
  call bump(item)
";
    std::fs::write(&root_path, ok_root).expect("write root");
    parse_file_checked(&root_path, ok_root).expect("imported typed struct and proc work");

    // Type error inside imported procedure reports imported file + line:col.
    std::fs::write(
        &lib_path,
        "\
struct Pair { i8 lo, u8 hi }
procedure bump(struct Pair p)
  if p.lo < 0 then p.hi += 1 fi
",
    )
    .expect("write bad lib");
    let errs = parse_file_checked(&root_path, ok_root).expect_err("imported type error");
    assert!(
        errs.iter().any(|d| d.code == Code::TypeMismatch
            && d.message.contains("`lib.rc` (3:")
            && d.message.contains("signed `i8`")),
        "expected anchored imported R-WF-027 diagnostic, got: {errs:#?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn derived_ops_negation_logic_assert_and_const_exprs_typecheck() {
    // Valid uses with #1054 derived expressions, unary -, const exprs, and assert.
    check_ok(
        "\
const NEG_FIVE = -5
const BYTE_MAX = (1 << 8) - 1
bool a bool b
i8 s8 i8 t8
u8 x8 u8 y8
procedure main
  assert a || b;
  assert (x8 != y8) && (x8 <= BYTE_MAX) && (x8 >= 0) && (y8 > 0);
  assert (s8 != t8) && (s8 >=$ NEG_FIVE);
  s8 += -128;
  s8 += -t8;
  x8 += BYTE_MAX;
  a ^= (s8 != 0) && b
",
    );

    // Unsigned >, <=, >= refused on signed types and bool.
    check_type_err(
        "i8 a\nbool o\nprocedure main\n  o ^= a > 0\n",
        "unsigned `>` cannot be used on signed `i8`; use signed `>$` instead",
    );
    check_type_err(
        "i16 a\nbool o\nprocedure main\n  o ^= a <= 10\n",
        "unsigned `<=` cannot be used on signed `i16`; use signed `<=$` instead",
    );
    check_type_err(
        "i32 a\nbool o\nprocedure main\n  o ^= a >= 0\n",
        "unsigned `>=` cannot be used on signed `i32`; use signed `>=$` instead",
    );
    check_type_err(
        "bool a bool b\nprocedure main\n  assert a > b\n",
        "ordering `>` cannot be used on `bool`",
    );

    // Unary - refused on unsigned types and bool, and negative literal refused on unsigned.
    check_type_err(
        "u8 a u8 b\nprocedure main\n  a += -b\n",
        "unary `-` cannot be applied to unsigned `u8`",
    );
    check_type_err(
        "bool a bool b\nprocedure main\n  a ^= -b\n",
        "unary `-` cannot be applied to `bool`",
    );
    check_type_err("u8 a\nprocedure main\n  a += -1\n", "does not fit in `u8`");
    check_type_err(
        "const NEG_BIG = -129\ni8 a\nprocedure main\n  a += NEG_BIG\n",
        "literal -129 does not fit in `i8`",
    );

    // &&, ||, and assert refuse explicitly typed non-bool integers.
    check_type_err(
        "u8 a\nbool b\nprocedure main\n  assert a && b\n",
        "logical `&&` cannot take `u8`",
    );
    check_type_err(
        "i16 a\nbool b\nprocedure main\n  assert b || a\n",
        "logical `||` cannot take `i16`",
    );
    check_type_err(
        "u8 a\nprocedure main\n  assert a\n",
        "condition cannot have type `u8`",
    );

    // Untyped word programs retain 100% v0 compatibility on predicate expressions,
    // while explicit `bool` strictly rejects shifts and out-of-range comparisons.
    check_ok(
        "\
v0 v1
procedure main
  v0 += (!1 == 3);
  v1 ^= (!v0 << 26);
  v1 ^= ~(!v0)
",
    );
    check_type_err(
        "bool b\nbool out\nprocedure main\n  out ^= (b == 3)\n",
        "literal 3 does not fit in `bool`",
    );
}
