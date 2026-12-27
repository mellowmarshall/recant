use super::networks;

use recant_emu::spatial_cluster::*;
use recant_emu::spatial_debug::*;

const LIMIT: usize = 256;

fn horizon() -> SpatialClusterSpec {
    let mut spec = networks::linear();
    let sink = &mut spec.islands[1];
    sink.allows_horizon = true;
    sink.actions[0] = IslandAction::Commit {
        channel: ChannelId(1),
    };
    sink.initial_regs[1] = 12;
    spec
}

/// Build an independent, single-step timeline, then compare both ends of
/// every legal rewind against it, including zero-length and full rewinds.
fn verify(spec: &SpatialClusterSpec, policy: SchedulePolicy) -> Result<usize, ClusterError> {
    let mut oracle = Session::new(spec, policy)?;
    let mut checkpoints = vec![oracle.snapshot()];
    let mut floors = vec![0];
    let mut floor = 0;
    for _ in 0..LIMIT {
        let stop = oracle.step_forward(1)?;
        assert_eq!(stop.tick, checkpoints.len());
        if stop.reason == StopReason::HorizonFence {
            floor = stop.tick;
        }
        checkpoints.push(oracle.snapshot());
        floors.push(floor);
        if stop.reason == StopReason::Halted {
            break;
        }
    }
    assert!(
        checkpoints
            .last()
            .unwrap()
            .islands
            .values()
            .all(|i| i.halted)
    );
    assert_eq!(oracle.state(), exec_forward(spec, policy)?.state());
    let mut pairs = 0;
    for (a, expected) in checkpoints.iter().enumerate() {
        let mut session = Session::new(spec, policy)?;
        while session.tick() < a {
            let start = session.tick();
            session.step_forward(a - start)?;
            assert!(session.tick() > start);
        }
        assert_eq!(&session.snapshot(), expected);
        for b in 0..=a - floors[a] {
            session.step_backward(b)?;
            assert_eq!(session.snapshot(), checkpoints[a - b], "undo ({a}, {b})");
            session.step_forward(b)?;
            assert_eq!(&session.snapshot(), expected, "replay ({a}, {b})");
            pairs += 1;
        }
    }
    Ok(pairs)
}

fn record(session: &Session<'_>, report: &mut DebugReport, at: &mut ClusterSnapshot, stop: Stop) {
    let next = session.snapshot();
    report.record(at, stop, &next);
    *at = next;
}

fn script(
    name: &str,
    spec: &SpatialClusterSpec,
    policy: SchedulePolicy,
) -> Result<DebugReport, ClusterError> {
    let mut session = Session::new(spec, policy)?;
    let mut report = DebugReport::new(name, policy);
    let initial = session.snapshot();
    let mut at = initial.clone();
    let transfer = session.watch(Watch::ChannelTransfer {
        channel: 1,
        word: None,
    });
    session.watch(Watch::CommitHorizon { channel: None });
    let stop = session.run_until(LIMIT)?;
    assert!(matches!(stop.reason, StopReason::Hit(_)));
    record(&session, &mut report, &mut at, stop);
    let checkpoint = at.clone();
    assert_eq!(at.channels[&ChannelId(1)].fifo.len, 1);

    session.set_enabled(transfer, false);
    let stop = session.step_backward(2)?;
    record(&session, &mut report, &mut at, stop);
    assert_eq!(at.tick + 2, checkpoint.tick);
    session.set_enabled(transfer, true);
    let stop = session.step_forward(2)?;
    record(&session, &mut report, &mut at, stop);
    assert_eq!(at, checkpoint);

    session.set_enabled(transfer, false);
    let stop = session.run_until(LIMIT)?;
    let committed = matches!(stop.reason, StopReason::Hit(_));
    record(&session, &mut report, &mut at, stop);
    let fence = at.clone();
    if committed {
        assert!(at.channels[&ChannelId(1)].committed());
        let stop = session.step_backward(1)?;
        assert_eq!(stop.reason, StopReason::HorizonFence);
        record(&session, &mut report, &mut at, stop);
        assert_eq!(at, fence);
        let stop = session.run_until(LIMIT)?;
        record(&session, &mut report, &mut at, stop);
    }
    assert_eq!(report.legs.last().unwrap().stop.reason, StopReason::Halted);
    assert_eq!(session.state(), exec_forward(spec, policy)?.state());
    let stop = session.reverse_until(LIMIT)?;
    if committed {
        assert_eq!(stop.reason, StopReason::HorizonFence);
        assert_eq!(session.snapshot(), fence);
    } else {
        assert_eq!(stop.reason, StopReason::ReachedStart);
        assert_eq!(session.snapshot(), initial);
        assert_eq!(session.state(), &ClusterState::initial(spec)?);
    }
    record(&session, &mut report, &mut at, stop);
    Ok(report)
}

pub fn run() -> Result<Vec<(DebugReport, usize)>, ClusterError> {
    let mut runs = Vec::new();
    for (name, spec) in [
        ("Linear", networks::linear()),
        ("Diamond", networks::diamond()),
        ("Heterogeneous", networks::pipeline()),
        ("Commit horizon", horizon()),
    ] {
        for policy in SchedulePolicy::ALL {
            let pairs = verify(&spec, policy)?;
            runs.push((script(name, &spec, policy)?, pairs));
        }
    }
    Ok(runs)
}
