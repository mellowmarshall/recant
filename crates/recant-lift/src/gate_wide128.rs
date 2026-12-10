//! The gate's `i128` productions (`crate::gate`, #964, #1011, #1017): the
//! line shapes of `i128` that rustc writes in `poly1305::clamp_r` at
//! `opt-level=1` (`u128::from_le_bytes(*r) & C`), in `poly1305::limbs`
//! (`(v >> s) as u64`) and in `poly1305::mac` (`u128::from(h[i]) << 26i`
//! folded with `|`, then `wrapping_add(s)`), and no other: a `load`, an
//! `and` with a constant, a `store`, an `lshr` or a `shl [nuw] [nsw]` by a
//! constant from 0 to 127, a `trunc` to `i64`, a `zext` of an `i64`, an
//! `or [disjoint]` and an `add` of two values, and a parameter `i128
//! noundef %v` (`crate::gate_define`). #1193 and #1201 add `q16::mul`'s
//! and `x25519`'s lines (`ashr`, `sext`, `mul`, an `add` of a constant,
//! `icmp ult` of a constant, `trunc` to `i32`); #1211 adds `q16::isqrt`'s
//! (`sub`, `select`, `phi`, `icmp eq|ult|ugt` of a constant or of another
//! value, `zext` of an `i1` or an `i32`, a product of two values); #1224
//! adds `q16::div`'s (`sub` from a constant, `icmp slt|sge`, `sdiv` of two
//! values). Every other line of `i128` (a shift by a value or by 128 or
//! more, another division, a compare of a value with itself, another cast,
//! a return) matches no
//! production and is refused by the gate with its construct's name. Each is a production of its kind's name (`load`, `binary`,
//! `cast`, `store`), so the metadata and name rules of those kinds hold
//! on it too. The lifter reads these
//! lines as four 32-bit words (`crate::wide128`). recant-smt reads the
//! same productions apart (`llvm_gate_wide128`).

use crate::gate::{Cur, printed_int};
use crate::lex::Tok;

/// An integer of `i128` as LLVM prints it: signed, in its range.
pub(crate) fn int128(c: &mut Cur) -> bool {
    c.next(|t| matches!(t, Tok::Int(n) if printed_int(n) && n.parse::<i128>().is_ok()))
}

/// `, ptr %p, align N`.
fn at(c: &mut Cur) -> bool {
    c.p(',') && c.w("ptr") && c.local() && c.p(',') && c.w("align") && c.pow2()
}

/// `%v = load i128, ptr %p, align N`.
pub(crate) fn load(c: &mut Cur) -> bool {
    c.def() && c.w("load i128") && at(c)
}

/// `%v = and i128 %a, C`, `C` a constant.
pub(crate) fn and(c: &mut Cur) -> bool {
    c.def() && c.w("and i128") && c.local() && c.p(',') && int128(c)
}

/// `store i128 %v, ptr %p, align N`.
pub(crate) fn store(c: &mut Cur) -> bool {
    c.w("store i128") && c.local() && at(c)
}

/// A shift amount `K` from 0 to 127 as LLVM prints it.
fn shift(c: &mut Cur) -> bool {
    c.next(
        |t| matches!(t, Tok::Int(n) if printed_int(n) && n.parse::<u32>().is_ok_and(|k| k < 128)),
    )
}

fn rshift(c: &mut Cur, op: &str) -> bool {
    if !(c.def() && c.w(op) && c.w("i128")) {
        return false;
    }
    let a = c.t.get(c.i).cloned();
    c.local() && c.p(',') && (shift(c) || (c.t.get(c.i) != a.as_ref() && c.local()))
}

/// `%v = lshr i128 %a, K` (`K` from 0 to 127) or `%v = lshr i128 %a, %b` (`%b != %a`).
pub(crate) fn lshr(c: &mut Cur) -> bool {
    rshift(c, "lshr")
}

/// `%v = ashr i128 %a, K` (`K` from 0 to 127) or `%v = ashr i128 %a, %b` (`%b != %a`).
pub(crate) fn ashr(c: &mut Cur) -> bool {
    rshift(c, "ashr")
}

/// `%v = shl [nuw] [nsw] i128 %a, K`, `K` from 0 to 127.
pub(crate) fn shl(c: &mut Cur) -> bool {
    c.def()
        && c.w("shl")
        && c.opt("nuw")
        && c.opt("nsw")
        && c.w("i128")
        && c.local()
        && c.p(',')
        && shift(c)
}

/// `%v = or [disjoint] i128 %a, %b`.
pub(crate) fn or(c: &mut Cur) -> bool {
    c.def() && c.w("or") && c.opt("disjoint") && c.w("i128") && c.local() && c.p(',') && c.local()
}

/// `%v = add [nuw] [nsw] i128 %a, (%b | C)`.
pub(crate) fn add(c: &mut Cur) -> bool {
    c.def()
        && c.w("add")
        && c.opt("nuw")
        && c.opt("nsw")
        && c.w("i128")
        && c.local()
        && c.p(',')
        && (c.local() || int128(c))
}

