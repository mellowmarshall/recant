//! The checker's `i128` productions (`crate::llvm_gate`, #964), written
//! apart from the lifter's (`recant_lift::gate_wide128`). Trusted code:
//! the `i128` line shapes of `poly1305::clamp_r`, `poly1305::limbs`
//! (#1011) and `poly1305::mac` (#1017) at `opt-level=1` (a `load`, an
//! `and` with a constant, a `store`, an `lshr` or a `shl [nuw] [nsw]` by a
//! constant from 0 to 127, a `trunc` to `i64`, a `zext` of an `i64`, an
//! `or [disjoint]` or an `add` of two locals), each a production of its
//! kind's name (`load`, `binary`, `cast`, `store`) so that kind's metadata
//! and name rules hold on it, and the parameter `i128 noundef %v`
//! (`crate::llvm_gate_define`). #1193 and #1201 add `ashr`, `sext`,
//! `mul`, an `add` of a constant, `icmp ult` of a constant and `trunc` to
//! `i32`; #1211 adds `q16::isqrt`'s `sub`, `select`, `phi`, `icmp
//! eq|ult|ugt` of a constant or of another value, and `zext` of an `i1` or
//! an `i32`; #1224 adds `q16::div`'s `sub` from a constant, `icmp slt|sge`
//! and `sdiv` of two locals. Every other `i128` line (a shift by a value
//! or by 128 or more, another division, a compare of a value with itself,
//! a return, ...) matches no production.

use crate::llvm_gate::{def, lit, local, nat, one, opt, pow2, whole};
use crate::llvm_target::Target;

/// An integer of `i128` as LLVM prints it: digits with no leading zero
/// (`0` alone), after at most one `-` (never `-0`), in the signed range.
pub(crate) fn int128(s: &str) -> bool {
    let d = s.strip_prefix('-').unwrap_or(s);
    let digits = !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit());
    let lead = !d.starts_with('0') || s == "0";
    digits && lead && s.parse::<i128>().is_ok()
}

/// `, ptr %p, align N`, whole.
fn at(t: Option<&[&str]>) -> bool {
    let read = || one(lit(one(lit(t?, ", ptr")?, local)?, ", align")?, pow2);
    whole(read())
}

/// `%v = load i128, ptr %p, align N`.
pub(crate) fn load(t: &[&str], _: Target) -> bool {
    at(def(t).and_then(|t| lit(t, "load i128")))
}

/// `%v = and i128 %a, C`, `C` a constant.
pub(crate) fn and(t: &[&str], _: Target) -> bool {
    let read = || one(lit(one(lit(def(t)?, "and i128")?, local)?, ",")?, int128);
    whole(read())
}

/// `store i128 %v, ptr %p, align N`.
pub(crate) fn store(t: &[&str], _: Target) -> bool {
    at(lit(t, "store i128").and_then(|t| one(t, local)))
}

/// A shift amount from 0 to 127 as LLVM prints it.
fn shift(s: &str) -> bool {
    nat(s) && s.parse::<u32>().is_ok_and(|k| k < 128)
}

/// `%v = lshr i128 %a, K` (`K` from 0 to 127) or `%v = lshr i128 %a, %b` (`%b != %a`).
pub(crate) fn lshr(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = lit(def(t)?, "lshr i128")?;
        let a = *t.first()?;
        one(lit(one(t, local)?, ",")?, |b| {
            shift(b) || (local(b) && b != a)
        })
    };
    whole(read())
}

/// `%v = ashr i128 %a, K` (`K` from 0 to 127) or `%v = ashr i128 %a, %b` (`%b != %a`).
pub(crate) fn ashr(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = lit(def(t)?, "ashr i128")?;
        let a = *t.first()?;
        one(lit(one(t, local)?, ",")?, |b| {
            shift(b) || (local(b) && b != a)
        })
    };
    whole(read())
}

/// `%v = shl [nuw] [nsw] i128 %a, K`, `K` from 0 to 127.
pub(crate) fn shl(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = opt(opt(lit(def(t)?, "shl")?, "nuw"), "nsw");
        one(lit(one(lit(t, "i128")?, local)?, ",")?, shift)
    };
    whole(read())
}

/// `%v = or [disjoint] i128 %a, %b`.
pub(crate) fn or(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = opt(lit(def(t)?, "or")?, "disjoint");
        one(lit(one(lit(t, "i128")?, local)?, ",")?, local)
    };
    whole(read())
}

/// `%v = add [nuw] [nsw] i128 %a, (%b | C)`.
pub(crate) fn add(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = opt(opt(lit(def(t)?, "add")?, "nuw"), "nsw");
        one(lit(one(lit(t, "i128")?, local)?, ",")?, |s| {
            local(s) || int128(s)
        })
    };
    whole(read())
}

