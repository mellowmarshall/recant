//! Typed arrays, locals, params, structs, contracts, imports, and derived expression typechecking.

use crate::check_harness::{TempDir, check_ok};
use crate::types_scalars::check_type_err;
use recant_ast::diag::Code;
use recant_syntax::parse_file_checked;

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
    let dir = TempDir::new("types-import");
    let lib_path = dir.path.join("lib.rc");
    let root_path = dir.path.join("main.rc");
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
