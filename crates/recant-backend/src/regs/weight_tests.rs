use super::*;
use crate::regs::{Layout, SpillModel};
use crate::size::Sizes;
use recant_mir::ir::{Dir, Fork, Label, Proc, Region, UpdateOp};
use recant_mir::wf;
use std::sync::Arc;

fn build_module(nvars: usize, ops: &[(usize, UpdateOp, Option<u32>, usize)]) -> Module {
    let head_vals: Vec<Value> = (0..nvars as u32).map(Value).collect();
    let mut live = head_vals.clone();
    let mut body = Vec::with_capacity(ops.len());
    for (next, &(var, op, lit, rhs_var)) in (nvars as u32..).zip(ops.iter()) {
        let dst = Value(next);
        let e = match lit {
            Some(k) => Expr::Lit(k),
            None => Expr::Val(live[rhs_var]),
        };
        body.push(Instr::Update {
            op,
            dst,
            src: live[var],
            e,
        });
        live[var] = dst;
    }
    let block = Arc::new(Block {
        head: Link::Ends(head_vals.into()),
        body,
        tail: Link::Ends(live.into()),
    });
    Module {
        vars: (0..nvars).map(|i| format!("v{i}")).collect(),
        procs: Vec::new(),
        main: Proc {
            borrowed: Vec::new(),
            name: "main".into(),
            blocks: vec![block],
        },
    }
}

const ZERO_COST_OPS: [(usize, UpdateOp, Option<u32>, usize); 7] = [
    (0, UpdateOp::Xor, Some(0), 0),
    (0, UpdateOp::Add, Some(0), 0),
    (0, UpdateOp::Sub, Some(0), 0),
    (0, UpdateOp::Rotl, Some(0), 0),
    (0, UpdateOp::Rotr, Some(0), 0),
    (0, UpdateOp::Rotl, Some(32), 0),
    (0, UpdateOp::Rotr, Some(64), 0),
];

#[test]
fn zero_cost_updates_charge_zero_and_preserve_ssa_tracking_short_block() {
    for zero in ZERO_COST_OPS {
        let alone = build_module(3, &[zero]);
        assert_eq!(weights(&alone), vec![0, 0, 0]);
        let followed = build_module(3, &[zero, (0, UpdateOp::Xor, None, 1)]);
        assert_eq!(weights(&followed), vec![1, 1, 0]);
    }
}

#[test]
fn zero_cost_updates_charge_zero_and_preserve_ssa_tracking_long_block() {
    let alone = build_module(3, &ZERO_COST_OPS);
    assert_eq!(weights(&alone), vec![0, 0, 0]);
    let mut ops = ZERO_COST_OPS.to_vec();
    ops.push((0, UpdateOp::Xor, None, 1));
    let followed = build_module(3, &ops);
    assert_eq!(weights(&followed), vec![1, 1, 0]);
}

#[test]
fn nonzero_updates_charge_weight_on_short_and_long_paths() {
    let nonzero = [
        (0, UpdateOp::Xor, Some(1), 0),
        (0, UpdateOp::Add, Some(1), 0),
        (0, UpdateOp::Rotl, Some(1), 0),
        (0, UpdateOp::Rotl, Some(33), 0),
        (0, UpdateOp::Xor, None, 1),
    ];
    for op in nonzero {
        let m = build_module(3, &[op]);
        let want = if op.2.is_some() {
            vec![1, 0, 0]
        } else {
            vec![1, 1, 0]
        };
        assert_eq!(weights(&m), want);
    }
    let long = build_module(3, &nonzero);
    assert_eq!(weights(&long), vec![5, 1, 0]);
}

