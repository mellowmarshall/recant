use super::EXHAUSTIVE;
use super::rewrite::rewrite_block;
use crate::ancilla::{self, Ancilla, CallAncilla};
use crate::park_opt;
use recant_mir::cost::Events;
use recant_mir::ir::{Instr, Link, Module};
use recant_mir::target::{CalleeCost, TargetCostModel, instr_active_depth, instr_exec_cost};
use std::sync::Arc;

pub(super) enum Candidate {
    Update(Ancilla),
    Call(CallAncilla),
}

#[derive(Clone, Copy)]
pub(super) enum HoldMode<'a> {
    ModelDepth {
        n_vars: u64,
    },
    ParkSteps {
        step_hold: u64,
        callee_events: &'a [Events],
    },
}

struct Cut {
    cuts: Vec<Option<usize>>,
    burns: usize,
    delta: i128,
}

fn cut(
    rs: &[Candidate],
    pick: &[bool],
    body: &[Instr],
    model: &dyn TargetCostModel,
    callees: &[CalleeCost],
    hold_mode: HoldMode<'_>,
) -> Cut {
    let mut gone = vec![false; body.len()];
    let mut cuts: Vec<Option<usize>> = vec![None; rs.len()];
    let mut burns = 0usize;
    for (r, c) in rs.iter().enumerate().filter(|(r, _)| pick[*r]) {
        if let Candidate::Call(pair) = c {
            gone[pair.uncall] = true;
            cuts[r] = Some(0);
            burns += pair.slots.len();
        }
    }
    loop {
        let mut moved = false;
        for (r, c) in rs.iter().enumerate().filter(|(r, _)| pick[*r]) {
            let Candidate::Update(a) = c else { continue };
            let j = a.last_read(&gone);
            if cuts[r] != Some(j) {
                a.chain[j..].iter().for_each(|&p| gone[p] = true);
                if cuts[r].is_none() {
                    burns += 1;
                }
                cuts[r] = Some(j);
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    let slot_hold = match hold_mode {
        HoldMode::ModelDepth { n_vars } => n_vars.saturating_mul(model.hold_per_slot_step()),
        HoldMode::ParkSteps { step_hold, .. } => step_hold,
    };
    let freed: i128 = (0..body.len()).filter(|&p| gone[p]).fold(0i128, |acc, p| {
        let op_cost = i128::from(instr_exec_cost(&body[p], model, callees));
        let steps = match hold_mode {
            HoldMode::ModelDepth { .. } => instr_active_depth(&body[p], model, callees),
            HoldMode::ParkSteps { callee_events, .. } => {
                park_opt::instr_work_steps(&body[p], callee_events)
            }
        };
        let hold = i128::from(steps).saturating_mul(i128::from(slot_hold));
        acc.saturating_add(op_cost.saturating_add(hold))
    });
    let burn_steps = match hold_mode {
        HoldMode::ModelDepth { .. } => model.burn_depth(),
        HoldMode::ParkSteps { .. } => 1,
    };
    let burn_hold = i128::from(burn_steps).saturating_mul(i128::from(slot_hold));
    let burn_each = i128::from(model.burn_word_cost()).saturating_add(burn_hold);
    let burn_total = i128::try_from(burns)
        .unwrap_or(i128::MAX)
        .saturating_mul(burn_each);
    Cut {
        cuts,
        burns,
        delta: burn_total.saturating_sub(freed),
    }
}

fn better(a: Cut, b: Cut) -> Cut {
    if (b.delta, b.burns) < (a.delta, a.burns) {
        b
    } else {
        a
    }
}

fn choose(
    rs: &[Candidate],
    body: &[Instr],
    model: &dyn TargetCostModel,
    callees: &[CalleeCost],
    hold_mode: HoldMode<'_>,
) -> Cut {
    let n = rs.len();
    let of = |pick: &[bool]| cut(rs, pick, body, model, callees, hold_mode);
    let mut best = better(of(&vec![false; n]), of(&vec![true; n]));
    if n <= EXHAUSTIVE {
        for mask in 1u32..(1 << n) {
            let pick: Vec<bool> = (0..n).map(|r| mask >> r & 1 == 1).collect();
            best = better(best, of(&pick));
        }
        return best;
    }
    let mut pick = vec![false; n];
    let mut here = of(&pick);
    loop {
        let step = (0..n).filter(|&r| !pick[r]).map(|r| {
            let mut p = pick.clone();
            p[r] = true;
            (r, of(&p))
        });
        let Some((r, c)) = step.min_by_key(|(_, c)| (c.delta, c.burns)) else {
            break;
        };
        if (c.delta, c.burns) >= (here.delta, here.burns) {
            break;
        }
        pick[r] = true;
        here = c;
    }
    better(best, here)
}

pub(super) fn pebbled(
    m: &Module,
    zero: &[u32],
    model: &dyn TargetCostModel,
    callees: &[CalleeCost],
    all: bool,
    hold_mode: HoldMode<'_>,
) -> (Module, usize, usize) {
    let sums = ancilla::summarize(m);
    let mut out = m.clone();
    let (mut found, mut burns) = (0, 0);
    for b in &mut out.main.blocks {
        let entry = matches!(b.head, Link::Ends(_));
        let (us, cs) = ancilla::regions_in(b, entry, zero, &sums);
        let rs: Vec<Candidate> = us
            .into_iter()
            .map(Candidate::Update)
            .chain(cs.into_iter().map(Candidate::Call))
            .collect();
        if rs.is_empty() {
            continue;
        }
        found += rs.len();
        let c = match all {
            true => cut(
                &rs,
                &vec![true; rs.len()],
                &b.body,
                model,
                callees,
                hold_mode,
            ),
            false => choose(&rs, &b.body, model, callees, hold_mode),
        };
        if c.burns > 0 {
            burns += c.burns;
            let (body, tail) = rewrite_block(&rs, &c.cuts, b);
            let blk = Arc::make_mut(b);
            blk.body = body;
            blk.tail = tail;
        }
    }
    (out, found, burns)
}
