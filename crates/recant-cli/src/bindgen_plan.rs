//! Compact per-procedure emission plan shared by all host bindgen targets.
//!
//! Resolves pure forwarding jump blocks, folds closed tail-fork conditions
//! and dead closed-join fork arms into inline assertions, prunes unreachable
//! blocks, tracks which values already live in `w`/`g` across calls, and
//! compacts block-local SSA value ids to dense `0..slots` indices.

use super::compact::{Compactor, fuse_chains};
use super::{Transfer, target};
use recant_mir::eval::eval;
use recant_mir::ir::{Block, Expr, Instr, Label, Link, Proc, Value};
use std::collections::{HashMap, HashSet, VecDeque};

pub(super) struct ProcPlan {
    pub(super) entry: usize,
    pub(super) slots: usize,
    pub(super) blocks: Vec<BlockPlan>,
}

pub(super) struct BlockPlan {
    pub(super) steps: Vec<StepPlan>,
    pub(super) tail: TailPlan,
}

pub(super) enum StepPlan {
    Loads(Vec<Transfer>),
    HeadFork {
        cond: Expr,
        true_edge: u32,
    },
    Assert {
        cond: Expr,
        expect_nonzero: bool,
    },
    Instr(Instr),
    Call {
        pre_stores: Vec<Transfer>,
        target: usize,
        post_loads: Vec<Transfer>,
    },
    Stores(Vec<Transfer>),
}

pub(super) enum TailPlan {
    Return,
    Jump {
        edge: u32,
        pc: usize,
    },
    Fork {
        cond: Expr,
        then_edge: u32,
        then_pc: usize,
        else_edge: u32,
        else_pc: usize,
    },
}

impl ProcPlan {
    pub(super) fn of(p: &Proc) -> Self {
        let n = p.blocks.len();
        let mut landing: HashMap<Label, usize> = HashMap::with_capacity(n);
        for (b, block) in p.blocks.iter().enumerate() {
            for &l in block.head.labels() {
                landing.insert(l, b);
            }
        }
        let entry_orig = p
            .blocks
            .iter()
            .position(|b| matches!(b.head, Link::Ends(_)))
            .expect("checked entry");
        let is_forwarder: Vec<bool> = p
            .blocks
            .iter()
            .map(|b| {
                matches!(b.head, Link::Jump(_, _))
                    && b.body.is_empty()
                    && matches!(b.tail, Link::Jump(_, _))
                    && b.head.values() == b.tail.values()
            })
            .collect();
        let resolve = |label: Label| -> (u32, usize) {
            let mut cur_l = label;
            let mut cur_b = landing[&label];
            for _ in 0..n {
                if is_forwarder[cur_b]
                    && let Link::Jump(next_l, _) = p.blocks[cur_b].tail
                {
                    cur_l = next_l;
                    cur_b = landing[&next_l];
                } else {
                    break;
                }
            }
            (cur_l.0, cur_b)
        };
        let mut seen = vec![false; n];
        let mut queue = VecDeque::new();
        seen[entry_orig] = true;
        queue.push_back(entry_orig);
        while let Some(b) = queue.pop_front() {
            let mut visit = |dst: usize| {
                if !seen[dst] {
                    seen[dst] = true;
                    queue.push_back(dst);
                }
            };
            match classify_tail(p, &p.blocks[b].tail, &resolve) {
                RawTail::Return => {}
                RawTail::Jump { dst, .. } | RawTail::AssertJump { dst, .. } => visit(dst),
                RawTail::Fork {
                    then_dst, else_dst, ..
                } => {
                    visit(then_dst);
                    visit(else_dst);
                }
            }
        }
        let mut orig_to_pc = vec![usize::MAX; n];
        let mut reachable = Vec::new();
        for (orig, &ok) in seen.iter().enumerate() {
            if ok {
                orig_to_pc[orig] = reachable.len();
                reachable.push(orig);
            }
        }
        let mut slots = 1usize;
        let mut blocks = Vec::with_capacity(reachable.len());
        for orig in reachable {
            let (plan, used_slots) = plan_block(p, &p.blocks[orig], &resolve, &orig_to_pc);
            slots = slots.max(used_slots);
            blocks.push(plan);
        }
        fuse_chains(orig_to_pc[entry_orig], slots, blocks)
    }
}

