use super::*;
use recant_emu::machine::Trap;

#[test]
fn resource_limits_fail_before_machine_construction() {
    let mut p = pair(1, 32, &[7]).program;
    p.topology.regions[0].local_words = MAX_VIRTUAL_REGS + 1;
    assert_eq!(
        allocate_spatial_program(&p, config(4)),
        Err(AllocError::VirtualLimit(A))
    );
    p.topology.regions[0].local_words = 1;
    p.regions[0]
        .ops
        .resize(MAX_OPS_PER_ISLAND + 1, AddImm { reg: 0, imm: 1 });
    assert_eq!(
        allocate_spatial_program(&p, config(4)),
        Err(AllocError::OperationLimit(A))
    );
    let mut p = pair(MAX_RAM_WORDS, 32, &[7]).program;
    assert_eq!(
        allocate_spatial_program(&p, config(4)),
        Err(AllocError::MemoryLimit)
    );
    p.topology.channels.clear();
    p.regions.clear();
    p.topology.regions.truncate(1);
    let mut region = p.topology.regions.pop().unwrap();
    region.local_words = MAX_VIRTUAL_REGS;
    for i in 0..=MAX_SPILL_SLOTS / MAX_VIRTUAL_REGS {
        region.id = RegionId(i as u32);
        region.name = i.to_string();
        p.topology.regions.push(region.clone());
        p.regions.push(RegionProgram {
            region: region.id,
            ops: vec![],
            allows_horizon: false,
        });
    }
    assert_eq!(
        allocate_spatial_program(&p, config(1)),
        Err(AllocError::SpillLimit)
    );
}

#[test]
fn malformed_ownership_and_data_guards_fail_closed() {
    let mut case = pair(1, 7, &[0, 127, 1]);
    let image = lower(&case, 3);
    for (id, value) in [(A, 128), (B, 9)] {
        let mut input = case.initial.clone();
        input.registers.get_mut(&id).unwrap()[2] = value;
        assert!(matches!(
            image.run_forward(&input),
            Err(AllocError::Backend(SpatialBackendError::Trap {
                trap: Trap::TNull,
                ..
            }))
        ));
    }
    case.initial.channels.get_mut(&AB).unwrap().push_back(128);
    let resident = lower(&case, 4);
    assert!(matches!(
        resident.run_forward(&case.initial),
        Err(AllocError::Backend(SpatialBackendError::Invalid(
            SpatialError::WordTooWide(AB, 128)
        )))
    ));
    case.program.regions[0].ops[0] = Recv {
        channel: AB,
        reg: 0,
    };
    assert_eq!(
        allocate_spatial_program(&case.program, config(4)),
        Err(AllocError::Backend(SpatialBackendError::Invalid(
            SpatialError::WrongConsumer(A, AB)
        )))
    );
}

#[test]
fn tampering_with_operands_horizons_and_slots_is_detected() {
    let case = cases::wide(8);
    let mut image = lower(&case, 4);
    let code = image.instructions.get_mut(&A).unwrap();
    let first = code[0];
    code[0] = Instr::Xor {
        d: Reg::from_bits(2),
        s: Reg::from_bits(4),
    };
    assert_eq!(
        verify_static(&image),
        Err(AllocError::RegisterOutOfBank(A, 0, 4))
    );
    image.instructions.get_mut(&A).unwrap()[0] = Instr::Burn {
        d: Reg::from_bits(1),
    };
    assert_eq!(verify_static(&image), Err(AllocError::InvalidImage));
    image.instructions.get_mut(&A).unwrap()[0] = first;
    let map = &mut image.allocation.memory;
    map.regions.insert(A, map.channels[&AB].clone());
    assert_eq!(verify_static(&image), Err(AllocError::InvalidImage));
    let mut image = lower(&case, 4);
    image.allocation.islands.get_mut(&B).unwrap().homes[1] = Home::Spill(0);
    assert_eq!(verify_static(&image), Err(AllocError::InvalidImage));
    let mut idle = pair(2, 32, &[1, 2, 3, 4]);
    idle.program.regions[1].ops.clear();
    idle.program.regions[0].ops.clear();
    let mut idle_image = lower(&idle, 4);
    idle_image.allocation.islands.get_mut(&B).unwrap().homes[3] = Home::Spill(0);
    assert_eq!(verify_static(&idle_image), Err(AllocError::InvalidImage));
}

#[test]
fn forged_exchange_addresses_and_unmatched_writebacks_fail() {
    let case = pair(2, 32, &[1, 2, 3, 4]);
    let mut image = lower(&case, 4);
    let code = image.instructions.get_mut(&A).unwrap();
    let spill = image.allocation.memory.regions[&A].start as u16;
    let offsets: Vec<_> = code
        .iter()
        .enumerate()
        .filter_map(|(i, op)| matches!(op, Instr::Xori {imm, ..} if *imm == spill).then_some(i))
        .collect();
    assert_eq!(offsets.len(), 4);
    for i in offsets {
        image.instructions.get_mut(&A).unwrap()[i] = Instr::Xori {
            d: Reg::from_bits(1),
            imm: 1,
        };
        assert_eq!(verify_static(&image), Err(AllocError::InvalidImage));
    }
    let mut image = lower(&case, 4);
    image.instructions.get_mut(&A).unwrap().pop();
    assert_eq!(verify_static(&image), Err(AllocError::InvalidImage));
}

#[test]
fn aggregate_work_and_clean_entry_shape_are_bounded() {
    let mut case = pair(1, 32, &[7]);
    let image = lower(&case, 3);
    case.initial.channels.get_mut(&AB).unwrap().push_back(0);
    assert_eq!(
        image.run_forward(&case.initial),
        Err(AllocError::Backend(SpatialBackendError::Invalid(
            SpatialError::StateShape
        )))
    );
    case.initial.registers.remove(&A);
    assert_eq!(
        image.run_forward(&case.initial),
        Err(AllocError::Backend(SpatialBackendError::Invalid(
            SpatialError::StateShape
        )))
    );
    let p = &mut case.program;
    p.regions[0]
        .ops
        .resize(MAX_OPS_PER_ISLAND, AddImm { reg: 0, imm: 1 });
    p.regions
        .resize(1 + MAX_TOTAL_OPS / MAX_OPS_PER_ISLAND, p.regions[0].clone());
    p.regions[1] = p.regions[0].clone();
    assert_eq!(
        allocate_spatial_program(p, config(4)),
        Err(AllocError::ProgramLimit)
    );
}

#[test]
fn a_replaced_plan_cannot_invalidate_checked_indices() {
    let mut image = lower(&cases::wide(12), 4);
    image.allocation = lower(&pair(3, 32, &[5]), 4).allocation;
    assert_eq!(verify_static(&image), Err(AllocError::InvalidImage));
}