#[test]
fn spill_model_and_sizes_recount_match_across_zero_cost_update_and_residency_flip() {
    let nvars = 34;
    let mut base_ops = Vec::new();
    for v in 0..20 {
        for _ in 0..3 {
            base_ops.push((v, UpdateOp::Xor, Some(1), 0));
        }
    }
    for _ in 0..2 {
        base_ops.push((20, UpdateOp::Xor, Some(1), 0));
        base_ops.push((21, UpdateOp::Xor, Some(1), 0));
    }
    base_ops.push((20, UpdateOp::Xor, Some(1), 0));

    let mut with_nops_ops = base_ops.clone();
    for _ in 0..4 {
        with_nops_ops.push((21, UpdateOp::Xor, Some(0), 0));
        with_nops_ops.push((21, UpdateOp::Rotl, Some(32), 0));
    }

    let mut flipped_ops = Vec::new();
    for v in 0..20 {
        for _ in 0..3 {
            flipped_ops.push((v, UpdateOp::Xor, Some(1), 0));
        }
    }
    for _ in 0..2 {
        flipped_ops.push((20, UpdateOp::Xor, Some(1), 0));
        flipped_ops.push((21, UpdateOp::Xor, Some(1), 0));
    }
    flipped_ops.push((20, UpdateOp::Xor, Some(0), 0));
    flipped_ops.push((21, UpdateOp::Xor, Some(1), 0));

    let m_base = build_module(nvars, &base_ops);
    let m_nops = build_module(nvars, &with_nops_ops);
    let m_flip = build_module(nvars, &flipped_ops);
    let c_base = wf::check(&m_base).expect("base checks");
    let c_nops = wf::check(&m_nops).expect("nops checks");
    let c_flip = wf::check(&m_flip).expect("flip checks");

    assert_eq!(weights(&m_base), weights(&m_nops));
    assert!(weights(&m_base)[20] > weights(&m_base)[21]);
    assert!(weights(&m_flip)[21] > weights(&m_flip)[20]);

    let min_res = Layout::min_resident_for(nvars, 0);
    let l_base = Layout::spilled_for(&m_base, 0).expect("base layout");
    let l_nops = Layout::spilled_for(&m_nops, 0).expect("nops layout");
    let l_flip = Layout::spilled_for(&m_flip, 0).expect("flip layout");
    assert_eq!(l_base, l_nops);
    assert_ne!(l_base, l_flip);

    let sm_base = SpillModel::of(&m_base).expect("sm base");
    let sm_nops = SpillModel::of(&m_nops).expect("sm nops");
    assert_eq!(sm_base.layout(0, min_res).unwrap(), l_base);
    assert_eq!(sm_nops.layout(0, min_res).unwrap(), l_nops);
    let (u_nops, sm_after_nops) = sm_base.update(&m_nops, None, 0).expect("update nops");
    assert_eq!(u_nops, l_nops);
    let (u_flip, _) = sm_after_nops.update(&m_flip, None, 0).expect("update flip");
    assert_eq!(u_flip, l_flip);

    let s_base = Sizes::of(&c_base).expect("sizes base");
    let s_nops = Sizes::of(&c_nops).expect("sizes nops");
    let s_flip = Sizes::of(&c_flip).expect("sizes flip");
    assert_eq!(s_base.len(), s_nops.len());
    assert_eq!(s_base.recount(&c_nops, None).unwrap().len(), s_nops.len());
    assert_eq!(s_nops.recount(&c_flip, None).unwrap().len(), s_flip.len());
}

fn single_block_proc(name: &str, nvars: usize, instrs: Vec<Instr>) -> Proc {
    let head_vals: Vec<Value> = (0..nvars as u32).map(Value).collect();
    let mut live = head_vals.clone();
    for instr in &instrs {
        match instr {
            Instr::Update { dst, src, .. }
            | Instr::Mem { dst, src, .. }
            | Instr::Flag { dst, src, .. } => {
                if let Some(slot) = live.iter_mut().find(|v| **v == *src) {
                    *slot = *dst;
                }
            }
            Instr::Swap { dst, src } => {
                let p0 = live.iter().position(|v| *v == src.0);
                let p1 = live.iter().position(|v| *v == src.1);
                if let Some(i) = p0 {
                    live[i] = dst.0;
                }
                if let Some(i) = p1 {
                    live[i] = dst.1;
                }
            }
            Instr::Call { results, .. } => {
                live = results.to_vec();
            }
        }
    }
    Proc {
        borrowed: Vec::new(),
        name: name.into(),
        blocks: vec![Arc::new(Block {
            head: Link::Ends(head_vals.into()),
            body: instrs,
            tail: Link::Ends(live.into()),
        })],
    }
}

