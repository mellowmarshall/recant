use super::{HOSTILE, issued, networks, strict_live};
use recant_emu::spatial_cluster::{IslandAction::*, *};
use recant_viz::VizError;
use recant_viz::spatial_live::emu::{ClusterPolicy, capture_emu_cluster};
use recant_viz::spatial_timeline_svg::{FlowDirection, RegionOp, TimelineStep};
use recant_viz::spatial_topo_svg::SpatialArch;
use std::collections::BTreeMap;

/// A drained network's inverse has the same ready set as forward transport on
/// transposed links with reversed local order. The emulator breaks all ties.
fn inverse_schedule(spec: &SpatialClusterSpec, policy: ClusterPolicy) -> Vec<IslandId> {
    let mut dual = spec.clone();
    for channel in &mut dual.channels {
        std::mem::swap(&mut channel.src, &mut channel.dst);
    }
    for island in &mut dual.islands {
        island.actions.reverse();
        for op in &mut island.actions {
            *op = match *op {
                Send { channel, reg } => Recv { channel, reg },
                Recv { channel, reg } => Send { channel, reg },
                _ => RunPisa { steps: 0 },
            };
        }
    }
    exec_forward(&dual, policy).unwrap().schedule().to_vec()
}

fn check_diamond(
    steps: &[TimelineStep],
    order: &[IslandId],
    spec: &SpatialClusterSpec,
    dir: FlowDirection,
) {
    let mut ops = BTreeMap::new();
    for island in &spec.islands {
        let mut local = island.actions.clone();
        if dir == FlowDirection::Forward {
            local.reverse();
        }
        ops.insert(island.id, local);
    }
    let mut steps = steps.iter();
    for id in order {
        let action = ops.get_mut(id).unwrap().pop().unwrap();
        let (op, channel, count) = match (action, dir) {
            (Send { channel, .. }, FlowDirection::Forward) => (RegionOp::Send, Some(channel), 1),
            (Send { channel, .. }, FlowDirection::Reverse) => (RegionOp::Unsend, Some(channel), 1),
            (Recv { channel, .. }, FlowDirection::Forward) => (RegionOp::Recv, Some(channel), 1),
            (Recv { channel, .. }, FlowDirection::Reverse) => (RegionOp::Unrecv, Some(channel), 1),
            (RunUntilHalt, _) if id.0 == 83 => (RegionOp::Compute, None, 2),
            (RunPisa { steps }, _) => (RegionOp::Compute, None, steps),
            (RunUntilHalt | RunPisaSegment { .. }, _) => (RegionOp::Compute, None, 1),
            _ => panic!("unexpected action"),
        };
        for _ in 0..count {
            let step = steps.next().unwrap();
            let ev = issued(step);
            assert_eq!(step.direction, dir);
            assert_eq!(ev.region_id, id.0.to_string());
            assert_eq!(ev.op, op);
            assert_eq!(ev.channel_id, channel.map(|c| c.0.to_string()));
        }
    }
    assert!(steps.next().is_none());
}

#[test]
fn real_profile_and_both_schedules_match_every_tick_for_all_policies() {
    let spec = networks::cluster();
    for policy in ClusterPolicy::ALL {
        let run = exec_forward(&spec, policy).unwrap();
        let profile = run.profile();
        let live = capture_emu_cluster(&spec, policy, true).unwrap();
        assert_eq!(live, capture_emu_cluster(&spec, policy, true).unwrap());
        assert_eq!(live.flamegraph_svg, profile.to_flamegraph_svg());
        assert!(live.flamegraph_svg.contains("proc:merge;compute;EXCH"));
        assert!(live.flamegraph_svg.contains("channel:biased(serdes);send"));
        let cap = &live.capture;
        strict_live(cap, &live.flamegraph_svg, &profile.to_json());
        assert!(cap.restored);
        assert_eq!(
            exec_backward(&run, policy).unwrap(),
            ClusterState::initial(&spec).unwrap()
        );
        assert_eq!(
            cap.topology
                .regions
                .iter()
                .map(|r| r.arch)
                .collect::<Vec<_>>(),
            [
                SpatialArch::Lal2,
                SpatialArch::S2Lal,
                SpatialArch::Optical,
                SpatialArch::Rtwo
            ]
        );
        for (edge, ch) in cap.topology.channels.iter().zip(&spec.channels) {
            assert_eq!(edge.name, ch.name);
            assert_eq!(edge.link.key(), ch.link.name());
            assert_eq!(edge.elem_type, "u8");
            assert_eq!(edge.id, ch.id.0.to_string());
            assert_eq!(edge.capacity as usize, ch.capacity);
        }
        assert_eq!(profile.total_steps(), 7);
        let sends: u64 = profile.links.values().map(|l| l.sends).sum();
        let receives: u64 = profile.links.values().map(|l| l.receives).sum();
        let ticks = (profile.total_steps() + sends + receives) as usize;
        let (a, b) = cap.timeline.steps.split_at(ticks);
        assert_eq!(b.len(), ticks);
        check_diamond(a, run.schedule(), &spec, FlowDirection::Forward);
        check_diamond(
            b,
            &inverse_schedule(&spec, policy),
            &spec,
            FlowDirection::Reverse,
        );
        assert_eq!(
            a.last().unwrap().time_ps,
            profile.islands.values().map(|r| r.finish_ps).max().unwrap() as f64
        );
        let c = cap.timeline.conservation;
        assert!(c.is_zero_residual());
        assert_eq!(
            (c.forward_tokens, c.reverse_tokens, c.committed_tokens),
            (sends, sends, 0)
        );
    }
}

