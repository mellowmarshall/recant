//! Long calls: the form of a call site whose call or return offset does
//! not fit the signed 16-bit immediate of `ADDI r31` (crate README, Long
//! calls).
//!
//! The near call ([`crate::rules::flows::FLOWS`], `call`) is
//! `ADDI r31, c - p; p: SWAPBR r31; ADDI r31, e - p` for the callee's entry
//! `c` and exit `e`. A long call (`call-up` when the callee lies after the
//! site, `call-down` before it) adds the same two offsets to r31 with more
//! `ADDI`s, and nothing else changes: `k / n` chunks of `n` (or `-n`, `n`
//! being [`flows::CHUNK`]), then `c - p - k` (or `+ k`) before the `SWAPBR`; after it
//! `e - c`, the same rest again, and the same chunks. So r31 holds `c - p`
//! at the `SWAPBR` going out, and `p - e` from the return becomes 0 again:
//! the link discipline of the near call, both ways. `e - c` is the callee's
//! own exit offset, which its exit code already needs to fit.
//!
//! [`fixpoint`] chooses the far labels ([`crate::far`]) and the long calls
//! together: it emits the code, and makes far every near conditional pair
//! that does not fit, and long every call whose offsets do not fit, until
//! neither is added. A call only grows (its chunks only grow: code only
//! grows, so a distance only grows), so this ends. A program whose pairs
//! and calls all fit is emitted once, as before.

use crate::Error;
use crate::emitted::Emitted;
use crate::far::{self, Far};
use crate::rules::flows::{self, FlowInst};
use recant_emu::asm::labels;
use recant_emu::asm_operand::Labels;
use recant_emu::isa::Reg;
use std::collections::{BTreeMap, HashMap};

/// The long calls of a program: each long call site's asm label (`P_cN`)
/// and its chunks `k`, signed (positive: the callee lies after the site).
pub type Long = BTreeMap<String, i64>;

/// No long calls.
pub const NONE: &Long = &BTreeMap::new();

/// The size of one chunk (the template table's).
const CHUNK: i64 = flows::CHUNK as i64;

/// A call site: the callee's entry and exit and the site (`SWAPBR`) asm
/// labels.
pub type Site = [String; 3];

/// The template instance of the call at `site` on link register `lk`:
/// the near `call`, or the long form with chunks `k` (`long`).
pub fn inst(lk: Reg, site: &Site, long: Option<i64>) -> FlowInst {
    let (name, k) = match long {
        None => ("call", 0),
        Some(k) if k > 0 => ("call-up", k),
        Some(k) => ("call-down", -k),
    };
    FlowInst::of(name, vec![lk], site.to_vec(), k.unsigned_abs() as u32)
}

/// Whether `v` fits a signed 16-bit immediate.
pub(crate) fn fits(v: i64) -> bool {
    i16::try_from(v).is_ok()
}

/// The chunks a call needs, by its entry offset `d` and exit offset `x`
/// under its chunks now (`now`): `None` when it fits as it is, else the
/// fewest chunks whose rest `d - k` fits.
pub(crate) fn needs(d: i64, x: i64, now: Option<i64>) -> Option<i64> {
    let ok = match now {
        None => fits(d) && fits(x),
        Some(k) => fits(d - k),
    };
    if ok {
        return None;
    }
    let n = ((d.abs() - CHUNK).max(1) + CHUNK - 1) / CHUNK;
    Some(if d > 0 { n * CHUNK } else { -n * CHUNK })
}

pub(crate) fn delta(k: i64) -> Option<(u32, u32)> {
    let abs = u32::try_from(k.unsigned_abs()).ok()?;
    if abs == 0 || !abs.is_multiple_of(flows::CHUNK) {
        return None;
    }
    let n = abs / flows::CHUNK;
    Some((n, n.checked_mul(2)?.checked_add(1)?))
}

/// The calls of `calls` that do not fit under `long`, with the chunks
/// they need, from the label indices `at`.
pub fn grows(long: &Long, calls: &[Site], at: &Labels) -> Result<Long, Error> {
    grows_with(long, calls, |l| at.get(l).copied())
}

