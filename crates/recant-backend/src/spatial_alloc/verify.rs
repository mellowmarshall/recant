use super::liveness::operands;
use super::report::Comparison;
use super::{
    AllocConfig, AllocError, AllocatedSpatialPisa, Allocation, Home, emit::Block,
    lower_spatial_allocated,
};
use crate::peephole_rules::has_static_trap;
use crate::spatial::{
    SpatialBackendError, lower_spatial_to_pisa, run_lowered_forward, run_lowered_roundtrip,
};
use recant_emu::encoding::{decode, encode};
use recant_emu::isa::Instr::{self, *};
use recant_mir::spatial::{
    SchedulePolicy, SpatialError, SpatialProgram, SpatialState, exec_backward, exec_forward,
};
use std::collections::{BTreeMap, BTreeSet};

fn valid(ok: bool) -> Result<(), AllocError> {
    ok.then_some(()).ok_or(AllocError::InvalidImage)
}

fn layout(plan: &Allocation) -> Result<(), AllocError> {
    let bank = plan.config.physical_regs;
    let map = &plan.memory;
    valid(
        (1..=32).contains(&bank)
            && plan.islands.keys().eq(plan.declared.regions.keys())
            && map.regions.keys().eq(plan.islands.keys())
            && map.channels.keys().eq(plan.declared.channels.keys())
            && map.receipts.keys().eq(plan.declared.receipts.keys()),
    )?;
    let mut next = usize::from(plan.staging);
    for (range, declared) in map.channels.values().chain(map.receipts.values()).zip(
        plan.declared
            .channels
            .values()
            .chain(plan.declared.receipts.values()),
    ) {
        valid(*range == (next..next + declared.len()))?;
        next = range.end;
    }
    let base = next;
    for (&id, island) in &plan.islands {
        valid(
            island.homes.len() == plan.declared.regions[&id].len()
                && (1..=2).contains(&island.first_data)
                && island.first_data <= bank,
        )?;
        let mut regs = BTreeSet::new();
        let start = next;
        for &home in &island.homes {
            match home {
                Home::Register(r) => {
                    valid((island.first_data..bank).contains(&r.index()) && regs.insert(r))?
                }
                Home::Spill(addr) => {
                    valid(addr == next)?;
                    next += 1;
                }
            }
        }
        valid(map.regions[&id] == (start..next))?;
    }
    valid(next == map.words && next - base <= super::MAX_SPILL_SLOTS)
}

#[doc = "Propagate only statically known values. A successful PARKZ proves zero. EXCH with staging word zero can temporarily lend the address register to a binary operation."]
fn accesses(code: &[Instr], block: &Block, plan: &Allocation) -> Result<(), AllocError> {
    let island = &plan.islands[&block.issue.region];
    let n = block.prefix;
    valid(code[..n].iter().eq(code[code.len() - n..].iter().rev()))?;
    let mut needed = BTreeSet::new();
    for i in operands(block.issue.op).into_iter().flatten() {
        if let Home::Spill(addr) = island.homes.get(i).ok_or(AllocError::InvalidImage)? {
            needed.insert(*addr);
        }
    }
    let mut traffic = Vec::new();
    let mut known = [None; 32];
    known[..island.first_data].fill(Some(0u32));
    let mut memory = BTreeMap::new();
    if plan.staging {
        memory.insert(0, Some(0));
    }
    let mut loads = Vec::new();
    for (pc, &op) in code.iter().enumerate() {
        match op {
            Xori { d, imm } => known[d.index()] = known[d.index()].map(|v| v ^ u32::from(imm)),
            Rotl { d, sh } => known[d.index()] = known[d.index()].map(|v| v.rotate_left(sh.bits())),
            Parkz { d } => known[d.index()] = Some(0),
            Wakez { .. } => {}
            Swap { a, b } => known.swap(a.index(), b.index()),
            Srlx { d, .. } | Add { d, .. } | Addi { d, .. } | Xor { d, .. } => {
                known[d.index()] = None
            }
            Exch { d, a } => {
                let addr = known[a.index()].ok_or(AllocError::InvalidImage)? as usize;
                valid(addr < plan.memory.words)?;
                std::mem::swap(memory.entry(addr).or_default(), &mut known[d.index()]);
                if pc < n {
                    valid((addr == 0 && plan.staging) || needed.remove(&addr))?;
                    loads.push(addr);
                } else if pc >= code.len() - n {
                    valid(loads.pop() == Some(addr))?;
                } else {
                    traffic.push(addr);
                }
            }
            _ => return Err(AllocError::InvalidImage),
        }
    }
    valid(
        needed.is_empty()
            && loads.is_empty()
            && (!plan.staging || memory.get(&0) == Some(&Some(0)))
            && known[..island.first_data].iter().all(|&v| v == Some(0)),
    )?;
    match (block.issue.slot, block.receipt) {
        (Some(slot), Some(receipt)) => valid(traffic == [slot, receipt, slot]),
        (Some(slot), None) => valid(traffic == [slot]),
        (None, None) => valid(traffic.is_empty()),
        _ => Err(AllocError::InvalidImage),
    }
}