fn stops_module(nvars: usize, main_ops: &[(usize, UpdateOp, u32)], nop_body: bool) -> Module {
    let p_burn = single_block_proc(
        "burn_v",
        nvars,
        vec![Instr::Flag {
            op: FlagOp::Burn,
            dst: Value(nvars as u32),
            src: Value(33),
        }],
    );
    let nop_instrs = if nop_body {
        vec![Instr::Update {
            op: UpdateOp::Xor,
            dst: Value(nvars as u32),
            src: Value(20),
            e: Expr::Lit(0),
        }]
    } else {
        Vec::new()
    };
    let p_nop = single_block_proc("nop_v", nvars, nop_instrs);

    let head_vals: Vec<Value> = (0..nvars as u32).map(Value).collect();
    let mut live = head_vals.clone();
    let mut next = nvars as u32;
    let mut body = Vec::new();
    for proc_idx in [0usize, 1usize] {
        let results: Vec<Value> = (next..next + nvars as u32).map(Value).collect();
        next += nvars as u32;
        body.push(Instr::Call {
            dir: Dir::Forward,
            proc: proc_idx,
            args: live.clone().into(),
            results: results.clone().into(),
        });
        live = results;
    }
    for &(var, op, k) in main_ops {
        let dst = Value(next);
        next += 1;
        body.push(Instr::Update {
            op,
            dst,
            src: live[var],
            e: Expr::Lit(k),
        });
        live[var] = dst;
    }
    Module {
        vars: (0..nvars).map(|i| format!("v{i}")).collect(),
        procs: vec![p_burn, p_nop],
        main: Proc {
            borrowed: Vec::new(),
            name: "main".into(),
            blocks: vec![Arc::new(Block {
                head: Link::Ends(head_vals.into()),
                body,
                tail: Link::Ends(live.into()),
            })],
        },
    }
}

#[test]
fn stops_recount_reemits_unchanged_zero_cost_proc_on_residency_flip() {
    let nvars = 34;
    let mut before_ops = Vec::new();
    for v in 0..20 {
        for _ in 0..3 {
            before_ops.push((v, UpdateOp::Xor, 1));
        }
    }
    for _ in 0..2 {
        before_ops.push((20, UpdateOp::Xor, 1));
        before_ops.push((21, UpdateOp::Xor, 1));
    }
    before_ops.push((20, UpdateOp::Xor, 1));

    let mut after_ops = Vec::new();
    for v in 0..20 {
        for _ in 0..3 {
            after_ops.push((v, UpdateOp::Xor, 1));
        }
    }
    for _ in 0..2 {
        after_ops.push((20, UpdateOp::Xor, 1));
        after_ops.push((21, UpdateOp::Xor, 1));
    }
    after_ops.push((20, UpdateOp::Xor, 0));
    after_ops.push((21, UpdateOp::Xor, 1));

    let m_before = stops_module(nvars, &before_ops, true);
    let m_before_empty = stops_module(nvars, &before_ops, false);
    let m_after = stops_module(nvars, &after_ops, true);
    let m_after_empty = stops_module(nvars, &after_ops, false);

    let c_before = wf::check(&m_before).expect("before checks");
    let c_before_empty = wf::check(&m_before_empty).expect("before empty checks");
    let c_after = wf::check(&m_after).expect("after checks");
    let c_after_empty = wf::check(&m_after_empty).expect("after empty checks");

    let s_before = Sizes::of(&c_before).expect("sizes before");
    let s_before_empty = Sizes::of(&c_before_empty).expect("sizes before empty");
    let s_after = Sizes::of(&c_after).expect("sizes after");
    let s_after_empty = Sizes::of(&c_after_empty).expect("sizes after empty");

    assert_eq!(s_before.len(), s_before_empty.len() + 1);
    assert_eq!(s_after.len(), s_after_empty.len());
    assert!(block_has_zero_cost_var(
        &m_before.procs[1].blocks[0],
        &[20, 21]
    ));
    assert!(!block_has_zero_cost_var(
        &m_before.procs[1].blocks[0],
        &[19, 21]
    ));
    assert!(!block_has_zero_cost_var(&m_before.procs[1].blocks[0], &[]));

    assert_eq!(
        s_before.recount(&c_after, None).unwrap().len(),
        s_after.len()
    );
}

