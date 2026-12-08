use super::{ParkPrice, ParkSpan};
use crate::ancilla;
use recant_backend::regs::MAX_RESIDENT;
use recant_mir::ir::{FlagOp, Instr, Module};
use std::cmp::Reverse;

pub(super) fn existing_park_targets(m: &Module) -> Vec<bool> {
    let mut parked = vec![false; m.vars.len()];
    for proc in std::iter::once(&m.main).chain(&m.procs) {
        for b in &proc.blocks {
            let has_park = b.body.iter().any(|i| {
                matches!(
                    i,
                    Instr::Flag {
                        op: FlagOp::Park { .. } | FlagOp::Wake { .. },
                        ..
                    }
                )
            });
            if !has_park {
                continue;
            }
            let slot = ancilla::slots(b);
            for i in &b.body {
                if let Instr::Flag {
                    op: FlagOp::Park { .. } | FlagOp::Wake { .. },
                    src,
                    ..
                } = i
                    && let Some(&s) = slot.get(src)
                    && s < parked.len()
                {
                    parked[s] = true;
                }
            }
        }
    }
    parked
}

fn span_savings(sp: &ParkSpan, price: &ParkPrice) -> u128 {
    let hold = u128::from(sp.steps) * u128::from(price.idle_step);
    hold.saturating_sub(u128::from(price.pair_cost(sp.zero)))
}

pub(super) fn cap_to_resident(
    m: &Module,
    price: &ParkPrice,
    per_block: &mut [Vec<ParkSpan>],
) -> usize {
    let n_vars = m.vars.len();
    if n_vars <= MAX_RESIDENT {
        return per_block.iter().map(Vec::len).sum();
    }
    let existing = existing_park_targets(m);
    let existing_count = existing.iter().filter(|&&p| p).count();
    let budget = MAX_RESIDENT.saturating_sub(existing_count);

    let mut savings = vec![0u128; n_vars];
    for chosen in per_block.iter() {
        for sp in chosen {
            savings[sp.slot] = savings[sp.slot].saturating_add(span_savings(sp, price));
        }
    }

    let mut new_candidates: Vec<(usize, u128)> = savings
        .iter()
        .enumerate()
        .filter(|&(slot, &sav)| sav > 0 && !existing[slot])
        .map(|(slot, &sav)| (slot, sav))
        .collect();
    new_candidates.sort_by_key(|&(slot, sav)| (Reverse(sav), slot));

    let mut allowed = vec![false; n_vars];
    if existing_count <= MAX_RESIDENT {
        for (slot, &had) in existing.iter().enumerate() {
            if had {
                allowed[slot] = true;
            }
        }
    }
    for &(slot, _) in new_candidates.iter().take(budget) {
        allowed[slot] = true;
    }

    let mut total = 0usize;
    for chosen in per_block.iter_mut() {
        chosen.retain(|sp| allowed[sp.slot]);
        total += chosen.len();
    }
    total
}
