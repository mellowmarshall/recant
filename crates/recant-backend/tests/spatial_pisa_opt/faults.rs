use super::*;

fn check_trap(mut m: Machine, dirty: Option<usize>) {
    if let Some(addr) = dirty {
        m.mem[addr] = 0x1234_5678;
    }
    let before = m.clone();
    let trap = (0..m.prog.len()).find_map(|_| fstep(&mut m).err());
    assert_eq!(trap, Some(Trap::TNull));
    assert!(matches!(decode(m.prog[m.pc as usize]), Instr::Parkz { .. }));
    if let Some(addr) = dirty {
        assert_eq!(m.mem[addr], before.mem[addr]);
    }
    for _ in 0..m.pc {
        bstep(&mut m).unwrap();
    }
    assert_eq!(m, before);
}

fn rejected(p: &SpatialProgram, initial: &SpatialState) {
    for policy in SchedulePolicy::ALL {
        assert!(matches!(
            exec_forward(p, initial, policy),
            Err(SpatialError::WordTooWide(..) | SpatialError::NonZeroTarget(..))
        ));
        for lower in [spatial::lower_spatial_to_pisa, lower_spatial_to_pisa] {
            let base = lower(p, policy).unwrap();
            let image = base.for_input(initial).unwrap();
            assert!(matches!(
                run_lowered_forward(&base, initial),
                Err(SpatialBackendError::Trap {
                    trap: Trap::TNull,
                    ..
                })
            ));
            check_trap(load(&image, initial), None);
        }
    }
}

#[test]
fn push_resident_and_reverse_width_faults_rewind_the_prefix() {
    for (capacity, bits) in [(1, 1), (2, 8), (3, 16), (8, 31)] {
        let high = 1u32 << bits;
        let mut case = pair(capacity, bits, &[high - 1, 0, 1]);
        let mut end = exec_forward(&case.program, &case.initial, RoundRobin)
            .unwrap()
            .state;
        end.registers.get_mut(&B).unwrap()[2] = high;
        rejected(&case.program.invert().unwrap(), &end);
        case.initial.registers.get_mut(&A).unwrap()[2] = high;
        rejected(&case.program, &case.initial);
        case.initial.registers.get_mut(&A).unwrap()[2] = 1;
        let q = case.initial.channels.get_mut(&AB).unwrap();
        q.extend(vec![0; capacity - 1]);
        q.push_back(high);
        rejected(&case.program, &case.initial);
    }
}

#[test]
fn nonzero_target_unsend_and_dirty_slot_or_receipt_stop_before_overwrite() {
    let mut case = pair(1, 32, &[19, 33]);
    case.initial.registers.get_mut(&B).unwrap()[1] = 7;
    rejected(&case.program, &case.initial);
    rejected(&case.program.invert().unwrap(), &case.initial);
    case.initial.registers.get_mut(&B).unwrap()[1] = 0;
    case.program.regions[1].allows_horizon = true;
    case.program.regions[1].ops[1] = Commit { channel: AB };
    for policy in SchedulePolicy::ALL {
        for lower in [spatial::lower_spatial_to_pisa, lower_spatial_to_pisa] {
            let image = lower(&case.program, policy).unwrap();
            for addr in [
                image.memory().channels[&AB].start,
                image.memory().receipts[&AB].start,
            ] {
                check_trap(load(&image, &case.initial), Some(addr));
            }
        }
    }
}

#[test]
fn changing_residency_preserves_logical_credit_deadlocks() {
    let mut case = pair(1, 8, &[0]);
    let mut ba = link(AC, B, A, LinkKind::SerDes);
    ba.capacity = 1;
    case.program.topology.channels.push(ba);
    case.program.regions[0].ops.push(Recv {
        channel: AC,
        reg: 0,
    });
    case.program.regions[1].ops.insert(
        0,
        Send {
            channel: AC,
            reg: 0,
        },
    );
    case.initial.channels.insert(AC, [0].into());
    case.initial.channels.insert(AB, [0].into());
    for policy in SchedulePolicy::ALL {
        let image = lower_spatial_to_pisa(&case.program, policy).unwrap();
        assert_eq!(
            image.for_input(&case.initial).unwrap_err(),
            SpatialBackendError::Deadlock
        );
        assert_eq!(
            exec_forward(&case.program, &case.initial, policy),
            Err(SpatialError::Deadlock)
        );
    }
}
