use super::*;

#[test]
fn exact_inverse_reverses_instruction_order_and_handles_large_rotations() {
    let mut p = pair();
    p.regions[0].ops = vec![
        AddImm { reg: 0, imm: 7 },
        RotlImm { reg: 0, bits: 37 },
        SwapReg { a: 0, b: 2 },
        XorReg { dst: 2, src: 1 },
        send(AB, 2),
    ];
    let inv = p.invert().unwrap();
    assert_eq!(
        inv.regions[0].ops,
        [
            Unsend {
                channel: AB,
                reg: 2
            },
            XorReg { dst: 2, src: 1 },
            SwapReg { a: 0, b: 2 },
            RotlImm {
                reg: 0,
                bits: 37u32.wrapping_neg()
            },
            AddImm {
                reg: 0,
                imm: 7u32.wrapping_neg()
            },
        ]
    );
    assert_eq!(
        inv.regions[1].ops,
        [Unrecv {
            channel: AB,
            reg: 0
        }]
    );
    let run = round_trip(&p, &initial(&p, &[u32::MAX, 9, 13]));
    assert_eq!(run.state.registers[&A], [13, 9, 0, 0]);
    assert_eq!(run.state.registers[&B], [201, 0, 0, 0]);
    assert_eq!(run.transfers[&AB], [201]);
    assert!(run.state.channels[&AB].is_empty());
}

#[test]
fn two_stage_backpressure_preserves_fifo_order_under_each_policy() {
    let mut p = pair();
    p.regions[0].ops = (0..4).map(|i| send(AB, i)).collect();
    p.regions[1].ops = (0..4).map(|i| recv(AB, i)).collect();
    let input = [0x80000000, 0, 29, u32::MAX];
    for capacity in [1, 2, 4, usize::MAX] {
        p.topology.channels[0].capacity = capacity;
        let start = initial(&p, &input);
        let run = round_trip(&p, &start);
        assert_eq!(run.state.registers[&A], [0; 4]);
        assert_eq!(run.state.registers[&B], input);
        assert!(run.state.channels[&AB].is_empty());
        assert_eq!(run.transfers[&AB], input);
        let undo = exec_backward(&p, &run.state, ProducerFirst).unwrap();
        assert_eq!(undo.transfers[&AB], [u32::MAX, 29, 0, 0x80000000]);
        let eager = exec_forward(&p, &start, ProducerFirst).unwrap();
        let drain = exec_forward(&p, &start, ConsumerFirst).unwrap();
        assert_eq!(drain.schedule, [A, B, A, B, A, B, A, B]);
        if capacity == 2 {
            assert_eq!(eager.schedule, [A, A, B, A, B, A, B, B]);
        }
        if capacity == 1 {
            assert_eq!(eager.schedule, drain.schedule);
        }
    }
}

#[test]
fn three_stage_diamond_rejoins_two_independent_streams() {
    let mut p = pair();
    p.topology.regions[1].clock_period_ps = 307;
    let (ac, bd, cd) = (ChannelId(3), ChannelId(4), ChannelId(5));
    p.topology.regions.extend([
        region(C, "right", PisaT, 109),
        region(D, "join", Adiabatic2Lal, 113),
    ]);
    p.topology.channels.extend([
        channel(ac, A, C, SyncWire),
        channel(bd, B, D, HybridBond),
        channel(cd, C, D, SerDes),
    ]);
    p.regions = vec![
        trace(A, vec![send(AB, 0), send(ac, 1)]),
        trace(B, vec![recv(AB, 0), AddImm { reg: 0, imm: 3 }, send(bd, 0)]),
        trace(
            C,
            vec![recv(ac, 1), RotlImm { reg: 1, bits: 4 }, send(cd, 1)],
        ),
        trace(D, vec![recv(cd, 0), recv(bd, 1), XorReg { dst: 0, src: 1 }]),
    ];
    let start = initial(&p, &[5, 3]);
    let run = round_trip(&p, &start);
    assert_eq!(run.state.registers[&D], [56, 8, 0, 0]);
    for (ch, word) in [(AB, 5), (ac, 3), (bd, 8), (cd, 48)] {
        assert_eq!(run.transfers[&ch], [word]);
        assert!(run.state.channels[&ch].is_empty());
    }
    let issue = |policy| exec_forward(&p, &start, policy).unwrap().schedule;
    assert_ne!(issue(ProducerFirst), issue(ConsumerFirst));
    assert_ne!(issue(RoundRobin), issue(ClockDriven));
}

