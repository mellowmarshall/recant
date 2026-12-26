#![doc = "Static adiabatic branch costs and opt-in constant-load predication."]

use crate::emit::rename_expr;
use crate::park_safe::barrier;
use crate::pipeline_flags::tracks_charge;
use crate::target_score::Weights;
use recant_mir::ir::{
    BinOp, Block, Expr, Fork, Instr, Link, Module, Proc, Region, UpdateOp, Value, Values,
};
use recant_mir::target::Adiabatic2LalCostModel;
use recant_mir::wf;
use std::collections::HashMap;
use std::sync::Arc;

/// Analytical load proxy in adiabatic extraction units. It measures the
/// difference between paths, not data-dependent transitions within a cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BranchLoad {
    /// Prices of the true and false paths in that order.
    pub paths: [f64; 2],
    /// Absolute load difference divided by the sum, zero for two empty paths.
    pub modulation_depth: f64,
    /// Peak plus the unmatched load.
    pub penalized_cost: f64,
}

impl BranchLoad {
    fn new(a: f64, b: f64) -> Self {
        let delta = (a - b).abs();
        Self {
            paths: [a, b],
            modulation_depth: if a + b == 0.0 { 0.0 } else { delta / (a + b) },
            penalized_cost: a.max(b) + delta,
        }
    }

    /// Prefer lower modulation, then less peak and unmatched work.
    pub fn improves(&self, prior: &Self) -> bool {
        (self.modulation_depth, self.penalized_cost)
            < (prior.modulation_depth, prior.penalized_cost)
    }
}

/// Price two straight-line regions using the same operation weights as
/// target extraction. Calls, memory, flags and partial operands are barriers.
pub fn score_branch(yes: &[Instr], no: &[Instr]) -> Option<BranchLoad> {
    if yes.iter().chain(no).any(barrier) {
        return None;
    }
    let model = Adiabatic2LalCostModel::default();
    let w = Weights::new(&model);
    Some(BranchLoad::new(w.code(yes) as f64, w.code(no) as f64))
}

/// Result for one removed conditional.
#[derive(Clone, Debug, PartialEq)]
pub struct Predication {
    /// Procedure containing the conditional.
    pub procedure: String,
    /// Original block index of the fork.
    pub block: usize,
    /// Separate paths before predication.
    pub before: BranchLoad,
    /// One shared update, including the requested fractional overhead.
    pub after: BranchLoad,
}

struct Update {
    slot: usize,
    op: UpdateOp,
    dst: Value,
    operand: Expr,
}

fn translate(e: &Expr, from: &Values, to: &Values) -> Expr {
    let map: HashMap<_, _> = from.iter().zip(to.iter()).collect();
    let mut result = e.clone();
    rename_expr(&map, &mut result);
    result
}

fn arm(b: &Block, entry: &Fork, exit: &Fork, side: usize) -> Option<Option<Update>> {
    let (Link::Jump(start, ins), Link::Jump(end, outs)) = (&b.head, &b.tail) else {
        return None;
    };
    if *start != entry.labels[side] || *end != exit.labels[side] {
        return None;
    }
    match b.body.as_slice() {
        [] if ins == outs => Some(None),
        [Instr::Update { op, src, dst, e }] if !e.can_assert() => {
            let slot = ins.position(*src)?;
            let unchanged = ins
                .iter()
                .enumerate()
                .map(|(i, v)| if i == slot { *dst } else { v });
            if !unchanged.eq(outs.iter())
                || !matches!(op, UpdateOp::Xor | UpdateOp::Add | UpdateOp::Sub)
            {
                return None;
            }
            Some(Some(Update {
                slot,
                op: *op,
                dst: *dst,
                operand: translate(e, ins, &entry.values),
            }))
        }
        _ => None,
    }
}

fn bin(op: BinOp, a: Expr, b: Expr) -> Expr {
    Expr::Bin(op, Box::new(a), Box::new(b))
}

