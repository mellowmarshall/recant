use super::{
    AllocConfig, AllocError, Liveness, MAX_OPS_PER_ISLAND, MAX_RAM_WORDS, MAX_SPILL_SLOTS,
    MAX_TOTAL_OPS, MAX_VIRTUAL_REGS, liveness,
};
use crate::spatial::SpatialMemoryMap;
use recant_emu::isa::{Reg, sext16};
use recant_mir::spatial::{ChannelOp::*, RegionId, SpatialProgram, SpatialState, wf};
use std::cmp::Reverse;
use std::collections::BTreeMap;

#[doc = "The home at entry, exit and every MIR operation boundary."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Home {
    #[doc = "Writable island register."]
    Register(Reg),
    #[doc = "Absolute EXCH-RAM word address."]
    Spill(usize),
}

#[doc = "Assignments and pressure for one island."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IslandPlan {
    #[doc = "Permanent homes indexed by virtual register."]
    pub homes: Vec<Home>,
    #[doc = "Operand frequencies and overlapping use intervals."]
    pub live: Liveness,
    #[doc = "First data register. r0 is constant and r1 is reserved only when needed."]
    pub first_data: usize,
}

#[doc = "A bijection between virtual words and distinct physical homes."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Allocation {
    #[doc = "The register bound on each machine."]
    pub config: AllocConfig,
    #[doc = "Independent register files in region ID order."]
    pub islands: BTreeMap<RegionId, IslandPlan>,
    #[doc = "The regions ranges hold only spills. Channels and receipts precede them."]
    pub memory: SpatialMemoryMap,
    #[doc = "A three-entry bank can borrow address zero to stage a second operand."]
    pub staging: bool,
    pub(super) declared: SpatialMemoryMap,
}

impl Allocation {
    pub(super) fn check_shape(&self, initial: &SpatialState) -> Result<(), AllocError> {
        Ok(self.declared.check_shape(initial)?)
    }
}

fn limits(p: &SpatialProgram, bank: usize) -> Result<(), AllocError> {
    if bank == 0 {
        return Err(AllocError::InsufficientBank(1, bank));
    }
    if bank > 32 {
        return Err(AllocError::BankTooLarge(bank));
    }
    if p.regions.len() > MAX_TOTAL_OPS
        || p.topology.regions.len() > MAX_TOTAL_OPS
        || p.topology.channels.len() > MAX_RAM_WORDS
    {
        return Err(AllocError::ProgramLimit);
    }
    let mut total = 0;
    for region in &p.topology.regions {
        if region.local_words > MAX_VIRTUAL_REGS {
            return Err(AllocError::VirtualLimit(region.id));
        }
        total += region.local_words;
        if total > MAX_RAM_WORDS {
            return Err(AllocError::MemoryLimit);
        }
    }
    let mut ops = 0;
    for body in &p.regions {
        if body.ops.len() > MAX_OPS_PER_ISLAND {
            return Err(AllocError::OperationLimit(body.region));
        }
        ops += body.ops.len();
        if ops > MAX_TOTAL_OPS {
            return Err(AllocError::ProgramLimit);
        }
    }
    Ok(())
}

#[doc = "r0 is read-only. A unary update needs r1. Binary operations need two writable registers. Nonzero EXCH addresses, width guards and full constants need a clean r1 plus data. With three entries a binary can temporarily use both writable registers via word zero."]
pub(super) fn allocate(p: &SpatialProgram, config: AllocConfig) -> Result<Allocation, AllocError> {
    let bank = config.physical_regs;
    limits(p, bank)?;
    wf::check(p)?;
    let declared = SpatialMemoryMap::new(p)?;
    if declared.words > MAX_RAM_WORDS {
        return Err(AllocError::MemoryLimit);
    }
    let mut memory = declared.clone();
    let locals = memory.regions.values().map(|r| r.len()).sum::<usize>();
    let shared = memory.words - locals;
    let mut islands = BTreeMap::new();
    let mut staging = false;
    let mut spill_count = 0;
    let widths: BTreeMap<_, _> = p
        .topology
        .channels
        .iter()
        .map(|c| (c.id, c.word_bits))
        .collect();
    let mut analyses = Vec::with_capacity(p.regions.len());
    for body in &p.regions {
        let words = declared.regions[&body.region].len();
        let live = liveness::analyze(words, &body.ops);
        let used = live.touches.iter().filter(|&&n| n != 0).count();
        let binary = body
            .ops
            .iter()
            .any(|&op| liveness::operands(op)[1].is_some());
        let atomic = 1 + usize::from(used != 0) + usize::from(binary);
        let scratch = used >= bank.max(2)
            || body.ops.iter().any(|&op| match op {
                AddImm { imm, .. } => sext16(imm as u16) != imm,
                Commit { .. } => true,
                Send { channel, .. }
                | Recv { channel, .. }
                | Unsend { channel, .. }
                | Unrecv { channel, .. } => shared > 1 || widths[&channel] < 32,
                _ => false,
            });
        let need = if scratch { 3 } else { atomic };
        if bank < need {
            return Err(AllocError::InsufficientBank(need, bank));
        }
        staging |= bank == 3 && scratch && binary;
        analyses.push((body, live, scratch));
    }
    for (body, live, scratch) in analyses {
        let words = live.touches.len();
        let shifted_ring = staging
            && body.ops.iter().any(|op| {
                matches!(
                    op,
                    Send { .. } | Recv { .. } | Unsend { .. } | Unrecv { .. }
                )
            });
        let first_data = 1 + usize::from(scratch || shifted_ring);
        let mut ranked: Vec<_> = (0..words).collect();
        ranked.sort_unstable_by_key(|&reg| (Reverse(live.touches[reg]), reg));
        let mut homes = vec![Home::Spill(0); words];
        for (index, reg) in (first_data..bank).zip(ranked) {
            homes[reg] = Home::Register(Reg::new(index as u32).unwrap());
        }
        spill_count += words.saturating_sub(bank - first_data);
        if spill_count > MAX_SPILL_SLOTS {
            return Err(AllocError::SpillLimit);
        }
        islands.insert(
            body.region,
            IslandPlan {
                homes,
                live,
                first_data,
            },
        );
    }
    let mut next = usize::from(staging);
    for range in memory
        .channels
        .values_mut()
        .chain(memory.receipts.values_mut())
    {
        *range = next..next + range.len();
        next = range.end;
    }
    for (&id, plan) in &mut islands {
        let start = next;
        for home in &mut plan.homes {
            if let Home::Spill(addr) = home {
                *addr = next;
                next += 1;
            }
        }
        memory.regions.insert(id, start..next);
    }
    memory.words = next;
    Ok(Allocation {
        config,
        islands,
        memory,
        staging,
        declared,
    })
}
