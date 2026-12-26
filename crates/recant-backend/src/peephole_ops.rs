//! Straight-line [`Op`] peephole elimination for [`crate::peephole`].

use crate::op::Op;
use crate::peephole::{CancelKind, PeepholeDelta};
use crate::peephole_rules::{cancels_pair, has_static_trap, instr_regs_mask, is_cancelable_kind};
use crate::regs::Layout;
use recant_emu::isa::{Instr, Reg, sext16};
use recant_mir::ir::FlagOp;

fn op_to_single_instr(op: Op) -> Option<Instr> {
    match op {
        Op::Add(d, s) => Some(Instr::Add { d, s }),
        Op::Sub(d, s) => Some(Instr::Sub { d, s }),
        Op::Xor(d, s) => Some(Instr::Xor { d, s }),
        Op::Neg(d) => Some(Instr::Neg { d }),
        Op::Addi(d, k) => Some(Instr::Addi { d, imm: k as u16 }),
        Op::Xori(d, k) => Some(Instr::Xori { d, imm: k }),
        Op::Andx(d, a, b) => Some(Instr::Andx { d, a, b }),
        Op::Orx(d, a, b) => Some(Instr::Orx { d, a, b }),
        Op::Mac(d, a, b) => Some(Instr::Mac { d, a, b }),
        Op::Sltux(d, a, b) => Some(Instr::Sltux { d, a, b }),
        Op::Shift { d, a, left, sh } => {
            let sh = Reg::new(sh)?;
            Some(if left {
                Instr::Sllx { d, a, sh }
            } else {
                Instr::Srlx { d, a, sh }
            })
        }
        Op::Rot { d, left, sh } => {
            let sh = Reg::new(sh)?;
            Some(if left {
                Instr::Rotl { d, sh }
            } else {
                Instr::Rotr { d, sh }
            })
        }
        Op::Swap(a, b) => Some(Instr::Swap { a, b }),
        Op::Cswap(a, b, c) => Some(Instr::Cswap { c, a, b }),
        Op::Exch(d, a) => Some(Instr::Exch { d, a }),
        Op::Mxor(d, a) => Some(Instr::Mxor { d, a }),
        Op::Guarded { .. }
        | Op::Flag(..)
        | Op::XorHi(..)
        | Op::Not(..)
        | Op::AssertZero(_)
        | Op::RotV { .. } => None,
    }
}

/// Safely eliminate adjacent self-canceling reversible pairs from a straight-line
/// [`Op`] sequence under `layout`.
///
/// When `layout.is_spilled()`, this pass assumes `layout.addr() == 0` on entry
/// to `ops` (the standard stretch-start invariant of `recant-backend`).
pub fn optimize_ops(ops: &[Op], layout: Layout) -> (Vec<Op>, PeepholeDelta) {
    let mut parkable_mask = if layout.parks() || layout.stops() {
        let mut mask = 0u32;
        for r in 1..=layout.resident_vars().min(31) {
            mask |= 1u32 << r;
        }
        mask
    } else {
        0u32
    };
    for &op in ops {
        if let Op::Flag(FlagOp::Park { .. } | FlagOp::Wake { .. }, d, _) = op {
            parkable_mask |= 1u32 << d.index();
        }
    }
    let mem_words = layout.mem_words();
    let addr_reg = layout.addr();
    let mut addr_const: Option<u32> = layout.is_spilled().then_some(0);
    let mut stack: Vec<(Op, Option<Instr>, bool)> = Vec::with_capacity(ops.len());
    let mut by_kind = [0usize; CancelKind::ALL.len()];

    let count_spills = |slice: &[Op]| -> (usize, usize) {
        if !layout.is_spilled() {
            return (0, 0);
        }
        let mut exch = 0usize;
        let mut setup = 0usize;
        for &o in slice {
            match o {
                Op::Exch(_, a) if a == addr_reg => exch += 1,
                Op::Xori(d, _) if d == addr_reg => setup += 1,
                _ => {}
            }
        }
        (exch, setup)
    };
    let before_spills = count_spills(ops);
    let before_insns: usize = ops.iter().map(|o| o.insn_count() as usize).sum();

    for &op in ops {
        let single = op_to_single_instr(op);
        let can_cancel = single.is_some_and(|ins| {
            is_cancelable_kind(ins)
                && !has_static_trap(ins)
                && (instr_regs_mask(ins) & parkable_mask) == 0
                && match ins {
                    Instr::Exch { a, .. } | Instr::Mxor { a, .. } => {
                        layout.is_spilled()
                            && a == addr_reg
                            && addr_const.is_some_and(|v| (v as usize) < mem_words)
                    }
                    _ => true,
                }
        });
        if layout.is_spilled() {
            match single {
                Some(Instr::Xori { d, imm }) if d == addr_reg => {
                    addr_const = addr_const.map(|v| v ^ u32::from(imm));
                }
                Some(Instr::Addi { d, imm }) if d == addr_reg => {
                    addr_const = addr_const.map(|v| v.wrapping_add(sext16(imm)));
                }
                Some(Instr::Exch { d, a }) if a == addr_reg && d != addr_reg => {}
                Some(ins) if (instr_regs_mask(ins) & (1u32 << addr_reg.index())) != 0 => {
                    addr_const = None;
                }
                None => {
                    addr_const = None;
                }
                _ => {}
            }
        }
        if can_cancel
            && let Some(cur_ins) = single
            && let Some(&(_, Some(prev_ins), true)) = stack.last()
            && let Some(kind) = cancels_pair(prev_ins, cur_ins)
        {
            stack.pop();
            by_kind[kind as usize] += 1;
            continue;
        }
        stack.push((op, single, can_cancel));
    }

    let out: Vec<Op> = stack.into_iter().map(|(op, _, _)| op).collect();
    let after_insns: usize = out.iter().map(|o| o.insn_count() as usize).sum();
    let after_spills = count_spills(&out);
    let delta = PeepholeDelta::from_counts(
        before_insns,
        after_insns,
        (before_spills.0, after_spills.0),
        (before_spills.1, after_spills.1),
        by_kind,
    );
    (out, delta)
}
