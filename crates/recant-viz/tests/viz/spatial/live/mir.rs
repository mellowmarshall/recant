use super::{HOSTILE, issued, networks, strict_live};
use recant_mir::spatial::*;
use recant_viz::VizError;
use recant_viz::spatial_live::mir::capture_mir_spatial;
use recant_viz::spatial_timeline_svg::{ConservationCheck, FlowDirection, RegionOp, TimelineStep};
use recant_viz::spatial_topo_svg::SpatialArch;
use std::collections::BTreeMap;

fn check_steps(steps: &[TimelineStep], program: &SpatialProgram, run: &Execution) {
    use ChannelOp::*;
    let mut ops: BTreeMap<_, _> = program
        .regions
        .iter()
        .map(|r| (r.region, r.ops.iter()))
        .collect();
    assert_eq!(steps.len(), run.schedule.len());
    for (step, owner) in steps.iter().zip(&run.schedule) {
        let event = issued(step);
        assert_eq!(event.region_id, owner.0.to_string());
        let (op, id) = match ops.get_mut(owner).unwrap().next().unwrap() {
            Send { channel, .. } => (RegionOp::Send, Some(channel)),
            Recv { channel, .. } => (RegionOp::Recv, Some(channel)),
            Unrecv { channel, .. } => (RegionOp::Unrecv, Some(channel)),
            Unsend { channel, .. } => (RegionOp::Unsend, Some(channel)),
            Commit { channel } => (RegionOp::Commit, Some(channel)),
            _ => (RegionOp::Compute, None),
        };
        assert_eq!(event.op, op);
        assert_eq!(event.channel_id, id.map(|c| c.0.to_string()));
    }
    for (key, fifo) in &run.state.channels {
        let sample = steps
            .last()
            .unwrap()
            .channel_occupancies
            .iter()
            .find(|o| o.channel_id == key.0.to_string())
            .unwrap();
        assert_eq!(sample.occupancy as usize, fifo.len());
    }
}

#[test]
fn all_mir_schedules_match_both_executions_and_link_costs() {
    let p = networks::diamond();
    let state = SpatialState::zeroed(&p.topology).unwrap();
    for policy in SchedulePolicy::ALL {
        let live = capture_mir_spatial(&p, &state, policy, true).unwrap();
        assert_eq!(live, capture_mir_spatial(&p, &state, policy, true).unwrap());
        assert!(live.restored);
        strict_live(&live, "", "");
        let fwd = exec_forward(&p, &state, policy).unwrap();
        let rev = exec_backward(&p, &fwd.state, policy).unwrap();
        assert_eq!(rev.state, state);
        let (a, b) = live.timeline.steps.split_at(fwd.schedule.len());
        check_steps(a, &p, &fwd);
        check_steps(b, &p.invert().unwrap(), &rev);
        assert!(a.iter().all(|s| s.direction == FlowDirection::Forward));
        assert!(b.iter().all(|s| s.direction == FlowDirection::Reverse));
        assert_eq!(
            live.timeline.conservation,
            ConservationCheck {
                forward_tokens: 4,
                reverse_tokens: 4,
                committed_tokens: 0,
                residual_words: 0,
                residual_pj: 0.0,
                bit_conserved: true,
            }
        );
        if policy == SchedulePolicy::ClockDriven {
            let times: Vec<_> = a.iter().map(|s| s.time_ps as u64).collect();
            assert_eq!(
                times,
                [
                    40, 80, 120, 130, 160, 180, 195, 200, 220, 260, 320, 400, 480
                ]
            );
        }
        let archs = [
            SpatialArch::Pisa,
            SpatialArch::Lal2,
            SpatialArch::Optical,
            SpatialArch::Native,
        ];
        for ((r, node), arch) in p
            .topology
            .regions
            .iter()
            .zip(&live.topology.regions)
            .zip(archs)
        {
            assert_eq!(node.arch, arch);
            assert_eq!(node.name, r.name);
            assert_eq!(node.id, r.id.0.to_string());
            assert_eq!(node.clock_ps, r.clock_period_ps);
            assert_eq!(node.local_words, r.local_words as u64);
        }
        let report = cost::report(&p).unwrap();
        for (edge, ch) in live.topology.channels.iter().zip(&p.topology.channels) {
            let row = report.links.iter().find(|l| l.id == ch.id).unwrap();
            assert_eq!(edge.link.key(), ch.link.name());
            assert_eq!(edge.capacity as usize, ch.capacity);
            assert_eq!(edge.id, ch.id.0.to_string());
            assert_eq!(edge.name, ch.name);
            assert_eq!(edge.src, ch.src.0.to_string());
            assert_eq!(edge.dst, ch.dst.0.to_string());
            assert_eq!(edge.elem_type, format!("u{}", ch.word_bits));
            assert_eq!(edge.pj_per_word.to_bits(), row.pj_per_word.to_bits());
            assert_eq!(edge.eoe_conversions, u32::from(row.conversions_per_word));
            assert!(!edge.has_commit_horizon);
        }
    }
}

