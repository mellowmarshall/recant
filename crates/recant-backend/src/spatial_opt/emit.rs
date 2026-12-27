use crate::peephole_rules::instr_regs_mask;
use crate::spatial::{Code, Issue};
use recant_emu::isa::{Instr, Reg};
use recant_mir::spatial::ChannelOp::*;
use std::cmp::Reverse;
use std::collections::BTreeMap;

pub(crate) use super::peephole::compact;

const FIRST_LOCAL: u32 = 16;

/// r1..r3 retain the baseline data, guard and address roles. Materialize
/// repeated slot addresses in r4..r15 once and uncompute them after use.
/// Count actual touches only, independent of the declared RAM size.
pub(crate) fn cache_slots(code: &mut Code, order: &[Issue]) {
    let mut counts = BTreeMap::<usize, usize>::new();
    for addr in order.iter().filter_map(|step| step.slot) {
        *counts.entry(addr).or_default() += 1;
    }
    let mut ranked: Vec<_> = counts
        .into_iter()
        .filter(|&(a, n)| a != 0 && n > 1)
        .collect();
    ranked.sort_unstable_by_key(|&(a, n)| (Reverse(n), a));
    for (index, (addr, _)) in (4..FIRST_LOCAL).zip(ranked) {
        let reg = Reg::from_bits(index);
        code.slots.insert(addr, reg);
        code.materialize(reg, addr as u32);
    }
}

/// Select a contiguous run of local ops that fits in r16..r31. Keep the
/// schedule intact even when a register computation disappears completely.
pub(crate) fn locals(code: &mut Code, base: usize, order: &[Issue]) -> usize {
    if order
        .get(1)
        .is_none_or(|next| next.region != order[0].region || next.slot.is_some())
    {
        match order[0].op {
            AddImm { imm: 0, .. } => {}
            RotlImm { bits, .. } if bits.is_multiple_of(32) => {}
            op => code.local(base, op),
        }
        return 1;
    }
    let mut homes = BTreeMap::new();
    let mut count = 0;
    for step in order {
        if step.region != order[0].region {
            break;
        }
        let words = match step.op {
            AddImm { reg, .. } | RotlImm { reg, .. } => [reg, reg],
            XorReg { dst, src } => [dst, src],
            SwapReg { a, b } => [a, b],
            _ => break,
        };
        let [a, b] = words;
        let needed =
            usize::from(!homes.contains_key(&a)) + usize::from(a != b && !homes.contains_key(&b));
        if homes.len() + needed > (32 - FIRST_LOCAL) as usize {
            break;
        }
        for word in words {
            let index = FIRST_LOCAL + homes.len() as u32;
            homes.entry(word).or_insert_with(|| Reg::from_bits(index));
        }
        count += 1;
    }
    let mut body = Code::default();
    for step in &order[..count] {
        match step.op {
            AddImm { reg, imm } => body.add(homes[&reg], imm),
            RotlImm { reg, bits } => body.ops.push(Instr::Rotl {
                d: homes[&reg],
                sh: Reg::from_bits(bits),
            }),
            XorReg { dst, src } => body.ops.push(Instr::Xor {
                d: homes[&dst],
                s: homes[&src],
            }),
            SwapReg { a, b } => {
                if a != b {
                    body.ops.push(Instr::Swap {
                        a: homes[&a],
                        b: homes[&b],
                    });
                }
            }
            _ => unreachable!("FIFO operation in register block"),
        }
    }
    compact(&mut body.ops, 0);
    if body.ops.is_empty() {
        return count;
    }
    let live = body
        .ops
        .iter()
        .fold(0, |mask, &op| mask | instr_regs_mask(op));
    let mut block = Code::default();
    for (word, reg) in homes {
        if live & (1 << reg.index()) != 0 {
            block.exchange(reg, base + word);
        }
    }
    let prefix = block.ops.len();
    block.ops.extend(body.ops);
    block.uncompute(0..prefix);
    compact(&mut block.ops, 0);

    let mut direct = Code::default();
    for step in &order[..count] {
        direct.local(base, step.op);
    }
    compact(&mut direct.ops, 0);
    code.ops.extend(if block.ops.len() < direct.ops.len() {
        block.ops
    } else {
        direct.ops
    });
    count
}
