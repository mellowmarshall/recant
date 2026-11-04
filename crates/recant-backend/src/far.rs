//! Long branches: the far forms of the conditional branch and the
//! conditional come-from, for labels whose offset does not fit the 16-bit
//! field of `BNZ` and `CBNZ` (crate README, Long branches).
//!
//! In the near form of [`crate::flow`], a label that a conditional jump
//! takes is a `BNZ` paired with a `CBRA` at its landing, and a label that a
//! conditional entry takes is a `BRA` paired with a `CBNZ`. `BRA` and
//! `CBRA` have 26-bit offsets; `BNZ` and `CBNZ` have
//! [`recant_emu::isa::OFF16_BITS`]. A far label keeps the conditional pair
//! near and crosses the distance with a `BRA`/`CBRA` pair. Its other side
//! (the `CBRA` or the `BRA`, asm labels `P_sL` and `P_tL`) does not change.
//!
//! - **A far conditional jump** (the `BNZ` of label `L`):
//!   `n: BNZ X, h`, then the other label's `BRA` (or `k: BRA f`, which
//!   skips the hop when the other label falls through), then
//!   `h: CBRA n` and `s: BRA t`, the far jump to the landing's `CBRA`
//!   (then `f: CBRA k`). Run backward, the `BNZ` is still the come-from
//!   that checks `X`: the far path comes back to it by `h`'s branch, the
//!   other path falls into it with BR = 0, so a false assertion of the
//!   inverse program stops with `TCome` on that `BNZ`.
//! - **A far conditional entry** (the `CBNZ` of label `L`): `t: CBRA s`,
//!   the far landing of the jump's `BRA`, and `n: BRA h`, then the other
//!   label's `CBRA` stub (or, when the other label falls through,
//!   `f: CBRA k`, with `k: BRA f` first, so the code that falls in skips
//!   the hop), then `h: CBNZ X, n`. Both paths reach the `CBNZ`: the far
//!   one by `n`'s `BRA` with BR set, the other with BR = 0. So a false
//!   assertion stops with `TCome` on the `CBNZ`, as in the near form.
//!
//! Every pair stays a branch and its come-from with one shared offset, so
//! each retraces exactly in both directions, and nothing falls into a
//! come-from: BR is 0 at every instruction but a come-from.
//!
//! [`fixpoint`] chooses the far labels: it emits the code, reads every
//! near conditional pair's distance from the labels, and makes a label far
//! when its distance does not fit, until none is added. A far form is
//! longer, so it can push other pairs out of reach; labels only become
//! far, so this ends. A program whose pairs all fit is emitted once, in
//! the near form.
//!
//! The call and return offsets (`ADDI r31`) stay 16 bits: a procedure
//! longer than about 32 K instructions is still `Error::TooFar`.

use crate::Error;
use crate::flow::{Emitted, line};
use recant_emu::asm::labels;
use recant_emu::asm_operand::signed_field;
use recant_emu::isa::{OFF16_BITS, Reg};
use std::collections::HashSet;

/// The far labels of a program: the asm label `P_sL` of each label `L` of
/// target `P` emitted in the far form.
pub type Far = HashSet<String>;

/// The asm labels of one far label `L`: its branch `s` (`P_sL`) and
/// come-from `t` (`P_tL`), the near pair `n` (the `BNZ` or `BRA`) and `h`
/// (the `CBRA` or `CBNZ`), and the skip pair `k` (`BRA`) and `f`
/// (`CBRA`).
pub struct Hop {
    /// The branch at the jump (the far `BRA`, or the jump's own `BRA`).
    pub s: String,
    /// The come-from at the landing (the far `CBRA`, or the landing's own
    /// `CBRA`).
    pub t: String,
    /// The near branch.
    pub n: String,
    /// The near come-from.
    pub h: String,
    /// The skip `BRA`.
    pub k: String,
    /// The skip `CBRA`.
    pub f: String,
}

/// The far form of a conditional jump's branch, on condition register
/// `cond`; `other` is the other label's `(P_sL, P_tL)` when it does not
/// fall through.
pub fn tail(out: &mut String, cond: Reg, hop: &Hop, other: Option<(String, String)>) {
    line(out, Some(&hop.n), &format!("BNZ {cond}, {}", hop.h));
    match &other {
        Some((s, t)) => line(out, Some(s), &format!("BRA {t}")),
        None => line(out, Some(&hop.k), &format!("BRA {}", hop.f)),
    }
    line(out, Some(&hop.h), &format!("CBRA {}", hop.n));
    line(out, Some(&hop.s), &format!("BRA {}", hop.t));
    if other.is_none() {
        line(out, Some(&hop.f), &format!("CBRA {}", hop.k));
    }
}

/// The far form of a conditional entry's come-from, on condition register
/// `cond`; `other` is the other label's `(P_tL, P_sL)` when it does not
/// fall through.
pub fn head(out: &mut String, cond: Reg, hop: &Hop, other: Option<(String, String)>) {
    if other.is_none() {
        line(out, Some(&hop.k), &format!("BRA {}", hop.f));
    }
    line(out, Some(&hop.t), &format!("CBRA {}", hop.s));
    line(out, Some(&hop.n), &format!("BRA {}", hop.h));
    match &other {
        Some((t, s)) => line(out, Some(t), &format!("CBRA {s}")),
        None => line(out, Some(&hop.f), &format!("CBRA {}", hop.k)),
    }
    line(out, Some(&hop.h), &format!("CBNZ {cond}, {}", hop.n));
}

/// The code `emit` gives with far labels that make every near conditional
/// pair (`Emitted::shorts`) fit its field: none at first, then each label
/// whose pair does not fit, until no label is added.
pub fn fixpoint(mut emit: impl FnMut(&Far) -> Result<Emitted, Error>) -> Result<Emitted, Error> {
    let too_far = |msg: String| Error::TooFar { msg };
    let mut far = Far::new();
    loop {
        let e = emit(&far)?;
        let at = labels(&e.text).map_err(|e| too_far(e.to_string()))?;
        let mut grew = false;
        for (s, t) in &e.shorts {
            let (Some(a), Some(b)) = (at.get(s), at.get(t)) else {
                return Err(too_far(format!("no label {s} or {t}")));
            };
            if signed_field(i64::from(*b) - i64::from(*a), OFF16_BITS, "offset").is_err() {
                grew |= far.insert(s.clone());
            }
        }
        if !grew {
            return Ok(e);
        }
    }
}