#[test]
fn island_channel_and_procedure_names_are_inert() {
    let mut spec = networks::cluster();
    spec.islands[0].name = HOSTILE.into();
    spec.islands[0].procedures[0].name = HOSTILE.into();
    spec.channels[0].name = HOSTILE.into();
    let policy = ClusterPolicy::RoundRobin;
    let live = capture_emu_cluster(&spec, policy, true).unwrap();
    let run = exec_forward(&spec, policy).unwrap();
    strict_live(
        &live.capture,
        &live.flamegraph_svg,
        &run.profile().to_json(),
    );
    for prefix in ["island:", "channel:", "proc:"] {
        assert!(
            live.flamegraph_svg
                .contains(&format!("{prefix}&lt;/template&gt;&lt;script&gt;"))
        );
        assert!(live.capture.summary_json.contains(&format!(
            r#"{prefix}\u003c/template\u003e\u003cscript\u003e"#
        )));
    }
    assert!(live.flamegraph_svg.contains("a&amp;b&quot;c&apos;d"));
}

#[test]
fn procedure_names_must_be_printable_xml() {
    let mut spec = networks::cluster();
    for ch in ['\0', '\u{85}', '\u{fffe}', '\u{ffff}'] {
        spec.islands[3].procedures[0].name = format!("merge{ch}");
        assert!(matches!(
            capture_emu_cluster(&spec, ClusterPolicy::RoundRobin, true),
            Err(VizError::InvalidParameter {
                field: "procedure.name",
                ..
            })
        ));
    }
}

#[test]
fn guaranteed_ticks_are_bounded_before_pisa_execution() {
    let mut spec = networks::cluster();
    let policy = ClusterPolicy::RoundRobin;
    for (roundtrip, steps, count) in [(false, 2045, 4098), (true, 1021, 4100)] {
        spec.islands[0].actions[0] = RunPisa { steps };
        spec.islands[1].actions[1] = RunPisa { steps };
        assert_eq!(
            capture_emu_cluster(&spec, policy, roundtrip).unwrap_err(),
            VizError::TooManyPoints { count, limit: 4096 }
        );
        spec.islands[0].actions[0] = RunPisa { steps: steps - 2 };
        let err = capture_emu_cluster(&spec, policy, roundtrip).unwrap_err();
        assert!(err.to_string().contains("THalt"), "{err}");
    }
}

#[test]
fn in_flight_word_and_commit_have_distinct_outcomes() {
    let mut spec = networks::cluster();
    let policy = ClusterPolicy::HighestChannelFirst;
    spec.islands[3].actions.clear();
    let forward = capture_emu_cluster(&spec, policy, false).unwrap();
    assert!(!forward.capture.restored);
    assert_eq!(forward.capture.timeline.conservation.residual_words, 2);
    let roundtrip = capture_emu_cluster(&spec, policy, true).unwrap();
    assert!(roundtrip.capture.restored);
    assert!(roundtrip.capture.timeline.conservation.is_zero_residual());
    let sink = &mut spec.islands[3];
    sink.allows_horizon = true;
    sink.actions.push(Commit {
        channel: ChannelId(17),
    });
    let live = capture_emu_cluster(&spec, policy, true).unwrap();
    let run = exec_forward(&spec, policy).unwrap();
    strict_live(
        &live.capture,
        &live.flamegraph_svg,
        &run.profile().to_json(),
    );
    assert!(!live.capture.restored);
    let c = live.capture.timeline.conservation;
    assert_eq!(
        (c.reverse_tokens, c.committed_tokens, c.residual_words),
        (0, 1, 1)
    );
    assert!(!c.is_zero_residual());
    assert!(
        live.capture
            .timeline
            .steps
            .iter()
            .all(|s| s.direction == FlowDirection::Forward)
    );
}

#[test]
fn invalid_cluster_deadlock_and_pisa_traps_return_errors() {
    let mut spec = networks::cluster();
    let rejects = |spec: &SpatialClusterSpec, expected: &str| {
        let err = capture_emu_cluster(spec, ClusterPolicy::RoundRobin, true).unwrap_err();
        assert!(err.to_string().contains(expected), "{err}");
    };
    spec.channels[0].capacity = 0;
    rejects(&spec, "ZeroCapacity");
    spec.channels[0].capacity = 1;
    spec.islands[0].actions[0] = RunPisa { steps: 3 };
    rejects(&spec, "THalt");
    spec.islands[0].actions.clear();
    rejects(&spec, "Deadlock");
    spec.islands[1].actions[0] = Commit {
        channel: ChannelId(91),
    };
    rejects(&spec, "HorizonRequired");
}
