//! Faults in assembled instruction operands, reverse fetch and the spatial gate.

use super::{Obligation, Translation};
use crate::cert::Verdict;
use recant_backend::spatial::LoweredSpatialPisa;
use recant_emu::encoding::{decode, encode};
use recant_emu::isa::{Instr, Reg};

/// An adversarial edit applied only after lowering and input specialization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mutant {
    /// Replace addition of a materialized constant by subtraction.
    Subtract,
    /// Rotate an exchanged payload in the opposite direction.
    RotateRight,
    /// Test zero in place of a narrow payload.
    DropWidth,
    /// Leave a nonzero address register at HALT.
    DirtyScratch,
    /// Copy the last dequeue without clearing its EXCH-RAM slot.
    DirtySlot,
    /// Load the first two dequeued words in reverse order.
    SwapSlots,
    /// Reuse the preceding slot on the first modular wrap.
    SkipWrap,
    /// Read the other channel's slot.
    CrossChannels,
    /// Store the first two receipts in reverse order.
    SwapReceipts,
    /// Fetch SUB in place of ADD only when undoing the program.
    BackwardSubtract,
    /// Execute the reversible machine without the spatial receipt gate.
    BypassCommit,
}

impl Translation<'_> {
    /// Decide the original property for a mutated binary or reversal policy.
    /// A missing mutation site is an error, as is a model that fails replay.
    pub fn challenge(&self, fault: Mutant) -> Result<Verdict, String> {
        use Mutant::*;
        let mut changed = self.image.clone();
        match fault {
            BypassCommit => {
                if self.image.memory().receipts.is_empty() {
                    return Err("missing commit receipt gate".into());
                }
                return self.check(Obligation::Backward, &changed, true);
            }
            Subtract | BackwardSubtract => replace(&mut changed, |i| match i {
                Instr::Add { d, s } => Some(Instr::Sub { d, s }),
                _ => None,
            })?,
            RotateRight => replace(&mut changed, |i| match i {
                Instr::Rotl { d, sh } if d.bits() == 1 && sh.bits() % 16 != 0 => {
                    Some(Instr::Rotr { d, sh })
                }
                _ => None,
            })?,
            DropWidth => replace(&mut changed, |i| match i {
                Instr::Srlx { d, sh, .. } => Some(Instr::Srlx {
                    d,
                    a: Reg::ZERO,
                    sh,
                }),
                _ => None,
            })?,
            DirtyScratch => {
                let last = changed
                    .words
                    .len()
                    .checked_sub(2)
                    .ok_or("missing epilogue")?;
                let Instr::Xori { d, imm } = decode(changed.words[last]) else {
                    return Err("missing address cleanup".into());
                };
                changed.words[last] = encode(Instr::Xori { d, imm: imm ^ 1 });
            }
            DirtySlot | SwapSlots | SkipWrap | CrossChannels | SwapReceipts => {
                reroute(&mut changed, fault)?
            }
        }
        if fault == BackwardSubtract {
            return self.check(Obligation::Backward, &changed, false);
        }
        let mutant = Translation {
            source: self.source,
            target: self.target.clone(),
            initial: self.initial,
            image: changed,
        };
        mutant.prove(if fault == DropWidth {
            Obligation::NullGuards
        } else {
            Obligation::Forward
        })
    }
}

fn replace(
    image: &mut LoweredSpatialPisa,
    edit: impl Fn(Instr) -> Option<Instr>,
) -> Result<(), String> {
    for word in &mut image.words {
        if let Some(new) = edit(decode(*word)) {
            *word = encode(new);
            return Ok(());
        }
    }
    Err("missing PISA-T mutation site".into())
}

/// Small constant addresses appear as matching XORI instructions around
/// an EXCH read or a guarded receipt write. Edit both halves so r3 clears.
fn reroute(image: &mut LoweredSpatialPisa, fault: Mutant) -> Result<(), String> {
    let receipt = fault == Mutant::SwapReceipts;
    let ranges = if receipt {
        &image.memory().receipts
    } else {
        &image.memory().channels
    };
    let span = if receipt { 5 } else { 2 };
    let mut sites = Vec::new();
    for (pc, window) in image.words.windows(span + 1).enumerate() {
        let Instr::Xori { d, imm } = decode(window[0]) else {
            continue;
        };
        if d.bits() != 3
            || window[span] != window[0]
            || !matches!(decode(window[span - 1]), Instr::Exch { a, .. } if a == d)
        {
            continue;
        }
        let addr = usize::from(imm);
        if let Some((&channel, _)) = ranges.iter().find(|(_, slots)| slots.contains(&addr)) {
            sites.push((pc, channel, addr));
        }
    }
    if fault == Mutant::DirtySlot {
        let pc = sites.last().ok_or("missing dequeue")?.0 + 1;
        let Instr::Exch { d, a } = decode(image.words[pc]) else {
            return Err("missing dequeue exchange".into());
        };
        image.words[pc] = encode(Instr::Mxor { d, a });
        return Ok(());
    }
    let pair = sites
        .windows(2)
        .find(|w| {
            let [(_, a, x), (_, b, y)] = w else {
                return false;
            };
            match fault {
                Mutant::CrossChannels => a != b,
                Mutant::SkipWrap => a == b && x > y && *y == ranges[b].start,
                _ => a == b && x < y,
            }
        })
        .ok_or("no matching address pair")?;
    for offset in [0, span] {
        image.words.swap(pair[0].0 + offset, pair[1].0 + offset);
    }
    Ok(())
}
