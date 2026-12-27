use super::*;
use SpatialBackendError as Error;

fn assert_null_trap(program: &SpatialProgram, initial: &SpatialState) {
    let base = lower_spatial_to_pisa(program, RoundRobin).unwrap();
    let image = base.for_input(initial).unwrap();
    let mut machine = load(&image, initial);
    let before = machine.clone();
    for _ in 0..image.words.len() {
        if let Err(trap) = fstep(&mut machine) {
            assert_eq!(trap, Trap::TNull);
            assert!(matches!(
                decode(machine.prog[machine.pc as usize]),
                Instr::Parkz { .. }
            ));
            assert_eq!(
                run_lowered_forward(&base, initial),
                Err(Error::Trap {
                    pc: machine.pc,
                    trap
                })
            );
            let pc = machine.pc;
            for _ in 0..pc {
                bstep(&mut machine).unwrap();
            }
            assert_eq!(machine, before);
            return;
        }
    }
    panic!("no PISA-T contract trap");
}

#[test]
fn narrow_push_and_resident_words_trap_in_hardware() {
    for bits in [1, 7, 8, 15, 16, 31] {
        let high = 1u32 << bits;
        let mut case = pair(2, bits, &[high - 1]);
        let p = &case.program;
        let run = check_image(p, &case.initial, RoundRobin);
        case.initial.registers.get_mut(&A).unwrap()[0] = high;
        assert_null_trap(p, &case.initial);
        let mut end = run.execution.state;
        end.registers.get_mut(&B).unwrap()[0] = high;
        assert_null_trap(&p.invert().unwrap(), &end);
        case.initial.registers.get_mut(&A).unwrap()[0] = 1;
        case.initial
            .channels
            .get_mut(&AB)
            .unwrap()
            .extend([1, high]);
        assert_null_trap(p, &case.initial);
    }
}

#[test]
fn nonzero_recv_and_unsend_trap_without_overwriting_the_target() {
    let mut case = pair(1, 32, &[19]);
    case.initial.registers.get_mut(&B).unwrap()[0] = 19;
    assert_null_trap(&case.program, &case.initial);
    assert_null_trap(&case.program.invert().unwrap(), &case.initial);
}

#[test]
fn dirty_ring_and_receipt_are_guarded_by_the_binary() {
    let mut case = pair(1, 32, &[81]);
    case.program.regions[1].allows_horizon = true;
    case.program.regions[1].ops = vec![Commit { channel: AB }];
    let image = lower_spatial_to_pisa(&case.program, RoundRobin).unwrap();
    for addr in [
        image.memory().channels[&AB].start,
        image.memory().receipts[&AB].start,
    ] {
        let mut m = load(&image, &case.initial);
        m.mem[addr] = u32::MAX;
        let stop = (0..image.words.len()).find_map(|_| fstep(&mut m).err());
        assert_eq!(stop, Some(Trap::TNull));
        assert_eq!(m.mem[addr], u32::MAX);
    }
}

#[test]
fn rejects_cycles_of_missing_tokens_or_missing_credits() {
    let mut case = pair(1, 32, &[1]);
    let p = &mut case.program;
    let ba = ChannelId(8);
    let mut ch = link(ba, B, A, LinkKind::SerDes);
    ch.capacity = 1;
    p.topology.channels.push(ch);
    p.regions[0].ops.push(Recv {
        channel: ba,
        reg: 0,
    });
    p.regions[1].ops.insert(
        0,
        Send {
            channel: ba,
            reg: 0,
        },
    );
    let mut state = SpatialState::zeroed(&p.topology).unwrap();
    for q in state.channels.values_mut() {
        q.push_back(0);
    }
    for policy in SchedulePolicy::ALL {
        let image = lower_spatial_to_pisa(p, policy).unwrap();
        assert_eq!(exec_forward(p, &state, policy), Err(SpatialError::Deadlock));
        assert_eq!(run_lowered_forward(&image, &state), Err(Error::Deadlock));
    }
    for body in &mut p.regions {
        body.ops.reverse();
    }
    for policy in SchedulePolicy::ALL {
        assert_eq!(
            lower_spatial_to_pisa(p, policy).unwrap_err(),
            Error::Deadlock
        );
    }
}

#[test]
fn validates_before_layout_and_rejects_address_overflow() {
    let mut p = pair(1, 32, &[3]).program;
    p.topology.channels[0].capacity = usize::MAX;
    p.regions[1].ops = vec![Commit { channel: AB }];
    assert_eq!(
        lower_spatial_to_pisa(&p, RoundRobin).unwrap_err(),
        Error::Invalid(SpatialError::HorizonRequired(B, AB))
    );
    p.regions[1].allows_horizon = true;
    assert_eq!(
        lower_spatial_to_pisa(&p, RoundRobin).unwrap_err(),
        Error::MemoryLimit
    );
    p.topology.channels[0].capacity = u32::MAX as usize - 2;
    assert_eq!(
        lower_spatial_to_pisa(&p, RoundRobin).unwrap_err(),
        Error::MemoryLimit
    );
    p.topology.channels[0].capacity = 1;
    p.topology.regions[0].local_words = usize::MAX;
    assert_eq!(
        lower_spatial_to_pisa(&p, RoundRobin).unwrap_err(),
        Error::MemoryLimit
    );
    p.topology.regions[0].local_words = 0;
    assert_eq!(
        lower_spatial_to_pisa(&p, RoundRobin).unwrap_err(),
        Error::Invalid(SpatialError::RegisterOutOfBounds(A, 0))
    );
}

#[test]
fn malformed_inputs_never_reach_ram() {
    let mut case = pair(1, 32, &[42]);
    let image = lower_spatial_to_pisa(&case.program, RoundRobin).unwrap();
    case.initial.channels.get_mut(&AB).unwrap().extend([0, 0]);
    assert_eq!(
        run_lowered_forward(&image, &case.initial),
        Err(Error::Invalid(SpatialError::CapacityExceeded(AB)))
    );
    case.initial.registers.get_mut(&B).unwrap().clear();
    assert_eq!(
        run_lowered_forward(&image, &case.initial),
        Err(Error::Invalid(SpatialError::RegisterCount(B)))
    );
    case.initial.registers.remove(&A);
    assert_eq!(
        run_lowered_forward(&image, &case.initial),
        Err(Error::Invalid(SpatialError::StateShape))
    );
}