pub(crate) fn grows_with(
    long: &Long,
    calls: &[Site],
    at: impl Fn(&str) -> Option<u32>,
) -> Result<Long, Error> {
    let mut add = Long::new();
    for [entry, exit, site] in calls {
        let pos = |l: &String| {
            at(l).map(i64::from).ok_or_else(|| Error::TooFar {
                msg: format!("no label {l}"),
            })
        };
        let (c, e, p) = (pos(entry)?, pos(exit)?, pos(site)?);
        if let Some(k) = needs(c - p, e - p, long.get(site).copied()) {
            add.insert(site.clone(), k);
        }
    }
    Ok(add)
}

pub(crate) fn check_grows_emitted(
    e: &Emitted,
    far: &Far,
    long: &Long,
) -> Result<(Far, Long), Error> {
    if e.labels.is_empty() && (!e.shorts.is_empty() || !e.calls.is_empty()) {
        let at = labels(&e.text).map_err(|e| Error::TooFar { msg: e.to_string() })?;
        let af = far::grows(far, &e.shorts, |l| at.get(l).copied())?;
        let al = grows(long, &e.calls, &at)?;
        Ok((af, al))
    } else {
        let mut at: HashMap<&str, u32> = HashMap::with_capacity(e.labels.len());
        for (l, o) in &e.labels {
            if at.insert(l.as_str(), *o).is_some() {
                return Err(Error::TooFar {
                    msg: format!("label `{l}` defined twice"),
                });
            }
        }
        let af = far::grows(far, &e.shorts, |l| at.get(l).copied())?;
        let al = grows_with(long, &e.calls, |l| at.get(l).copied())?;
        Ok((af, al))
    }
}

/// Each long call's rest (`c - p - k`) must fit `ADDI`'s signed immediate,
/// as [`crate::compile`] checks it.
pub fn check(long: &Long, calls: &[Site], at: &Labels) -> Result<(), Error> {
    for [entry, _, site] in calls {
        let Some(k) = long.get(site) else {
            continue;
        };
        let (Some(c), Some(p)) = (at.get(entry), at.get(site)) else {
            return Err(Error::TooFar {
                msg: format!("no label {entry} or {site}"),
            });
        };
        let rest = i64::from(*c) - i64::from(*p) - k;
        if !fits(rest) {
            return Err(Error::TooFar {
                msg: format!("the long call at {site} leaves {rest}"),
            });
        }
    }
    Ok(())
}

/// The code `emit` gives with far labels and long calls under which every
/// near conditional pair (`Emitted::shorts`) and every call
/// (`Emitted::calls`) fits: none at first, then each that does not fit
/// ([`far::grows`], [`grows`]), until none is added. Its far labels and
/// long calls come with it.
pub fn fixpoint(
    mut emit: impl FnMut(&Far, &Long) -> Result<Emitted, Error>,
) -> Result<(Emitted, Long), Error> {
    let first = emit(&Far::new(), NONE)?;
    fixpoint_from(first, emit)
}

pub(crate) fn fixpoint_from(
    first: Emitted,
    mut emit: impl FnMut(&Far, &Long) -> Result<Emitted, Error>,
) -> Result<(Emitted, Long), Error> {
    let (mut far, mut long) = (Far::new(), Long::new());
    let mut e = first;
    loop {
        let (add_far, add_long) =
            if e.labels.is_empty() && (!e.shorts.is_empty() || !e.calls.is_empty()) {
                let at = labels(&e.text).map_err(|e| Error::TooFar { msg: e.to_string() })?;
                let af = far::grows(&far, &e.shorts, |l| at.get(l).copied())?;
                let al = grows(&long, &e.calls, &at)?;
                (af, al)
            } else {
                let mut at: HashMap<&str, u32> = HashMap::with_capacity(e.labels.len());
                for (l, o) in &e.labels {
                    if at.insert(l.as_str(), *o).is_some() {
                        return Err(Error::TooFar {
                            msg: format!("label `{l}` defined twice"),
                        });
                    }
                }
                let af = far::grows(&far, &e.shorts, |l| at.get(l).copied())?;
                let al = grows_with(&long, &e.calls, |l| at.get(l).copied())?;
                (af, al)
            };
        if add_far.is_empty() && add_long.is_empty() {
            return Ok((e, long));
        }
        far.extend(add_far);
        long.extend(add_long);
        e = emit(&far, &long)?;
    }
}