enum RawTail {
    Return,
    Jump {
        edge: u32,
        dst: usize,
    },
    AssertJump {
        cond: Expr,
        expect_nonzero: bool,
        edge: u32,
        dst: usize,
    },
    Fork {
        cond: Expr,
        then_edge: u32,
        then_dst: usize,
        else_edge: u32,
        else_dst: usize,
    },
}

fn closed_head_accepts(block: &Block, edge: u32) -> Option<bool> {
    let Link::Fork(f) = &block.head else {
        return None;
    };
    let v = eval(&f.cond, &|_| None)?;
    Some((v != 0) == (edge == f.labels[0].0))
}

fn classify_tail(p: &Proc, tail: &Link, resolve: &impl Fn(Label) -> (u32, usize)) -> RawTail {
    match tail {
        Link::Ends(_) => RawTail::Return,
        Link::Jump(l, _) => {
            let (edge, dst) = resolve(*l);
            RawTail::Jump { edge, dst }
        }
        Link::Fork(f) => match eval(&f.cond, &|_| None) {
            Some(v) => {
                let (edge, dst) = resolve(f.labels[usize::from(v == 0)]);
                RawTail::Jump { edge, dst }
            }
            None => {
                let (then_edge, then_dst) = resolve(f.labels[0]);
                let (else_edge, else_dst) = resolve(f.labels[1]);
                let then_dead = closed_head_accepts(&p.blocks[then_dst], then_edge) == Some(false);
                let else_dead = closed_head_accepts(&p.blocks[else_dst], else_edge) == Some(false);
                if else_dead && !then_dead {
                    RawTail::AssertJump {
                        cond: f.cond.clone(),
                        expect_nonzero: true,
                        edge: then_edge,
                        dst: then_dst,
                    }
                } else if then_dead && !else_dead {
                    RawTail::AssertJump {
                        cond: f.cond.clone(),
                        expect_nonzero: false,
                        edge: else_edge,
                        dst: else_dst,
                    }
                } else {
                    RawTail::Fork {
                        cond: f.cond.clone(),
                        then_edge,
                        then_dst,
                        else_edge,
                        else_dst,
                    }
                }
            }
        },
    }
}