#[doc = "Check every instruction, including unused islands, and prove the address of every exchange and the inverse spill suffix."]
pub fn verify_static(image: &AllocatedSpatialPisa) -> Result<(), AllocError> {
    let plan = &image.allocation;
    layout(plan)?;
    valid(
        image.instructions.keys().eq(plan.islands.keys())
            && image.rings.keys().eq(plan.memory.channels.keys()),
    )?;
    for (&id, ring) in &image.rings {
        let capacity = plan.memory.channels[&id].len();
        valid(ring.head < capacity && ring.len <= capacity)?;
    }
    for (&id, code) in &image.instructions {
        valid(code.last() == Some(&Halt))?;
        for (pc, &op) in code.iter().enumerate() {
            for r in op.operands() {
                if r.index() >= plan.config.physical_regs {
                    return Err(AllocError::RegisterOutOfBank(id, pc, r.index()));
                }
            }
            valid(
                !op.is_horizon()
                    && !has_static_trap(op)
                    && op != Illegal
                    && decode(encode(op)) == op,
            )?;
        }
    }
    let mut cursors = BTreeMap::new();
    for block in &image.blocks {
        let id = block.issue.region;
        let pc = cursors.entry(id).or_insert(0);
        valid(*pc == block.span.start)?;
        if let Some((ch, _)) = block.issue.traffic() {
            let slot = block.issue.slot.ok_or(AllocError::InvalidImage)?;
            valid(plan.memory.channels[&ch].contains(&slot))?;
            if let Some(addr) = block.receipt {
                valid(
                    plan.memory
                        .receipts
                        .get(&ch)
                        .is_some_and(|r| r.contains(&addr)),
                )?;
            }
        }
        let span = image
            .instructions
            .get(&id)
            .ok_or(AllocError::InvalidImage)?
            .get(block.span.clone())
            .ok_or(AllocError::InvalidImage)?;
        accesses(span, block, plan)?;
        *pc = block.span.end;
    }
    for (&id, code) in &image.instructions {
        valid(cursors.get(&id).copied().unwrap_or(0) + 1 == code.len())?;
    }
    Ok(())
}

#[doc = "Compare full executions, including issue order and receipts. Both images must restore their own exact entry machines or refuse the same committed channel."]
pub fn verify_allocated(
    network: &str,
    program: &SpatialProgram,
    initial: &SpatialState,
    policy: SchedulePolicy,
    config: AllocConfig,
) -> Result<Comparison, AllocError> {
    let image = lower_spatial_allocated(program, initial, policy, config)?;
    let expected = exec_forward(program, initial, policy)?;
    let baseline = lower_spatial_to_pisa(program, policy)?;
    let base = baseline.for_input(initial)?;
    let (before, after) = if let Some(&id) = expected.committed.keys().next() {
        if run_lowered_roundtrip(&base, initial) != Err(SpatialBackendError::IrreversibleCommit(id))
            || image.run_roundtrip(initial) != Err(AllocError::IrreversibleCommit(id))
            || !matches!(exec_backward(program, &expected.state, policy),
                Err(SpatialError::IrreversibleCommit(ch)) if expected.committed.contains_key(&ch))
        {
            return Err(AllocError::Mismatch);
        }
        (
            run_lowered_forward(&base, initial)?,
            image.run_forward(initial)?,
        )
    } else {
        if exec_backward(program, &expected.state, policy)?.state != *initial {
            return Err(AllocError::Mismatch);
        }
        (
            run_lowered_roundtrip(&base, initial)?,
            image.run_roundtrip(initial)?,
        )
    };
    if before.execution != expected
        || after.execution != expected
        || before.restored.is_some() != after.restored
        || after.restored != expected.committed.is_empty()
    {
        return Err(AllocError::Mismatch);
    }
    Ok(Comparison::measured(
        network, policy, &image, &before, &after,
    ))
}
