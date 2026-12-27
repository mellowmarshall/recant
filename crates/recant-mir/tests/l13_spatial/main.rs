#![doc = "Law L13 network fixtures and independent observable checks."]

mod costs;
mod execution;
mod validation;

use recant_mir::spatial::{ChannelOp::*, LinkKind::*, SchedulePolicy::*, SpatialError::*, *};
use recant_mir::target::TargetArch::{self, *};

const A: RegionId = RegionId(37);
const B: RegionId = RegionId(11);
const C: RegionId = RegionId(73);
const D: RegionId = RegionId(5);
const AB: ChannelId = ChannelId(17);

fn region(id: RegionId, name: &str, arch: TargetArch, period: u64) -> RegionSpec {
    RegionSpec {
        id,
        name: name.into(),
        arch,
        clock_period_ps: period,
        local_words: 4,
    }
}

fn channel(id: ChannelId, src: RegionId, dst: RegionId, link: LinkKind) -> ChannelSpec {
    ChannelSpec {
        id,
        name: format!("stream-{}", id.0),
        word_bits: 32,
        capacity: 1,
        src,
        dst,
        link,
    }
}

fn trace(region: RegionId, ops: Vec<ChannelOp>) -> RegionProgram {
    RegionProgram {
        region,
        allows_horizon: false,
        ops,
    }
}

fn send(channel: ChannelId, reg: usize) -> ChannelOp {
    Send { channel, reg }
}

fn recv(channel: ChannelId, reg: usize) -> ChannelOp {
    Recv { channel, reg }
}

fn pair() -> SpatialProgram {
    SpatialProgram {
        topology: SpatialTopology {
            regions: vec![
                region(A, "source", Adiabatic2Lal, 101),
                region(B, "sink", OpticalMzi, 107),
            ],
            channels: vec![channel(AB, A, B, OpticalWdm)],
        },
        regions: vec![trace(A, vec![send(AB, 0)]), trace(B, vec![recv(AB, 0)])],
    }
}

fn initial(p: &SpatialProgram, input: &[u32]) -> SpatialState {
    let mut state = SpatialState::zeroed(&p.topology).unwrap();
    state.registers.get_mut(&A).unwrap()[..input.len()].copy_from_slice(input);
    state
}

fn round_trip(p: &SpatialProgram, start: &SpatialState) -> Execution {
    let inverse = p.invert().unwrap();
    assert_eq!(&inverse.invert().unwrap(), p);
    let run = verify_schedule_invariance(p, start).unwrap();
    let undo = verify_schedule_invariance(&inverse, &run.state).unwrap();
    assert_eq!(&undo.state, start);
    for policy in SchedulePolicy::ALL {
        let end = exec_forward(p, start, policy).unwrap();
        assert_eq!(end.state, run.state);
        assert_eq!(end.transfers, run.transfers);
        assert!(end.committed.is_empty());
        for back in SchedulePolicy::ALL {
            let restored = exec_backward(p, &end.state, back).unwrap();
            assert_eq!(&restored.state, start);
            assert_eq!(restored.transfers, undo.transfers);
        }
    }
    run
}