/// `%v = mul [nuw] [nsw] i128 %a, (%b | C)`.
pub(crate) fn mul(c: &mut Cur) -> bool {
    c.def()
        && c.w("mul")
        && c.opt("nuw")
        && c.opt("nsw")
        && c.w("i128")
        && c.local()
        && c.p(',')
        && (c.local() || int128(c))
}

/// `%v = icmp [samesign] eq|ult|ugt|slt|sge i128 %a, B`, `B` a constant
/// or a local other than `%a` (#1211: a value compared with itself is
/// refused; #1224 adds `slt` and `sge`).
pub(crate) fn icmp(c: &mut Cur) -> bool {
    if !(c.def() && c.w("icmp") && c.opt("samesign")) {
        return false;
    }
    let pred = ["eq", "ult", "ugt", "slt", "sge"].iter().any(|p| c.w(p));
    if !pred || !c.w("i128") {
        return false;
    }
    let a = c.t.get(c.i).cloned();
    c.local() && c.p(',') && (int128(c) || (c.t.get(c.i) != a.as_ref() && c.local()))
}

/// `%v = zext [nneg] i1|i32|i64 %a to i128` (#1211 adds `i1` and `i32`).
pub(crate) fn zext(c: &mut Cur) -> bool {
    c.def()
        && c.w("zext")
        && c.opt("nneg")
        && (c.w("i64") || c.w("i32") || c.w("i1"))
        && c.local()
        && c.w("to i128")
}

/// `%v = sub [nuw] [nsw] i128 A, %b`, `A` a local (#1211) or a constant
/// (#1224: `q16::div`'s `0 - n`).
pub(crate) fn sub(c: &mut Cur) -> bool {
    c.def()
        && c.w("sub")
        && c.opt("nuw")
        && c.opt("nsw")
        && c.w("i128")
        && operand(c)
        && c.p(',')
        && c.local()
}

/// `%v = sdiv i128 %a, %b` of two distinct locals (#1224, #1730:
/// self-division `%b == %a` is refused).
pub(crate) fn sdiv(c: &mut Cur) -> bool {
    if !(c.def() && c.w("sdiv i128")) {
        return false;
    }
    let a = c.t.get(c.i).cloned();
    c.local() && c.p(',') && c.t.get(c.i) != a.as_ref() && c.local()
}

/// `%v = freeze i128 %a` (#1730: `q16::round_div`'s division operands).
pub(crate) fn freeze(c: &mut Cur) -> bool {
    c.def() && c.w("freeze i128") && c.local()
}

/// `%v = tail call i128 @llvm.abs.i128(i128 %a, i1 false)` (#1730:
/// `q16::round_div`'s `rem_euclid` divisor magnitude; `i1 true` refused).
pub(crate) fn abs(c: &mut Cur) -> bool {
    c.def()
        && c.w("tail call i128")
        && c.global_is("llvm.abs.i128")
        && c.p('(')
        && c.w("i128")
        && c.local()
        && c.p(',')
        && c.w("i1 false")
        && c.p(')')
}

/// An `i128` operand: a local or a constant.
fn operand(c: &mut Cur) -> bool {
    c.local() || int128(c)
}

/// `%v = select i1 %c, i128 A, i128 B` (#1211), or `select i1 %c, i128
/// undef, i128 %b` (#1730: `q16::round_div`'s checked-negation guard).
pub(crate) fn select(c: &mut Cur) -> bool {
    if !(c.def() && c.w("select i1") && c.local() && c.p(',') && c.w("i128")) {
        return false;
    }
    if c.attempt(|c| c.w("undef") && c.p(',') && c.w("i128") && c.local()) {
        return true;
    }
    operand(c) && c.p(',') && c.w("i128") && operand(c)
}

/// `%v = phi i128 [ v, %l ] (, [ v, %l ])*`, each `v` a local or a
/// constant (#1211).
pub(crate) fn phi(c: &mut Cur) -> bool {
    if !(c.def() && c.w("phi i128")) {
        return false;
    }
    let mut first = true;
    loop {
        if !first && !c.p(',') {
            return true;
        }
        first = false;
        if !(c.p('[') && operand(c) && c.p(',') && c.local() && c.p(']')) {
            return false;
        }
    }
}

/// `%v = sext i32|i64 %a to i128`.
pub(crate) fn sext(c: &mut Cur) -> bool {
    c.def() && c.w("sext") && (c.w("i64") || c.w("i32")) && c.local() && c.w("to i128")
}

/// `%v = trunc [nuw] [nsw] i128 %a to i32|i64`.
pub(crate) fn trunc(c: &mut Cur) -> bool {
    c.def()
        && c.w("trunc")
        && c.opt("nuw")
        && c.opt("nsw")
        && c.w("i128")
        && c.local()
        && c.w("to")
        && (c.w("i64") || c.w("i32"))
}

/// A parameter `i128 noundef %v` of the `define` line.
pub(crate) fn param(c: &mut Cur) -> bool {
    c.w("i128 noundef") && c.local()
}
