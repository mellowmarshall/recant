use super::liveness::operands;
use super::{AllocError, Allocation, Home, IslandPlan};
use crate::spatial::{Code, Issue, Ring};
use recant_emu::isa::{Instr, Reg, sext16};
use recant_mir::spatial::{
    ChannelId, ChannelOp::*, RegionId, SchedulePolicy, SpatialProgram, SpatialState,
};
use std::collections::BTreeMap;
use std::ops::Range;

#[derive(Debug)]
pub(super) struct Block {
    pub issue: Issue,
    pub span: Range<usize>,
    pub prefix: usize,
    pub receipt: Option<usize>,
}

#[doc = "Each island has a real PISA-T stream ending in HALT. Issue spans share one EXCH-RAM."]
#[derive(Debug)]
pub struct AllocatedSpatialPisa {
    #[doc = "Actual instructions encoded for the emulator, indexed by island."]
    pub instructions: BTreeMap<RegionId, Vec<Instr>>,
    #[doc = "Bank homes and physical memory ranges."]
    pub allocation: Allocation,
    pub(super) blocks: Vec<Block>,
    pub(super) rings: BTreeMap<ChannelId, Ring>,
    pub(super) widths: BTreeMap<ChannelId, u16>,
}

impl AllocatedSpatialPisa {
    #[doc = "One load and one writeback per spilled operand, including preserved XOR sources."]
    pub fn spill_pairs(&self) -> usize {
        self.blocks
            .iter()
            .map(|block| {
                let island = &self.allocation.islands[&block.issue.region];
                operands(block.issue.op)
                    .into_iter()
                    .flatten()
                    .filter(|&reg| matches!(island.homes[reg], Home::Spill(_)))
                    .count()
            })
            .sum()
    }
}

fn reg(index: usize) -> Reg {
    Reg::new(index as u32).unwrap()
}

fn exchange(code: &mut Code, d: Reg, addr: usize) {
    if addr == 0 {
        code.ops.push(Instr::Exch { d, a: Reg::ZERO });
    } else {
        let a = reg(1);
        code.constant(a, addr as u32, |c| c.ops.push(Instr::Exch { d, a }));
    }
}

#[doc = "EXCH saves the displaced resident in the operand's own slot. Reversing the prefix writes the result back and recovers every displaced word."]
fn bind(code: &mut Code, island: &IslandPlan, issue: &Issue, bank: usize) -> [Reg; 2] {
    let homes = operands(issue.op).map(|r| r.map(|i| island.homes[i]));
    let mut regs = homes.map(|home| match home {
        Some(Home::Register(r)) => r,
        _ => Reg::ZERO,
    });
    if bank == 3 && island.first_data == 2 && homes[1].is_some() {
        let i = usize::from(matches!(homes[0], Some(Home::Register(_))));
        let Some(Home::Spill(slot)) = homes[i] else {
            unreachable!()
        };
        let data = reg(2);
        exchange(code, data, 0);
        exchange(code, data, slot);
        exchange(code, data, 0);
        if let Some(Home::Spill(other)) = homes[1 - i] {
            exchange(code, data, other);
        }
        exchange(code, reg(1), 0);
        regs[i] = reg(1);
        regs[1 - i] = data;
    } else {
        for (i, home) in homes.into_iter().enumerate() {
            if let Some(Home::Spill(addr)) = home {
                let loan = (island.first_data..bank)
                    .map(reg)
                    .find(|r| !regs.contains(r))
                    .unwrap();
                exchange(code, loan, addr);
                regs[i] = loan;
            }
        }
    }
    regs
}

fn zero(code: &mut Code, d: Reg) {
    code.ops.extend([Instr::Parkz { d }, Instr::Wakez { d }]);
}

fn operation(
    code: &mut Code,
    issue: &Issue,
    [d, s]: [Reg; 2],
    widths: &BTreeMap<ChannelId, u16>,
    receipt: Option<usize>,
) {
    let scratch = reg(1);
    match issue.op {
        AddImm { imm, .. } if sext16(imm as u16) == imm => {
            code.ops.push(Instr::Addi { d, imm: imm as u16 });
        }
        AddImm { imm, .. } => code.constant(scratch, imm, |c| {
            c.ops.push(Instr::Add { d, s: scratch });
        }),
        RotlImm { bits, .. } => code.ops.push(Instr::Rotl {
            d,
            sh: Reg::from_bits(bits),
        }),
        XorReg { .. } => code.ops.push(Instr::Xor { d, s }),
        SwapReg { a, b } => {
            if a != b {
                code.ops.push(Instr::Swap { a: d, b: s });
            }
        }
        Send { channel, .. } | Unrecv { channel, .. } => {
            if widths[&channel] < 32 {
                code.ops.push(Instr::Srlx {
                    d: scratch,
                    a: d,
                    sh: Reg::from_bits(u32::from(widths[&channel])),
                });
                zero(code, scratch);
            }
            exchange(code, d, issue.slot.unwrap());
            zero(code, d);
        }
        Recv { .. } | Unsend { .. } => {
            zero(code, d);
            exchange(code, d, issue.slot.unwrap());
        }
        Commit { .. } => {
            let data = reg(2);
            let slot = issue.slot.unwrap();
            exchange(code, data, slot);
            exchange(code, data, receipt.unwrap());
            zero(code, data);
            exchange(code, data, slot);
        }
    }
}

pub(super) fn lower(
    program: &SpatialProgram,
    initial: &SpatialState,
    policy: SchedulePolicy,
    mut allocation: Allocation,
) -> Result<AllocatedSpatialPisa, AllocError> {
    let (order, rings) = allocation
        .memory
        .schedule(program, policy, false, |id| initial.channels[&id].len())?;
    let widths = program
        .topology
        .channels
        .iter()
        .map(|c| (c.id, c.word_bits))
        .collect();
    let mut receipts = allocation.memory.receipts.clone();
    let mut codes: BTreeMap<_, _> = allocation
        .islands
        .keys()
        .map(|&id| (id, Code::default()))
        .collect();
    let mut blocks = Vec::with_capacity(order.len());
    for issue in order {
        let code = codes.get_mut(&issue.region).unwrap();
        let start = code.ops.len();
        let island = &allocation.islands[&issue.region];
        let regs = bind(code, island, &issue, allocation.config.physical_regs);
        let end = code.ops.len();
        let receipt = match issue.op {
            Commit { channel } => receipts.get_mut(&channel).unwrap().next(),
            _ => None,
        };
        operation(code, &issue, regs, &widths, receipt);
        code.uncompute(start..end);
        blocks.push(Block {
            issue,
            span: start..code.ops.len(),
            prefix: end - start,
            receipt,
        });
    }
    let instructions = codes
        .into_iter()
        .map(|(id, mut code)| {
            code.ops.push(Instr::Halt);
            (id, code.ops)
        })
        .collect();
    Ok(AllocatedSpatialPisa {
        instructions,
        allocation,
        blocks,
        rings,
        widths,
    })
}