#[test]
fn four_stage_prime_clock_pipeline_uses_distinct_islands() {
    let bc = ChannelId(21);
    let cd = ChannelId(22);
    let topology = SpatialTopology {
        regions: vec![
            region(A, "2lal", Adiabatic2Lal, 101),
            region(B, "optical", OpticalMzi, 103),
            region(C, "s2lal", TargetArch::parse("s2lal").unwrap(), 107),
            region(D, "rtwo", PisaT, 109),
        ],
        channels: vec![
            channel(AB, A, B, OpticalWdm),
            channel(bc, B, C, OpticalWdm),
            channel(cd, C, D, SerDes),
        ],
    };
    let mut p = SpatialProgram {
        topology,
        regions: vec![
            trace(A, vec![]),
            trace(B, vec![]),
            trace(C, vec![]),
            trace(D, vec![]),
        ],
    };
    for i in 0..4 {
        p.regions[0]
            .ops
            .extend([AddImm { reg: i, imm: 1 }, send(AB, i)]);
        p.regions[1]
            .ops
            .extend([recv(AB, 0), RotlImm { reg: 0, bits: 3 }, send(bc, 0)]);
        p.regions[2]
            .ops
            .extend([recv(bc, 1), SwapReg { a: 0, b: 1 }, send(cd, 0)]);
        p.regions[3].ops.push(recv(cd, i));
    }
    let start = initial(&p, &[u32::MAX, 4, 0x80000000, 1]);
    let run = round_trip(&p, &start);
    assert_eq!(run.transfers[&AB], [0, 5, 0x80000001, 2]);
    assert_eq!(run.transfers[&bc], [0, 40, 12, 16]);
    assert_eq!(run.transfers[&cd], [0, 40, 12, 16]);
    assert_eq!(run.state.registers[&D], [0, 40, 12, 16]);
    assert!(run.state.channels.values().all(|q| q.is_empty()));
}

#[test]
fn clock_driven_uses_the_next_edge_instead_of_accumulating_stale_ticks() {
    let mut p = pair();
    p.topology.regions[0].clock_period_ps = 7;
    p.topology.regions[1].clock_period_ps = 3;
    let add = AddImm { reg: 1, imm: 1 };
    p.regions[0].ops.extend([add, add]);
    p.regions[1].ops.extend([add, add]);
    let run = exec_forward(&p, &initial(&p, &[11]), ClockDriven).unwrap();
    assert_eq!(run.schedule, [A, B, B, A, B, A]);
    p.topology.regions[0].clock_period_ps = u64::MAX;
    let run = exec_forward(&p, &initial(&p, &[11]), ClockDriven).unwrap();
    assert_eq!(run.schedule, [A, B, B, B, A, A]);
}

#[test]
fn resident_tokens_survive_the_inverse_in_the_same_order() {
    let mut p = pair();
    p.topology.channels[0].capacity = 3;
    for count in 1..=3 {
        let mut start = initial(&p, &[47]);
        let words = [7, 8, 9];
        start.channels.get_mut(&AB).unwrap().extend(&words[..count]);
        let run = round_trip(&p, &start);
        assert_eq!(run.transfers[&AB], [7]);
        let mut expected = words[1..count].to_vec();
        expected.push(47);
        assert_eq!(run.state.channels[&AB], expected);
    }
}

#[test]
fn commitment_moves_only_the_selected_head_to_the_horizon() {
    let mut p = pair();
    p.regions[0].ops.push(send(AB, 1));
    p.regions[1].ops.insert(0, Commit { channel: AB });
    p.regions[1].allows_horizon = true;
    p.topology.channels[0].capacity = 2;
    let run = verify_schedule_invariance(&p, &initial(&p, &[47, 59])).unwrap();
    assert_eq!(run.committed[&AB], [47]);
    assert_eq!(run.transfers[&AB], [47, 59]);
    assert_eq!(run.state.registers[&B][0], 59);
    assert!(run.state.channels[&AB].is_empty());
    assert_eq!(p.invert(), Err(IrreversibleCommit(AB)));
    assert_eq!(
        exec_backward(&p, &run.state, RoundRobin),
        Err(IrreversibleCommit(AB))
    );
}
