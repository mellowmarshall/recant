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
//! The layout of both far forms (the far conditional jump and the far
//! conditional entry, with their skip stubs) is in the crate README, Long
//! branches; [`inst`] gives their template instances.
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
use crate::emitted::Emitted;
use crate::rules::flows::FlowInst;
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

/// The far form of the label `hop` names: its template instance
/// ([`crate::rules::flows::FLOWS`]), on condition register `cond`, of a
/// conditional jump (`entry` false) or entry; `other` is the other
/// label's `(P_sL, P_tL)` when it does not fall through.
pub fn inst(cond: Reg, hop: &Hop, other: Option<(String, String)>, entry: bool) -> FlowInst {
    let (s, t, n, h) = (hop.s.clone(), hop.t.clone(), hop.n.clone(), hop.h.clone());
    let (name, last) = match (entry, other) {
        (false, None) => ("far-jump", [hop.k.clone(), hop.f.clone()]),
        (false, Some((s2, t2))) => ("far-jump-or", [s2, t2]),
        (true, None) => ("far-entry", [hop.k.clone(), hop.f.clone()]),
        (true, Some((s2, t2))) => ("far-entry-or", [s2, t2]),
    };
    let [a, b] = last;
    FlowInst::of(name, vec![cond], vec![s, t, n, h, a, b], 0)
}

/// The code `emit` gives with far labels that make every near conditional
/// pair (`Emitted::shorts`) fit its field: none at first, then each label
/// whose pair does not fit ([`grows`]), until no label is added.
pub fn fixpoint(emit: impl FnMut(&Far) -> Result<Emitted, Error>) -> Result<Emitted, Error> {
    fixpoint_by(emit, |far, e| {
        let at = labels(&e.text).map_err(|e| Error::TooFar { msg: e.to_string() })?;
        grows(far, &e.shorts, |l| at.get(l).copied())
    })
}

/// [`fixpoint`] on any emission: `emit` under the far labels, `grows` the
/// labels that emission adds.
pub fn fixpoint_by<E>(
    mut emit: impl FnMut(&Far) -> Result<E, Error>,
    mut grows: impl FnMut(&Far, &E) -> Result<Far, Error>,
) -> Result<E, Error> {
    let mut far = Far::new();
    loop {
        let e = emit(&far)?;
        let add = grows(&far, &e)?;
        if add.is_empty() {
            return Ok(e);
        }
        far.extend(add);
    }
}

/// The labels an emission under `far` adds: the branch label of each near
/// pair in `shorts` whose distance (its labels' instruction indices,
/// `at`) does not fit the `BNZ`/`CBNZ` offset field, and that is not far
/// yet.
pub fn grows(
    far: &Far,
    shorts: &[(String, String)],
    at: impl Fn(&str) -> Option<u32>,
) -> Result<Far, Error> {
    let mut add = Far::new();
    for (s, t) in shorts {
        let (Some(a), Some(b)) = (at(s), at(t)) else {
            return Err(Error::TooFar {
                msg: format!("no label {s} or {t}"),
            });
        };
        let off = i64::from(b) - i64::from(a);
        if signed_field(off, OFF16_BITS, "offset").is_err() && !far.contains(s) {
            add.insert(s.clone());
        }
    }
    Ok(add)
}
