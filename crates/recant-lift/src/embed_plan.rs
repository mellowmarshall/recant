//! The lifter's attempts at one function (`crate::embed`): the plan of
//! the loops it unrolls, the outermost first, the store loops `keep` kept
//! as loops (`crate::store_loop`), then the walks, each loop that is not
//! in place unrolled in turn.

use super::{Lifted, MAX_UNROLLED, MAX_UNROLLED_WIDE, RULES, build};
use crate::bound;
use crate::consume::Contract;
use crate::error::Error;
use crate::llvm::Function;
use crate::position::Positions;
use crate::unroll::{self, Unrolled};
use std::collections::BTreeSet;

/// An attempt's failure: the error, and whether it is the size limit.
pub(super) type Failed = (Error, bool);

/// Lift `f`, unrolling every loop of more than one block but the store
/// loops at `keep`.
pub(super) fn attempt(
    f: &Function,
    keep: &BTreeSet<String>,
    (pos, callees): (&Positions, &[crate::scall::Callee]),
    most: Contract,
    guarded: bool,
) -> Result<Lifted, Failed> {
    let other = |e: Error| (e, false);
    let large = |e: Error| (e, true);
    let mut plan = Vec::new();
    // the loops of more than one block, the outermost first: unrolling a
    // loop makes copies of the loops inside it loops of the result
    let mut g = f.clone();
    while let Some(lp) = unroll::outermost(&g, keep).map_err(other)? {
        let block = g.blocks[lp.header].label.clone();
        let (times, steps) = bound::bound(&g, &lp).ok_or_else(|| {
            other(Error::Unstructured {
                func: f.name.clone(),
                msg: format!(
                    "a loop of more than one block (`%{}` jumps back to `%{block}`) with no trip-count bound the lifter can state ({RULES})",
                    unroll::latch_label(&g, &lp)
                ),
            })
        })?;
        g = unroll::unroll(&g, &lp, times).map_err(other)?;
        sized(&g, &f.name).map_err(large)?;
        plan.push(Unrolled {
            block,
            times,
            steps,
        });
    }
    loop {
        let mut g = f.clone();
        for u in &plan {
            let lp = unroll::find(&g, &u.block).map_err(other)?;
            g = unroll::unroll(&g, &lp, u.times).map_err(other)?;
        }
        // the instructions of each attempt, unrolled, charged once
        // (recant-meter, scripts/ship/tiers.md); an attempt past the size
        // limit lifts nothing
        let insts = sized(&g, &f.name).map_err(large)?;
        recant_meter::charge(recant_meter::Unit::Lift, insts as u64);
        let walk = |preserve: bool, down: Option<(String, String)>| {
            build(
                (pos, callees),
                &g,
                plan.clone(),
                most,
                (preserve, down, guarded),
                keep,
            )
        };
        let (e, at) = match walk(false, None) {
            // (erased here when the first walk changed no input:
            // `crc32::checksum`'s slice loop then counts down)
            Ok((l, false)) => return Ok(countdown(l, insts, |d| walk(false, Some(d)))),
            // the walk again with the inputs kept (`crate::erase`), charged
            // once more; any failure keeps the first walk's `inv(C)`
            Ok((l, true)) => {
                recant_meter::charge(recant_meter::Unit::Lift, insts as u64);
                return Ok(match walk(true, None) {
                    Ok((kept, _)) if kept.erased => countdown(kept, insts, |d| walk(true, Some(d))),
                    _ => l,
                });
            }
            Err(failed) => failed,
        };
        let (Error::NotInPlace { func, line, msg }, Some(b)) = (&e, at) else {
            return Err(other(e));
        };
        // the loop that failed, and every other copy of its LLVM block
        // that is a loop not yet unrolled: the copies are one loop renamed,
        // so each would fail in place alike
        let base = unroll::original(&g.blocks[b].label).to_string();
        let mut found = false;
        for lp in unroll::loops(&g).map_err(other)? {
            let block = g.blocks[lp.header].label.clone();
            if unroll::original(&block) != base || plan.iter().any(|u| u.block == block) {
                continue;
            }
            let Some((times, steps)) = bound::bound(&g, &lp) else {
                return Err(other(Error::NotInPlace {
                    func: func.clone(),
                    line: *line,
                    msg: format!(
                        "{msg}, and it has no trip-count bound the lifter can state ({RULES})"
                    ),
                }));
            };
            found = true;
            plan.push(Unrolled {
                block,
                times,
                steps,
            });
        }
        if !found {
            return Err(other(Error::NotInPlace {
                func: func.clone(),
                line: *line,
                msg: format!(
                    "{msg}, and it has no trip-count bound the lifter can state ({RULES})"
                ),
            }));
        }
    }
}

/// `l` in the countdown form (#787, `crate::inplace`) when it is an erased
/// slice loop: the walk again by `walk` with the loop's counter phi and
/// length, charged once more; any failure keeps `l`.
fn countdown<E>(
    l: Lifted,
    insts: usize,
    walk: impl FnOnce((String, String)) -> Result<(Lifted, bool), E>,
) -> Lifted {
    let form = l.trips.first().and_then(|t| t.passes.as_ref().ok());
    let Some(crate::trips::Form::SliceLen { phi, len, .. }) = form.map(|c| &c.form) else {
        return l;
    };
    if !l.erased {
        return l;
    }
    recant_meter::charge(recant_meter::Unit::Lift, insts as u64);
    match walk((phi.clone(), len.clone())) {
        Ok((down, _)) if down.erased => down,
        _ => l,
    }
}

/// The instructions of the unrolled function `g` (phis and terminators
/// counted), or its refusal past [`MAX_UNROLLED`] ([`MAX_UNROLLED_WIDE`]
/// for a four-word reading).
fn sized(g: &Function, func: &str) -> Result<usize, Error> {
    let insts: usize = g
        .blocks
        .iter()
        .map(|b| b.phis.len() + b.insts.len() + 1)
        .sum();
    let most = if g.wide {
        MAX_UNROLLED_WIDE
    } else {
        MAX_UNROLLED
    };
    if insts > most {
        return Err(Error::Unstructured {
            func: func.to_string(),
            msg: format!(
                "the unrolled function has {insts} instructions, more than the lifter's limit of {most}"
            ),
        });
    }
    Ok(insts)
}
