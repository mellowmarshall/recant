//! The gate's `i128` productions (`crate::gate`, #964): the three line
//! shapes of `i128` that rustc writes in `poly1305::clamp_r` at
//! `opt-level=1` (`u128::from_le_bytes(*r) & C`), and no other. Every
//! other line of `i128` (a shift, `or`, `mul`, `sub`, `add`, a cast, an
//! `icmp`, a `phi`, a parameter, a return) matches no production and is
//! refused by the gate with its construct's name. Each is a production of
//! its kind's name (`load`, `binary`, `store`), so the metadata and name
//! rules of those kinds hold on it too. The lifter reads these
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
