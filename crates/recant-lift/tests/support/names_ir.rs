//! The near misses and agreements of the name table (#566), shared by
//! the lifter's `tests/names.rs` and recant-smt's `tests/certs/names.rs`.
//! Each near miss is the kernels fixture's IR (rustc's, x86-64) with one
//! line of one function changed so that a name is used at another type
//! than its definition's, is defined twice, or has no definition: IR that
//! LLVM's parser rejects. Each is refused by both readers by the part of
//! the refusal it names (the rule, the name and both types). Each
//! agreement is a real line the rule must keep: a use before its
//! definition in line order, and `define` lines whose attributes hold
//! other type words.

use super::edit::edited;
use super::grammar_ir::NearMiss;

/// `crc32_step`: `%shifted.i` and `%0` are `i32`, `%_4.i` is `i1`.
pub const STEP: &str = "7kernels10crc32_step(";
/// `ops_branches`: a `phi` of four blocks and two conditional branches.
pub const BRANCHES: &str = "7kernels12ops_branches(";
/// `ops_minmax`: `zext`s of an `i8` and of an `i16`.
pub const MINMAX: &str = "7kernels10ops_minmax(";
/// `chacha20::initial_state`: its stores.
pub const INIT: &str = "8chacha2013initial_state(";
/// `qr_rounds_a`: a loop whose `phi`s use values the loop defines later.
pub const ROUNDS: &str = "7kernels11qr_rounds_a(";

const SELECT: &str = "select i1 %_4.i, i32 %0, i32 %shifted.i";
const XOR: &str = "%0 = xor i32 %shifted.i, -306674912";
const RET: &str = "ret i32 %_0.sroa.0.0.i";

/// The near misses, each with the part of both readers' refusal.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let nm = |what, at, old: &str, new: &str, want| NearMiss {
        what,
        at,
        ir: edited(ir, at, old, new),
        want,
    };
    vec![
        nm(
            "a `select` whose condition is an `i32` (#566's finding)",
            STEP,
            SELECT,
            "select i1 %0, i32 %_4.i, i32 %shifted.i",
            "a local name used at another type than its definition's: `%0` is `i32`, used as `i1`",
        ),
        nm(
            "a binary operation's second operand an `i1`",
            STEP,
            XOR,
            "%0 = xor i32 %shifted.i, %_4.i",
            "a local name used at another type than its definition's: `%_4.i` is `i1`, used as `i32`",
        ),
        nm(
            "an `i1` returned as `i32`",
            STEP,
            RET,
            "ret i32 %_4.i",
            "a local name used at another type than its definition's: `%_4.i` is `i1`, used as `i32`",
        ),
        nm(
            "a `phi`'s value and block swapped",
            BRANCHES,
            "[ %2, %bb3 ]",
            "[ %bb3, %2 ]",
            "a local name used at another type than its definition's: `%bb3` is `label`, used as `i32`",
        ),
        nm(
            "a `br`'s condition and label swapped",
            BRANCHES,
            "br i1 %_5, label %bb1, label %bb7",
            "br i1 %bb1, label %_5, label %bb7",
            "a local name used at another type than its definition's: `%bb1` is `label`, used as `i1`",
        ),
        nm(
            "a `store`'s value and pointer swapped",
            INIT,
            "store i32 %counter, ptr %s.sroa.6.0._0.sroa_idx, align 4",
            "store i32 %s.sroa.6.0._0.sroa_idx, ptr %counter, align 4",
            "a local name used at another type than its definition's: `%s.sroa.6.0._0.sroa_idx` is `ptr`, used as `i32`",
        ),
        nm(
            "a `zext` of an `i16` read as an `i8`",
            MINMAX,
            "zext i8 %_6 to i32",
            "zext i8 %u to i32",
            "a local name used at another type than its definition's: `%u` is `i16`, used as `i8`",
        ),
        nm(
            "a use of a name no line defines",
            STEP,
            RET,
            "ret i32 %nope",
            "a local name with no definition in the function: `%nope` (used as `i32`)",
        ),
        nm(
            "a name defined twice",
            STEP,
            XOR,
            "%_4.i = xor i32 %shifted.i, -306674912",
            "a local name defined twice in the function: `%_4.i`",
        ),
    ]
}

/// The agreements of line order: (what, the function, a part of the line
/// that uses the name, a part of the line that defines it later).
pub const LATER: [(&str, &str, &str, &str); 3] = [
    (
        "a `phi` that uses a value its loop defines later",
        ROUNDS,
        "[ %_0.i13.i.1, %bb5 ]",
        "%_0.i13.i.1 = add",
    ),
    (
        "a label used before its block",
        BRANCHES,
        "br i1 %_5, label %bb1, label %bb7",
        "bb1:",
    ),
    (
        "a `phi` from a block that comes later",
        BRANCHES,
        "[ %2, %bb3 ]",
        "bb3:",
    ),
];

/// An agreement of a `define` line: what, the function, its slice
/// capacities.
pub type Define = (&'static str, &'static str, &'static [(&'static str, u32)]);

/// The agreements of `define` lines whose attributes hold other type
/// words.
pub const DEFINES: [Define; 3] = [
    (
        "a pointer parameter `sret([16 x i8])` (an `i8` in its attribute)",
        "7kernels2qr(",
        &[],
    ),
    (
        "an `i64` parameter with `range(i64 0, ...)`",
        "5crc328checksum(",
        &[("data.0", 8)],
    ),
    (
        "a result `range(i32 0, 16777216)` before the parameters",
        MINMAX,
        &[],
    ),
];

/// The lines of the function whose `define` line holds `at`, to its `}`.
pub fn lines<'t>(ir: &'t str, at: &str) -> Vec<&'t str> {
    let mut out: Vec<&str> = Vec::new();
    for l in ir
        .lines()
        .skip_while(|l| !(l.starts_with("define ") && l.contains(at)))
    {
        out.push(l);
        if l.starts_with('}') {
            break;
        }
    }
    out
}