fn plan_block(
    p: &Proc,
    block: &Block,
    resolve: &impl Fn(Label) -> (u32, usize),
    orig_to_pc: &[usize],
) -> (BlockPlan, usize) {
    let raw_tail = classify_tail(p, &block.tail, resolve);
    let head = block.head.values();
    let tail = block.tail.values();
    let mut in_w: Vec<Option<Value>> = head.iter().map(Some).collect();
    let mut call_pre: Vec<Vec<Transfer>> = Vec::new();
    for ins in &block.body {
        if let Instr::Call { args, results, .. } = ins {
            let pre: Vec<Transfer> = args
                .iter()
                .enumerate()
                .filter(|&(i, v)| in_w.get(i).copied().flatten() != Some(v))
                .collect();
            call_pre.push(pre);
            in_w = results.iter().map(Some).collect();
        }
    }
    let exit_stores: Vec<Transfer> = tail
        .iter()
        .enumerate()
        .filter(|&(i, v)| in_w.get(i).copied().flatten() != Some(v))
        .collect();
    let mut used_in_v: HashSet<Value> = HashSet::new();
    if let Link::Fork(f) = &block.head {
        f.cond.each_value(&mut |v| {
            used_in_v.insert(v);
        });
    }
    for ins in &block.body {
        match ins {
            Instr::Update { src, e, .. } => {
                used_in_v.insert(*src);
                e.each_value(&mut |v| {
                    used_in_v.insert(v);
                });
            }
            Instr::Swap { src, .. } => {
                used_in_v.insert(src.0);
                used_in_v.insert(src.1);
            }
            Instr::Mem { src, addr, .. } => {
                used_in_v.insert(*src);
                addr.each_value(&mut |v| {
                    used_in_v.insert(v);
                });
            }
            Instr::Flag { src, .. } => {
                used_in_v.insert(*src);
            }
            Instr::Call { .. } => {}
        }
    }
    for pre in &call_pre {
        for &(_, v) in pre {
            used_in_v.insert(v);
        }
    }
    for &(_, v) in &exit_stores {
        used_in_v.insert(v);
    }
    if let RawTail::Fork { cond, .. } | RawTail::AssertJump { cond, .. } = &raw_tail {
        cond.each_value(&mut |v| {
            used_in_v.insert(v);
        });
    }
    let mut comp = Compactor::default();
    let loads: Vec<Transfer> = head
        .iter()
        .enumerate()
        .filter(|&(_, v)| used_in_v.contains(&v))
        .map(|(i, v)| (i, comp.val(v)))
        .collect();
    let mut steps = Vec::with_capacity(block.body.len() + 3);
    if !loads.is_empty() {
        steps.push(StepPlan::Loads(loads));
    }
    if let Link::Fork(f) = &block.head {
        steps.push(StepPlan::HeadFork {
            cond: comp.expr(&f.cond),
            true_edge: f.labels[0].0,
        });
    }
    let mut call_idx = 0usize;
    for ins in &block.body {
        match ins {
            Instr::Call {
                dir, proc, results, ..
            } => {
                let pre_stores: Vec<Transfer> = call_pre[call_idx]
                    .iter()
                    .map(|&(i, v)| (i, comp.val(v)))
                    .collect();
                call_idx += 1;
                let post_loads: Vec<Transfer> = results
                    .iter()
                    .enumerate()
                    .filter(|&(_, v)| used_in_v.contains(&v))
                    .map(|(i, v)| (i, comp.val(v)))
                    .collect();
                steps.push(StepPlan::Call {
                    pre_stores,
                    target: target(*proc, *dir),
                    post_loads,
                });
            }
            other => steps.push(StepPlan::Instr(comp.instr(other))),
        }
    }
    let stores: Vec<Transfer> = exit_stores
        .into_iter()
        .map(|(i, v)| (i, comp.val(v)))
        .collect();
    if !stores.is_empty() {
        steps.push(StepPlan::Stores(stores));
    }
    let tail = match raw_tail {
        RawTail::Return => TailPlan::Return,
        RawTail::Jump { edge, dst } => TailPlan::Jump {
            edge,
            pc: orig_to_pc[dst],
        },
        RawTail::AssertJump {
            cond,
            expect_nonzero,
            edge,
            dst,
        } => {
            steps.push(StepPlan::Assert {
                cond: comp.expr(&cond),
                expect_nonzero,
            });
            TailPlan::Jump {
                edge,
                pc: orig_to_pc[dst],
            }
        }
        RawTail::Fork {
            cond,
            then_edge,
            then_dst,
            else_edge,
            else_dst,
        } => TailPlan::Fork {
            cond: comp.expr(&cond),
            then_edge,
            then_pc: orig_to_pc[then_dst],
            else_edge,
            else_pc: orig_to_pc[else_dst],
        },
    };
    (BlockPlan { steps, tail }, comp.len().max(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use recant_mir::ir::{Dir, Fork, Region, UpdateOp};
    use std::sync::Arc;

    #[test]
    fn call_block_skips_unchanged_slot_transfers() {
        let p = Proc {
            name: "main".into(),
            borrowed: vec![],
            blocks: vec![Arc::new(Block {
                head: Link::Ends(vec![Value(10), Value(20), Value(30)].into()),
                body: vec![
                    Instr::Update {
                        op: UpdateOp::Add,
                        dst: Value(40),
                        src: Value(20),
                        e: Expr::Lit(1),
                    },
                    Instr::Call {
                        dir: Dir::Forward,
                        proc: 0,
                        args: vec![Value(10), Value(40), Value(30)].into(),
                        results: vec![Value(50), Value(60), Value(70)].into(),
                    },
                ],
                tail: Link::Ends(vec![Value(50), Value(60), Value(70)].into()),
            })],
        };
        let plan = ProcPlan::of(&p);
        assert_eq!(plan.blocks.len(), 1);
        assert_eq!(plan.slots, 2);
        let b = &plan.blocks[0];
        // Only slot 1 is loaded before the call and stored into w[1]; slots 0 and 2 stay in w.
        assert!(matches!(&b.steps[0], StepPlan::Loads(ls) if ls.len() == 1 && ls[0].0 == 1));
        assert!(matches!(
            &b.steps[2],
            StepPlan::Call { pre_stores, post_loads, .. }
                if pre_stores.len() == 1 && pre_stores[0].0 == 1 && post_loads.is_empty()
        ));
        assert_eq!(b.steps.len(), 3);
    }

    #[test]
    fn forwarders_and_closed_forks_prune_and_fuse() {
        let vs = vec![Value(0)];
        let p = Proc {
            name: "main".into(),
            borrowed: vec![],
            blocks: vec![
                Arc::new(Block {
                    head: Link::Ends(vs.clone().into()),
                    body: vec![],
                    tail: Link::Fork(Fork {
                        region: Region::If,
                        cond: Expr::Lit(1),
                        labels: [Label(1), Label(2)],
                        values: vs.clone().into(),
                    }),
                }),
                Arc::new(Block {
                    head: Link::Jump(Label(1), vs.clone().into()),
                    body: vec![],
                    tail: Link::Jump(Label(3), vs.clone().into()),
                }),
                Arc::new(Block {
                    head: Link::Jump(Label(2), vs.clone().into()),
                    body: vec![],
                    tail: Link::Jump(Label(4), vs.clone().into()),
                }),
                Arc::new(Block {
                    head: Link::Fork(Fork {
                        region: Region::If,
                        cond: Expr::Val(Value(10)),
                        labels: [Label(3), Label(4)],
                        values: vec![Value(10)].into(),
                    }),
                    body: vec![],
                    tail: Link::Ends(vec![Value(10)].into()),
                }),
            ],
        };
        let plan = ProcPlan::of(&p);
        // Closed fork + 2 empty forwarders + single-predecessor join collapse into 1 block.
        assert_eq!(plan.blocks.len(), 1);
        assert_eq!(plan.entry, 0);
        assert!(matches!(plan.blocks[0].tail, TailPlan::Return));
        assert!(plan.blocks[0].steps.iter().any(|s| matches!(
            s,
            StepPlan::Assert {
                expect_nonzero: true,
                ..
            }
        )));
    }

    #[test]
    fn dead_closed_join_arm_folds_to_assert_and_fuses() {
        let vs = vec![Value(0)];
        let p = Proc {
            name: "main".into(),
            borrowed: vec![],
            blocks: vec![
                Arc::new(Block {
                    head: Link::Ends(vs.clone().into()),
                    body: vec![],
                    tail: Link::Fork(Fork {
                        region: Region::If,
                        cond: Expr::Val(Value(0)),
                        labels: [Label(1), Label(2)],
                        values: vs.clone().into(),
                    }),
                }),
                Arc::new(Block {
                    head: Link::Fork(Fork {
                        region: Region::If,
                        cond: Expr::Lit(1),
                        labels: [Label(1), Label(2)],
                        values: vec![Value(10)].into(),
                    }),
                    body: vec![],
                    tail: Link::Ends(vec![Value(10)].into()),
                }),
            ],
        };
        let plan = ProcPlan::of(&p);
        assert_eq!(plan.blocks.len(), 1);
        assert!(matches!(plan.blocks[0].tail, TailPlan::Return));
        // Only the live dynamic condition remains as an Assert; the tautological Lit(1) join is elided.
        let asserts: Vec<_> = plan.blocks[0]
            .steps
            .iter()
            .filter(|s| matches!(s, StepPlan::Assert { .. }))
            .collect();
        assert_eq!(asserts.len(), 1);
        assert!(matches!(
            asserts[0],
            StepPlan::Assert {
                cond: Expr::Val(Value(0)),
                expect_nonzero: true,
            }
        ));
    }
}
