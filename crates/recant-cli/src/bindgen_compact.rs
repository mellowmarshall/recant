//! Block-local SSA compaction and single-predecessor chain fusion for host bindgen.

use super::plan::{BlockPlan, ProcPlan, StepPlan, TailPlan};
use recant_mir::eval::eval;
use recant_mir::ir::{Expr, FlagOp, Instr, Value};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Compactor(BTreeMap<Value, Value>);

impl Compactor {
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    pub(super) fn val(&mut self, old: Value) -> Value {
        let next = Value(self.0.len() as u32);
        *self.0.entry(old).or_insert(next)
    }

    pub(super) fn expr(&mut self, e: &Expr) -> Expr {
        match e {
            Expr::Lit(v) => Expr::Lit(*v),
            Expr::Val(v) => Expr::Val(self.val(*v)),
            Expr::Bin(op, a, b) => Expr::Bin(*op, Box::new(self.expr(a)), Box::new(self.expr(b))),
            Expr::Not(a) => Expr::Not(Box::new(self.expr(a))),
            Expr::Shift(op, a, n) => Expr::Shift(*op, Box::new(self.expr(a)), *n),
            Expr::Wide(lane, args) => {
                Expr::Wide(*lane, Box::new(args.each_ref().map(|a| self.expr(a))))
            }
        }
    }

    pub(super) fn instr(&mut self, i: &Instr) -> Instr {
        match i {
            Instr::Update { op, dst, src, e } => Instr::Update {
                op: *op,
                dst: self.val(*dst),
                src: self.val(*src),
                e: self.expr(e),
            },
            Instr::Swap { dst, src } => Instr::Swap {
                dst: (self.val(dst.0), self.val(dst.1)),
                src: (self.val(src.0), self.val(src.1)),
            },
            Instr::Mem { op, dst, src, addr } => Instr::Mem {
                op: *op,
                dst: self.val(*dst),
                src: self.val(*src),
                addr: self.expr(addr),
            },
            Instr::Flag { op, dst, src } => Instr::Flag {
                op: *op,
                dst: self.val(*dst),
                src: self.val(*src),
            },
            Instr::Call { .. } => unreachable!("calls are planned as StepPlan::Call"),
        }
    }
}

pub(super) fn fuse_chains(entry: usize, slots: usize, mut blocks: Vec<BlockPlan>) -> ProcPlan {
    let m = blocks.len();
    let mut preds = vec![0usize; m];
    for b in &blocks {
        match b.tail {
            TailPlan::Return => {}
            TailPlan::Jump { pc, .. } => preds[pc] += 1,
            TailPlan::Fork {
                then_pc, else_pc, ..
            } => {
                preds[then_pc] += 1;
                preds[else_pc] += 1;
            }
        }
    }
    let has_unburn = |b: &BlockPlan| {
        b.steps.iter().any(|s| {
            matches!(
                s,
                StepPlan::Instr(Instr::Flag {
                    op: FlagOp::Unburn,
                    ..
                })
            )
        })
    };
    let head_always_fails = |b: &BlockPlan, edge: u32| {
        b.steps.iter().any(|s| {
            let StepPlan::HeadFork { cond, true_edge } = s else {
                return false;
            };
            eval(cond, &|_| None).is_some_and(|v| (v != 0) != (edge == *true_edge))
        })
    };
    let mut absorbed = vec![false; m];
    for a in 0..m {
        if absorbed[a] {
            continue;
        }
        let mut unburn = has_unburn(&blocks[a]);
        while !unburn {
            let TailPlan::Jump { edge, pc: b } = blocks[a].tail else {
                break;
            };
            if b == a
                || b == entry
                || absorbed[b]
                || preds[b] != 1
                || head_always_fails(&blocks[b], edge)
            {
                break;
            }
            absorbed[b] = true;
            let next_unburn = has_unburn(&blocks[b]);
            let next_steps = std::mem::take(&mut blocks[b].steps);
            let next_tail = std::mem::replace(&mut blocks[b].tail, TailPlan::Return);
            for s in next_steps {
                match s {
                    StepPlan::HeadFork { cond, true_edge } => {
                        if eval(&cond, &|_| None).is_some_and(|v| (v != 0) == (edge == true_edge)) {
                            continue;
                        }
                        blocks[a].steps.push(StepPlan::Assert {
                            cond,
                            expect_nonzero: edge == true_edge,
                        });
                    }
                    other => blocks[a].steps.push(other),
                }
            }
            blocks[a].tail = next_tail;
            unburn = next_unburn;
        }
    }
    let mut remap = vec![usize::MAX; m];
    let mut kept = Vec::with_capacity(m);
    for (i, b) in blocks.into_iter().enumerate() {
        if !absorbed[i] {
            remap[i] = kept.len();
            kept.push(b);
        }
    }
    for b in &mut kept {
        match &mut b.tail {
            TailPlan::Return => {}
            TailPlan::Jump { pc, .. } => *pc = remap[*pc],
            TailPlan::Fork {
                then_pc, else_pc, ..
            } => {
                *then_pc = remap[*then_pc];
                *else_pc = remap[*else_pc];
            }
        }
    }
    ProcPlan {
        entry: remap[entry],
        slots,
        blocks: kept,
    }
}