#[test]
fn park_call_fork_and_unresolved_src_around_zero_cost_updates() {
    let nvars = 4;
    let head_vals: Vec<Value> = (0..nvars as u32).map(Value).collect();
    let v_parked = Value(4);
    let v_nop = Value(5);
    let v_woke = Value(6);
    let after_call: Vec<Value> = (7..11).map(Value).collect();
    let v_post_nop = Value(11);
    let v_post_nz = Value(12);
    let tail_vals = vec![v_post_nz, after_call[1], after_call[2], after_call[3]];
    let blk = Arc::new(Block {
        head: Link::Fork(Fork {
            region: Region::If,
            labels: [Label(0), Label(1)],
            cond: Expr::Val(Value(2)),
            values: head_vals.clone().into(),
        }),
        body: vec![
            Instr::Flag {
                op: FlagOp::Park { z: false },
                dst: v_parked,
                src: Value(0),
            },
            Instr::Update {
                op: UpdateOp::Xor,
                dst: v_nop,
                src: v_parked,
                e: Expr::Lit(0),
            },
            Instr::Flag {
                op: FlagOp::Wake { z: false },
                dst: v_woke,
                src: v_nop,
            },
            Instr::Call {
                dir: Dir::Forward,
                proc: 0,
                args: vec![v_woke, Value(1), Value(2), Value(3)].into(),
                results: after_call.clone().into(),
            },
            Instr::Update {
                op: UpdateOp::Rotl,
                dst: v_post_nop,
                src: after_call[0],
                e: Expr::Lit(32),
            },
            Instr::Update {
                op: UpdateOp::Xor,
                dst: v_post_nz,
                src: v_post_nop,
                e: Expr::Lit(1),
            },
        ],
        tail: Link::Fork(Fork {
            region: Region::If,
            labels: [Label(2), Label(3)],
            cond: Expr::Val(after_call[2]),
            values: tail_vals.into(),
        }),
    });
    let callee = single_block_proc("id", nvars, Vec::new());
    let m = Module {
        vars: (0..nvars).map(|i| format!("v{i}")).collect(),
        procs: vec![callee],
        main: Proc {
            borrowed: Vec::new(),
            name: "main".into(),
            blocks: vec![blk],
        },
    };
    let (ranked, forced, _) = rank_and_stretches(&m);
    assert_eq!(forced, 1);
    assert_eq!(ranked[0], 0);
    assert_eq!(weights(&m), vec![3, 0, 4, 0]);

    let all_skip = Arc::new(Block {
        head: Link::Fork(Fork {
            region: Region::If,
            labels: [Label(0), Label(1)],
            cond: Expr::Val(Value(0)),
            values: head_vals.clone().into(),
        }),
        body: vec![
            Instr::Update {
                op: UpdateOp::Xor,
                dst: Value(10),
                src: Value(0),
                e: Expr::Lit(0),
            },
            Instr::Update {
                op: UpdateOp::Add,
                dst: Value(11),
                src: Value(99),
                e: Expr::Lit(0),
            },
        ],
        tail: Link::Fork(Fork {
            region: Region::If,
            labels: [Label(2), Label(3)],
            cond: Expr::Val(Value(10)),
            values: vec![Value(10), Value(1), Value(2), Value(3)].into(),
        }),
    });
    let mut touched = Vec::new();
    let mut val_to_var = IdMap::default();
    let mut ends = 0usize;
    let mut stmts = 0usize;
    let mut conds = 0usize;
    walk_block_with(
        &all_skip,
        1,
        &mut touched,
        &mut val_to_var,
        &mut |v| match v {
            Visit::Cond { .. } => conds += 1,
            Visit::Stmt { .. } => stmts += 1,
            Visit::End => ends += 1,
        },
    );
    assert_eq!((conds, stmts, ends), (2, 0, 1));
    assert!(block_has_zero_cost_var(&all_skip, &[0]));
    assert!(!block_has_zero_cost_var(&all_skip, &[1, 2, 3]));
}