/// Logical NOT yields one for zero and zero for every nonzero word.
/// Subtracting one gives the all-ones mask exactly on the true path.
fn select(cond: &Expr, yes: Expr, no: Expr) -> Expr {
    if yes == no {
        return yes;
    }
    let is_zero = Expr::Not(Box::new(cond.clone()));
    if yes == Expr::Lit(0) {
        return bin(BinOp::And, bin(BinOp::Sub, Expr::Lit(0), is_zero), no);
    }
    let mask = bin(BinOp::Sub, is_zero, Expr::Lit(1));
    if no == Expr::Lit(0) {
        return bin(BinOp::And, mask, yes);
    }
    let delta = bin(BinOp::Xor, yes, no.clone());
    bin(BinOp::Xor, no, bin(BinOp::And, mask, delta))
}

fn candidate(blocks: &[Arc<Block>], overhead: f64) -> Option<(Instr, BranchLoad, BranchLoad)> {
    let [entry, yes, no, exit, ..] = blocks else {
        return None;
    };
    let (Link::Fork(f), Link::Fork(join)) = (&entry.tail, &exit.head) else {
        return None;
    };
    if f.region != Region::If
        || join.region != Region::If
        || f.cond.can_assert()
        || translate(&join.cond, &join.values, &f.values) != f.cond
    {
        return None;
    }
    let before = score_branch(&yes.body, &no.body)?;
    let a = arm(yes, f, join, 0)?;
    let b = arm(no, f, join, 1)?;
    let update = a.as_ref().or(b.as_ref())?;
    if let (Some(a), Some(b)) = (&a, &b)
        && (a.slot != b.slot || a.op != b.op)
    {
        return None;
    }
    let src = f.values.at(update.slot);
    if f.cond.reads(src) {
        return None;
    }
    let operand = |v: &Option<Update>| v.as_ref().map_or(Expr::Lit(0), |u| u.operand.clone());
    let e = select(&f.cond, operand(&a), operand(&b));
    let instr = Instr::Update {
        op: update.op,
        src,
        dst: update.dst,
        e,
    };
    let code = std::slice::from_ref(&instr);
    let load = score_branch(code, code)?.paths[0] * (1.0 + overhead);
    let after = BranchLoad::new(load, load);
    after.improves(&before).then_some((instr, before, after))
}

fn rewrite(proc: &mut Proc, overhead: f64, log: &mut Vec<Predication>) {
    let mut i = 0;
    let mut kept = Vec::with_capacity(proc.blocks.len());
    while i < proc.blocks.len() {
        if let Some((instr, before, after)) = candidate(&proc.blocks[i..], overhead) {
            let entry = Arc::make_mut(&mut proc.blocks[i]);
            let Link::Fork(f) = &entry.tail else {
                unreachable!()
            };
            let Instr::Update { src, dst, .. } = instr else {
                unreachable!()
            };
            let label = f.labels[0];
            let mut values = f.values.clone();
            values.rename(|v| if v == src { dst } else { v });
            entry.body.push(instr);
            entry.tail = Link::Jump(label, values);
            let exit = Arc::make_mut(&mut proc.blocks[i + 3]);
            exit.head = Link::Jump(label, exit.head.values().clone());
            log.push(Predication {
                procedure: proc.name.clone(),
                block: i,
                before,
                after,
            });
            kept.push(proc.blocks[i].clone());
            i += 3;
        } else {
            kept.push(proc.blocks[i].clone());
            i += 1;
        }
    }
    proc.blocks = kept;
}

/// Replace simple diamonds with one unconditional masked update. Both guards
/// must agree on unchanged slots in both directions. Charge state, borrows,
/// I/O and memory exclude a module, so evaluating both operands cannot touch
/// parked data. The overhead is a fraction in [0, 1] from the target spec.
/// The modulation-first objective may increase total datapath work.
pub fn predicate_branches(
    m: &Module,
    overhead: f64,
) -> Result<(Module, Vec<Predication>), &'static str> {
    if !(0.0..=1.0).contains(&overhead) {
        return Err("invalid predication overhead");
    }
    wf::check(m).map_err(|_| "invalid input module")?;
    let mut out = m.clone();
    let mut log = Vec::new();
    if tracks_charge(m) || !m.main.borrowed.is_empty() || m.uses_memory() {
        return Ok((out, log));
    }
    for p in out.procs.iter_mut().chain([&mut out.main]) {
        rewrite(p, overhead, &mut log);
    }
    wf::check(&out).map_err(|_| "invalid predicated module")?;
    Ok((out, log))
}
