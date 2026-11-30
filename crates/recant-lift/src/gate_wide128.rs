//! The gate's `i128` productions (`crate::gate`, #964, #1011): the line
//! shapes of `i128` that rustc writes in `poly1305::clamp_r` at
//! `opt-level=1` (`u128::from_le_bytes(*r) & C`) and in `poly1305::limbs`
//! (`(v >> s) as u64`), and no other: a `load`, an `and` with a constant,
//! a `store`, an `lshr` by a constant from 0 to 127, a `trunc` to `i64`,
//! and a parameter `i128 noundef %v` (`crate::gate_define`). Every other
//! line of `i128` (a shift by a value or by 128 or more, `ashr`, `or`,
//! `mul`, `sub`, `add`, another cast, an `icmp`, a `phi`, a return)
//! matches no production and is refused by the gate with its construct's
//! name. Each is a production of its kind's name (`load`, `binary`,
//! `cast`, `store`), so the metadata and name rules of those kinds hold
//! on it too. The lifter reads these
//! lines as four 32-bit words (`crate::wide128`). recant-smt reads the
//! same productions apart (`llvm_gate_wide128`).

use crate::gate::{Cur, printed_int};
use crate::lex::Tok;

/// An integer of `i128` as LLVM prints it: signed, in its range.
fn int128(c: &mut Cur) -> bool {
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

/// `%v = lshr i128 %a, K`, `K` from 0 to 127.
pub(crate) fn lshr(c: &mut Cur) -> bool {
    let shift = |t: &Tok| matches!(t, Tok::Int(n) if printed_int(n) && n.parse::<u32>().is_ok_and(|k| k < 128));
    c.def() && c.w("lshr i128") && c.local() && c.p(',') && c.next(shift)
}

/// `%v = trunc [nuw] [nsw] i128 %a to i64`.
pub(crate) fn trunc(c: &mut Cur) -> bool {
    c.def()
        && c.w("trunc")
        && c.opt("nuw")
        && c.opt("nsw")
        && c.w("i128")
        && c.local()
        && c.w("to i64")
}

/// A parameter `i128 noundef %v` of the `define` line.
pub(crate) fn param(c: &mut Cur) -> bool {
    c.w("i128 noundef") && c.local()
}
