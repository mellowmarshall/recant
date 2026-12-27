use super::*;
use ClusterError::*;
use recant_emu::machine::Trap;

fn reject(spec: &SpatialClusterSpec, error: ClusterError) {
    assert_eq!(validate_cluster(spec), Err(error.clone()));
    assert_eq!(exec_forward(spec, RR).unwrap_err(), error);
}

#[test]
fn rejects_bad_topology_before_execution() {
    reject(&SpatialClusterSpec::default(), EmptyCluster);
    let base = pair(vec![send(1)], vec![recv(1)]);
    let mut spec = base.clone();
    spec.islands.push(spec.islands[0].clone());
    reject(&spec, DuplicateIsland(A));
    spec.islands[2].id = IslandId(3);
    reject(&spec, DuplicateIslandName("i10".into()));
    let mut spec = base.clone();
    spec.channels.push(spec.channels[0].clone());
    reject(&spec, DuplicateChannel(AB));
    spec.channels[1].id = ChannelId(1);
    reject(&spec, DuplicateChannelName("bus".into()));
    let mut spec = base.clone();
    spec.islands[0].clock_period_ps = 0;
    reject(&spec, ZeroClock(A));
    let mut spec = base;
    spec.channels[0].capacity = 0;
    reject(&spec, ZeroCapacity(AB));
    spec.channels[0].capacity = usize::MAX;
    assert_eq!(exec_forward(&spec, RR).unwrap_err(), CapacityExceeded(AB));
    spec.channels[0].capacity = 1;
    for width in [0, 33, u8::MAX] {
        spec.channels[0].word_bits = width;
        reject(&spec, InvalidWidth(AB));
    }
    spec.channels[0].word_bits = 1;
    spec.channels[0].dst = A;
    reject(&spec, SelfLoop(AB));
    spec.channels[0].dst = IslandId(123);
    reject(&spec, UnknownIsland(IslandId(123)));
    spec.channels.clear();
    reject(&spec, UnknownChannel(AB));
}

#[test]
fn rejects_wrong_owners_horizons_and_invalid_registers() {
    let commit = Commit { channel: AB };
    reject(&pair(vec![], vec![commit]), HorizonRequired(B));
    reject(&pair(vec![recv(1)], vec![]), WrongEndpoint(A, AB));
    reject(&pair(vec![], vec![send(1)]), WrongEndpoint(B, AB));
    reject(&pair(vec![commit], vec![]), WrongEndpoint(A, AB));
    for reg in [0, 32, usize::MAX] {
        reject(&pair(vec![send(reg)], vec![]), InvalidRegister(A, reg));
        reject(&pair(vec![], vec![recv(reg)]), InvalidRegister(B, reg));
    }
    let mut spec = pair(vec![], vec![]);
    spec.islands[0].initial_regs[0] = 1;
    reject(&spec, InvalidImage(A));
    for (source, trap) in [
        ("ADDI r0, 1", Trap::TZero),
        ("SWAP r1, r0", Trap::TZero),
        (".regs 2\nNEG r2", Trap::TReg),
        ("BURN r2", Trap::THorizon),
        ("IN_EXCH r2", Trap::THorizon),
        ("OUT_COMMIT r2", Trap::THorizon),
    ] {
        spec.islands[0] = island(A, source, vec![RunUntilHalt]);
        spec.islands[0].allows_horizon = true;
        reject(&spec, Pisa(A, 0, trap));
    }
    for source in [".dir bwd", ".input 5"] {
        assert_eq!(
            IslandSpec::from_program(
                A,
                "a",
                ProfileArch::Pisa,
                1,
                assemble(source).unwrap(),
                vec![]
            ),
            Err(InvalidImage(A))
        );
    }
}

#[test]
fn detects_wait_cycles_and_exhausted_credits() {
    let ba = ChannelId(22);
    let mut cycle = pair(
        vec![
            Recv {
                channel: ba,
                reg: 1,
            },
            send(1),
        ],
        vec![
            recv(1),
            Send {
                channel: ba,
                reg: 1,
            },
        ],
    );
    cycle.channels.push(ClusterChannelSpec {
        id: ba,
        name: "feedback".into(),
        src: B,
        dst: A,
        ..cycle.channels[0].clone()
    });
    for spec in [
        cycle,
        pair(vec![send(1), send(2)], vec![]),
        pair(vec![], vec![recv(1)]),
    ] {
        validate_cluster(&spec).unwrap();
        for policy in SchedulePolicy::ALL {
            assert_eq!(exec_forward(&spec, policy).unwrap_err(), Deadlock);
        }
    }
}

#[test]
fn move_guards_protect_live_bits_and_park_flags() {
    let mut spec = pair(vec![send(1)], vec![recv(2)]);
    spec.channels[0].word_bits = 1;
    spec.islands[0].initial_regs[1] = 2;
    assert_eq!(exec_forward(&spec, RR).unwrap_err(), WordTooWide(AB, 2));
    spec.islands[0].initial_regs[1] = 1;
    spec.islands[1].initial_regs[2] = 1;
    assert_eq!(exec_forward(&spec, RR).unwrap_err(), NonZeroTarget(B, 2));
    spec.islands[1].initial_regs[2] = 0;
    spec.islands[1].initial_park[2] = PEAK;
    assert_eq!(exec_forward(&spec, RR).unwrap_err(), ParkedRegister(B, 2));
    spec.islands[1].initial_park[2] = 0;
    spec.islands[0].initial_park[1] = PEAK;
    assert_eq!(exec_forward(&spec, RR).unwrap_err(), ParkedRegister(A, 1));
    spec.islands[0].initial_park[1] = 0;
    assert_eq!(round_trip(&spec).state().machines[&B].regs[2], 1);
}

#[test]
fn bounded_segments_surface_native_traps_and_runaway_code() {
    let mut spec = pair(vec![], vec![]);
    for (source, op, trap) in [
        ("HALT", RunPisa { steps: 1 }, Trap::THalt),
        (".mem 0\nEXCH r1, [r0]", RunUntilHalt, Trap::TMem),
        (
            ".word 0xffffffff",
            RunPisaSegment { max_steps: 2 },
            Trap::TDecode,
        ),
        ("", RunUntilHalt, Trap::TPc),
    ] {
        spec.islands[0] = island(A, source, vec![op]);
        assert_eq!(exec_forward(&spec, RR).unwrap_err(), Pisa(A, 0, trap));
    }
    spec.islands[0] = island(
        A,
        ".br -1\nagain: CBRA back\nback: BRA again",
        vec![RunUntilHalt],
    );
    assert_eq!(exec_forward(&spec, RR).unwrap_err(), StepLimit(A));
}