#[test]
fn commit_records_only_receipts_and_never_an_inverse() {
    let mut p = networks::pipeline(true);
    let state = SpatialState::zeroed(&p.topology).unwrap();
    let policy = SchedulePolicy::ProducerFirst;
    let live = capture_mir_spatial(&p, &state, policy, true).unwrap();
    strict_live(&live, "", "");
    assert_eq!(
        live,
        capture_mir_spatial(&p, &state, policy, false).unwrap()
    );
    let fwd = exec_forward(&p, &state, policy).unwrap();
    assert_eq!(fwd.committed[&ChannelId(17)], [64, 12]);
    check_steps(&live.timeline.steps, &p, &fwd);
    assert!(!live.restored);
    assert!(live.dashboard_html.contains("COMMIT prevents reversal"));
    assert_eq!(
        live.timeline.conservation,
        ConservationCheck {
            forward_tokens: 6,
            reverse_tokens: 0,
            committed_tokens: 2,
            residual_words: 0,
            residual_pj: 0.0,
            bit_conserved: false,
        }
    );
    assert!(
        live.timeline
            .steps
            .iter()
            .all(|s| s.direction == FlowDirection::Forward)
    );
    assert!(
        live.timeline
            .steps
            .iter()
            .flat_map(|s| &s.region_events)
            .any(|ev| ev.op == RegionOp::SendStall)
    );
    assert_eq!(
        live.topology
            .channels
            .iter()
            .filter(|c| c.has_commit_horizon)
            .count(),
        1
    );
    p.topology.channels.truncate(1);
    p.regions[1].allows_horizon = true;
    p.regions[1].ops = vec![
        ChannelOp::Commit {
            channel: ChannelId(91)
        };
        2
    ];
    p.regions[2].ops.clear();
    p.regions[3].ops.clear();
    let direct = capture_mir_spatial(
        &p,
        &SpatialState::zeroed(&p.topology).unwrap(),
        policy,
        true,
    )
    .unwrap();
    strict_live(&direct, "", "");
    assert!(direct.timeline.conservation.is_zero_residual());
    assert!(!direct.restored);
}

#[test]
fn resident_zero_survives_reversal_and_hostile_names_round_trip() {
    let mut p = networks::pipeline(false);
    p.topology.regions[0].name = HOSTILE.into();
    p.topology.channels[0].name = HOSTILE.into();
    let mut state = SpatialState::zeroed(&p.topology).unwrap();
    state.channels.get_mut(&ChannelId(91)).unwrap().push_back(0);
    let policy = SchedulePolicy::ConsumerFirst;
    let live = capture_mir_spatial(&p, &state, policy, true).unwrap();
    strict_live(&live, "", "");
    assert!(
        live.topology_svg
            .contains(&recant_viz::markup::escape(HOSTILE))
    );
    assert!(live.summary_json.contains(r#"\u003cscript\u003e"#));
    assert!(live.restored);
    assert_eq!(live.timeline.conservation.residual_words, 1);
    assert!(!live.timeline.conservation.is_zero_residual());
    let fwd = exec_forward(&p, &state, policy).unwrap();
    let forward_only = capture_mir_spatial(&p, &state, policy, false).unwrap();
    assert!(!forward_only.restored);
    check_steps(&forward_only.timeline.steps, &p, &fwd);
    assert_eq!(forward_only.timeline.conservation.reverse_tokens, 0);
    assert_eq!(forward_only.timeline.conservation.committed_tokens, 0);
}

#[test]
fn reverse_channel_ops_are_rejected_before_forward_execution() {
    let mut p = networks::diamond();
    let state = SpatialState::zeroed(&p.topology).unwrap();
    let policy = SchedulePolicy::RoundRobin;
    let rejects = |program: &SpatialProgram, initial: &SpatialState| {
        for roundtrip in [false, true] {
            assert!(matches!(
                capture_mir_spatial(program, initial, policy, roundtrip),
                Err(VizError::InvalidParameter { field: "spatial.mir", detail })
                    if detail.contains("reverse channel")
            ));
        }
    };
    let end = exec_forward(&p, &state, policy).unwrap().state;
    rejects(&p.invert().unwrap(), &end);

    let channel = ChannelId(63);
    let send = p.regions[2].ops[2];
    p.regions[2].ops[2] = ChannelOp::Unsend { channel, reg: 1 };
    rejects(&p, &state);
    p.regions[3].ops[1] = ChannelOp::Unrecv { channel, reg: 1 };
    wf::check(&p).unwrap();
    exec_forward(&p, &state, policy).unwrap();
    rejects(&p, &state);
    p.regions[2].ops[2] = send;
    rejects(&p, &state);
}

#[test]
fn malformed_program_deadlock_and_execution_guards_fail_closed() {
    let mut p = networks::pipeline(false);
    let mut state = SpatialState::zeroed(&p.topology).unwrap();
    let policy = SchedulePolicy::RoundRobin;
    let rejects = |program: &SpatialProgram, state: &SpatialState, expected: &str| {
        let err = capture_mir_spatial(program, state, policy, true).unwrap_err();
        assert!(err.to_string().contains(expected), "{err}");
    };
    state.registers.get_mut(&RegionId(7)).unwrap()[0] = 1;
    rejects(&p, &state, "NonZeroTarget");
    p.topology.channels[0].src = RegionId(19);
    rejects(&p, &state, "WrongProducer");
    p.topology.channels[0].src = RegionId(41);
    p.topology.channels[2].dst = RegionId(41);
    let receives = std::mem::take(&mut p.regions[3].ops);
    p.regions[0].ops.splice(0..0, receives);
    rejects(&p, &state, "Deadlock");
    p.regions[0].ops = vec![ChannelOp::AddImm { reg: 0, imm: 1 }; 4097];
    assert!(matches!(
        capture_mir_spatial(&p, &state, policy, false),
        Err(VizError::TooManyPoints { .. })
    ));
}