/// `%v = mul [nuw] [nsw] i128 %a, (%b | C)`.
pub(crate) fn mul(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = opt(opt(lit(def(t)?, "mul")?, "nuw"), "nsw");
        one(lit(one(lit(t, "i128")?, local)?, ",")?, |s| {
            local(s) || int128(s)
        })
    };
    whole(read())
}

/// `%v = icmp [samesign] eq|ult|ugt|slt|sge i128 %a, B` (#1224 adds
/// `slt` and `sge`), `B` a constant or a local other than `%a` (#1211: a
/// value compared with itself matches nothing).
pub(crate) fn icmp(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = opt(lit(def(t)?, "icmp")?, "samesign");
        let t = lit(
            one(t, |p| ["eq", "ult", "ugt", "slt", "sge"].contains(&p))?,
            "i128",
        )?;
        let a = *t.first()?;
        one(lit(one(t, local)?, ",")?, |b| {
            int128(b) || (local(b) && b != a)
        })
    };
    whole(read())
}

/// `%v = zext [nneg] i1|i32|i64 %a to i128` (#1211 adds `i1` and `i32`).
pub(crate) fn zext(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = opt(lit(def(t)?, "zext")?, "nneg");
        let t = one(t, |w| ["i1", "i32", "i64"].contains(&w))?;
        lit(one(t, local)?, "to i128")
    };
    whole(read())
}

/// `%v = sub [nuw] [nsw] i128 A, %b`, `A` a local (#1211) or a constant
/// (#1224).
pub(crate) fn sub(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = opt(opt(lit(def(t)?, "sub")?, "nuw"), "nsw");
        one(lit(one(lit(t, "i128")?, operand)?, ",")?, local)
    };
    whole(read())
}

/// `%v = sdiv i128 %a, %b` of two distinct locals (#1224, #1730:
/// self-division `%b == %a` is refused).
pub(crate) fn sdiv(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = lit(def(t)?, "sdiv i128")?;
        let a = *t.first()?;
        one(lit(one(t, local)?, ",")?, |b| local(b) && b != a)
    };
    whole(read())
}

/// `%v = freeze i128 %a` (#1730: `q16::round_div`'s division operands).
pub(crate) fn freeze(t: &[&str], _: Target) -> bool {
    whole(def(t).and_then(|t| one(lit(t, "freeze i128")?, local)))
}

/// `%v = tail call i128 @llvm.abs.i128(i128 %a, i1 false)` (#1730:
/// `q16::round_div`'s `rem_euclid` divisor magnitude; `i1 true` refused).
pub(crate) fn abs(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = lit(def(t)?, "tail call i128 @llvm.abs.i128 ( i128")?;
        lit(one(t, local)?, ", i1 false )")
    };
    whole(read())
}

/// An `i128` operand: a local or a constant.
fn operand(s: &str) -> bool {
    local(s) || int128(s)
}

/// `%v = select i1 %c, i128 A, i128 B` (#1211), or `select i1 %c, i128
/// undef, i128 %b` (#1730: `q16::round_div`'s checked-negation guard).
pub(crate) fn select(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = lit(one(lit(def(t)?, "select i1")?, local)?, ", i128")?;
        if let Some(rest) = lit(t, "undef , i128") {
            return one(rest, local);
        }
        one(lit(one(t, operand)?, ", i128")?, operand)
    };
    whole(read())
}

/// `%v = phi i128 [ v, %l ] (, [ v, %l ])*`, each `v` a local or a
/// constant (#1211).
pub(crate) fn phi(t: &[&str], _: Target) -> bool {
    let read = || {
        let mut t = lit(def(t)?, "phi i128")?;
        let mut first = true;
        loop {
            if !first {
                match lit(t, ",") {
                    Some(rest) => t = rest,
                    None => return Some(t),
                }
            }
            first = false;
            t = lit(one(lit(one(lit(t, "[")?, operand)?, ",")?, local)?, "]")?;
        }
    };
    whole(read())
}

/// `%v = sext i32|i64 %a to i128`.
pub(crate) fn sext(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = lit(def(t)?, "sext")?;
        let t = one(t, |s| s == "i64" || s == "i32")?;
        lit(one(t, local)?, "to i128")
    };
    whole(read())
}

/// `%v = trunc [nuw] [nsw] i128 %a to i32|i64`.
pub(crate) fn trunc(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = opt(opt(lit(def(t)?, "trunc")?, "nuw"), "nsw");
        let t = lit(one(lit(t, "i128")?, local)?, "to")?;
        one(t, |s| s == "i64" || s == "i32")
    };
    whole(read())
}

/// The parameter `i128 noundef %v`: the tokens after it.
pub(crate) fn param<'a, 'b>(t: &'a [&'b str]) -> Option<&'a [&'b str]> {
    one(lit(t, "i128 noundef")?, local)
}
