#![doc = "Differential timed spatial execution, checkpoint and report contracts."]

use crate::spatial_fabric_report::strict_json::parse_strict;
use recant_engine::gals_exec::Dir;
use recant_engine::hetero_bridge::IslandTech;
use recant_engine::spatial_bridge::{
    SpatialBridgeError::Mir, cases::*, execute_and_verify_mir_parity as run,
    lower_mir_to_fabric as lower, report,
};
use recant_engine::spatial_fabric::{SpatialFabricError, SpatialLinkKind};
use recant_mir::spatial::{
    ChannelId,
    ChannelOp::*,
    LinkKind::{self, *},
    RegionId, SchedulePolicy,
    SpatialError::*,
    SpatialState, exec_forward,
};
use recant_mir::target::TargetArch::{self, *};

const RATIOS: [(u64, u64); 5] = [(1, 1), (1, 3), (2, 3), (5, 7), (13, 29)];

#[test]
fn bounded_backpressure_and_reversal() {
    for link in LinkKind::ALL {
        for depth in 1..=4 {
            let (p, s) = linear(link, depth, false).unwrap();
            let expected = exec_forward(&p, &s, SchedulePolicy::RoundRobin).unwrap();
            let mut network = lower(&p).unwrap();
            let baseline = network.execute_and_verify(&s).unwrap();
            assert!(baseline.forward.total_send_stalls > 0);
            assert_eq!(baseline.forward.links[0].traffic.max_occupancy, depth);
            for (a, b) in RATIOS {
                network.override_clock_periods(&[a, b]).unwrap();
                let r = network.execute_and_verify(&s).unwrap();
                assert_eq!(r.state, expected.state);
                assert_eq!(r.transfers, expected.transfers);
                assert_eq!(r.restored, s);
                assert_eq!(r.backward.direction, Dir::Backward);
                assert_eq!(r.forward.internal_words, 8);
                assert_eq!(r.backward.internal_words, 8);
                assert_eq!(
                    r.forward.total_send_stalls,
                    r.forward.islands[0].ticks.send_stalls
                );
                assert_eq!(
                    r.forward.total_recv_stalls,
                    r.forward.islands[1].ticks.recv_stalls
                );
                assert_eq!(r.forward.islands[0].spec.clock.period_ps, a);
                assert_eq!(r.forward.islands[1].spec.clock.period_ps, b);
                assert_eq!(r.forward.links[0].channel.spec.depth(), depth);
                assert_eq!(r.forward.links[0].kind.key(), link.name());
                assert!(r.forward.links[0].traffic.max_occupancy <= depth);
                assert!(r.state.channels.values().all(|q| q.is_empty()));
                assert!(r.pre_commit.is_none() && r.post_commit_refusal.is_none());
                assert!(r.forward.total_pj > r.link_pj());
                assert_eq!(
                    r.forward.links[0].traffic.flight_cycles,
                    8 * u128::from(r.max_flight_ps().div_ceil(b))
                );
            }
        }
    }
}

#[test]
fn diamond_inverse_crosses_every_link_and_clock_ratio() {
    for link in LinkKind::ALL {
        for (a, b) in RATIOS {
            let (mut p, s) = diamond(a, b, link).unwrap();
            p.regions.reverse();
            p.topology.channels.rotate_left(1);
            let r = run(&p, &s).unwrap();
            let sum = 13;
            let rotated = (0x8102_0304 ^ (u32::MAX - 3)).rotate_left(5);
            assert_eq!(r.state.registers[&RegionId(3)], [rotated ^ sum, sum]);
            assert_eq!(r.restored, s);
            let inv = p.invert().unwrap();
            let back = run(&inv, &r.state).unwrap();
            assert_eq!(back.state, s);
            assert_eq!(back.restored, r.state);
            assert_eq!(r.backward.elapsed_ps, back.forward.elapsed_ps);
            assert_eq!(r.backward.total_pj, back.forward.total_pj);
            assert_eq!(
                r.forward.links[0].synchronizer_active,
                link == SyncWire && a != 1
            );
            assert!(r.forward.total_recv_stalls > 0);
        }
    }
}

#[test]
fn timed_edges_and_heterogeneous_placement() {
    let (p, s) = linear(SyncWire, 1, false).unwrap();
    let r = run(&p, &s).unwrap();
    assert_eq!((r.forward.elapsed_ps, r.backward.elapsed_ps), (1260, 1120));
    assert_eq!(
        (r.forward.total_send_stalls, r.forward.total_recv_stalls),
        (43, 1)
    );
    assert_eq!(r.max_flight_ps(), 40);
    assert_eq!(r.link_pj(), 2.56);
    let (p, s) = heterogeneous().unwrap();
    let n = lower(&p).unwrap();
    assert_eq!(n.program(), &p);
    assert_eq!(n.islands()[0].tech, IslandTech::AdiabaticS2Lal);
    assert_eq!(n.islands()[2].tech, IslandTech::PhotonicMzi);
    for (i, arch) in TargetArch::ALL.into_iter().enumerate() {
        let r = &n.program().topology.regions[i];
        assert_eq!(r.arch, arch);
        assert_eq!(r.clock_period_ps, n.islands()[i].clock.period_ps);
        let c = &p.topology.channels[i];
        let physical = n.channels()[i];
        assert_eq!(physical.spec.kind().key(), c.link.name());
        assert_eq!(
            (physical.from.0, physical.to.0),
            (c.src.0 as usize, c.dst.0 as usize)
        );
    }
    let r = n.execute_and_verify(&s).unwrap();
    assert_eq!(r.restored, s);
    assert_eq!(r.max_flight_ps(), 510);
    assert_eq!(r.forward.elapsed_ps, 1690);
    assert_eq!(r.forward.links[1].eo_events, 1);
    assert_eq!(r.forward.links[2].oe_events, 1);
    assert_eq!(r.forward.links[1].effective_flight_ps, 280);
    assert_eq!(r.backward.links[1].effective_flight_ps, 330);
}

#[test]
fn directional_converters_and_electrical_pins() {
    for link in LinkKind::ALL {
        for (a, b, eo, oe) in [
            (PisaT, NativeHost, 8, 8),
            (PisaT, OpticalMzi, 8, 0),
            (OpticalMzi, PisaT, 0, 8),
            (OpticalMzi, OpticalMzi, 0, 0),
        ] {
            let (mut p, s) = linear(link, 2, false).unwrap();
            p.topology.regions[0].arch = a;
            p.topology.regions[1].arch = b;
            let r = run(&p, &s).unwrap();
            let (eo, oe) = if link == OpticalWdm {
                (eo, oe)
            } else {
                (8 - oe, 8 - eo)
            };
            assert_eq!((r.forward.eo_events, r.forward.oe_events), (eo, oe));
            assert_eq!((r.backward.oe_events, r.backward.eo_events), (eo, oe));
            assert_eq!(r.forward.conversion_pj, eo as f64 * 0.25 + oe as f64 * 0.75);
            assert!((r.forward.total_pj - (r.forward.compute_pj + r.link_pj())).abs() < 1e-10);
        }
    }
}

#[test]
fn full_and_partial_resident_queues_reverse_in_logical_order() {
    for occupied in [2, 3] {
        let (mut p, mut s) = linear(OpticalWdm, 3, false).unwrap();
        let id = ChannelId(0);
        p.topology.channels[0].word_bits = 64;
        let tokens = [u32::MAX, 0, 0x8765_4321];
        s.channels
            .insert(id, tokens[..occupied].iter().copied().collect());
        let r = run(&p, &s).unwrap();
        assert_eq!(r.restored, s);
        assert_eq!(&r.transfers[&id][..occupied], &tokens[..occupied]);
        assert_eq!(
            r.state.channels[&id].iter().copied().collect::<Vec<_>>(),
            s.registers[&RegionId(0)][8 - occupied..]
        );
        let inverse = run(&p.invert().unwrap(), &r.state).unwrap();
        assert_eq!(inverse.state, s);
        assert_eq!(inverse.restored, r.state);
    }
}

#[test]
fn multiple_commits_restore_first_checkpoint_and_refuse_post_commit_inverse() {
    for link in LinkKind::ALL {
        let (mut p, s) = linear(link, 2, true).unwrap();
        let id = ChannelId(0);
        p.regions[1].ops[1] = Recv {
            channel: id,
            reg: 0,
        };
        p.regions[1].ops.push(AddImm { reg: 0, imm: 41 });
        let r = run(&p, &s).unwrap();
        assert_eq!(r.committed[&id], [1, 7, 10, 13, 16, 19, 22]);
        assert_eq!(r.transfers[&id], s.registers[&RegionId(0)]);
        assert_eq!(r.state.registers[&RegionId(1)][0], 45);
        assert_eq!(r.restored, s);
        assert_eq!(
            r.post_commit_refusal,
            Some(SpatialFabricError::HorizonNotReversible {
                horizon_events: 7,
                committed_words: 7
            })
        );
        let cp = r.pre_commit.as_ref().unwrap();
        assert!(cp.elapsed_ps < r.forward.elapsed_ps);
        assert_eq!(cp.elapsed_ps, r.horizon.horizon_events[0].at_elapsed_ps);
        assert_eq!(cp.islands[1].issued_ops, 1);
        assert_eq!(r.backward.islands[1].issued_ops, 1);
        assert_eq!(r.backward.internal_words, 1);
        assert_eq!(r.horizon.committed_bits, 7 * 32);
    }
}

#[test]
fn rejects_invalid_mir_before_binding_or_execution() {
    let (p, mut s) = linear(SyncWire, 2, false).unwrap();
    let id = ChannelId(0);
    let mut bad = p.clone();
    bad.topology.channels[0].capacity = 0;
    assert_eq!(lower(&bad).unwrap_err(), Mir(ZeroCapacity(id)));
    bad = p.clone();
    bad.regions[1].ops[0] = Commit { channel: id };
    assert_eq!(
        lower(&bad).unwrap_err(),
        Mir(HorizonRequired(RegionId(1), id))
    );
    bad = p.clone();
    bad.regions[1].ops[0] = Recv {
        channel: id,
        reg: 8,
    };
    assert_eq!(
        lower(&bad).unwrap_err(),
        Mir(RegisterOutOfBounds(RegionId(1), 8))
    );
    bad = p.clone();
    bad.regions[1].ops[0] = Unrecv {
        channel: id,
        reg: 0,
    };
    assert_eq!(lower(&bad).unwrap_err(), Mir(MixedDirection(id)));
    let mut network = lower(&p).unwrap();
    assert!(network.override_clock_periods(&[1]).is_err());
    assert_eq!(
        network.override_clock_periods(&[1, 0]),
        Err(Mir(ZeroClock(RegionId(1))))
    );
    assert_eq!(network.program(), &p);
    s.channels.clear();
    assert_eq!(run(&p, &s).unwrap_err(), Mir(StateShape));
}

#[test]
fn credit_deadlock_fails_closed() {
    let (mut p, _) = linear(HybridBond, 1, false).unwrap();
    let mut reverse = p.topology.channels[0].clone();
    reverse.id = ChannelId(77);
    reverse.name = "return".into();
    std::mem::swap(&mut reverse.src, &mut reverse.dst);
    p.topology.channels.push(reverse);
    p.regions[1].ops.insert(
        0,
        Send {
            channel: ChannelId(77),
            reg: 0,
        },
    );
    p.regions[1].ops.insert(
        0,
        Send {
            channel: ChannelId(77),
            reg: 1,
        },
    );
    p.regions[0].ops.extend([
        Recv {
            channel: ChannelId(77),
            reg: 0,
        },
        Recv {
            channel: ChannelId(77),
            reg: 1,
        },
    ]);
    assert_eq!(lower(&p).unwrap_err(), Mir(Deadlock));
}

#[test]
fn dynamic_width_and_zero_guards_preserve_input() {
    let (mut p, mut s) = linear(SerDes, 2, false).unwrap();
    p.topology.channels[0].word_bits = 5;
    let id = ChannelId(0);
    let r = run(&p, &s).unwrap();
    assert_eq!(r.link_pj(), 5.0);
    s.registers.get_mut(&RegionId(0)).unwrap()[7] = 32;
    assert_eq!(run(&p, &s).unwrap_err(), Mir(WordTooWide(id, 32)));
    s.registers.get_mut(&RegionId(0)).unwrap()[7] = 31;
    s.registers.get_mut(&RegionId(1)).unwrap()[4] = 1;
    let before = s.clone();
    assert_eq!(run(&p, &s).unwrap_err(), Mir(NonZeroTarget(RegionId(1), 4)));
    assert_eq!(s, before);
}

#[test]
fn canonical_onnx_and_strict_replay() {
    let mut cases = canonical_suite().unwrap();
    let second = canonical_suite().unwrap();
    assert_eq!(cases.len(), 15);
    let json = report::to_json(&cases);
    let md = report::to_markdown(&cases);
    assert_eq!(json, report::to_json(&second));
    assert_eq!(md, report::to_markdown(&second));
    assert!(!json.contains("-0.0") && !md.contains("-0.0"));
    assert!(md.contains("[I] UNCALIBRATED"));
    let tokens = [
        124, 130, 1, 0, 135, 137, 243, 27, 6, 255, 130, 128, 129, 125, 6, 245,
    ];
    for (kind, pair) in SpatialLinkKind::ALL
        .into_iter()
        .zip(cases[7..].as_chunks::<2>().0)
    {
        for (i, case) in pair.iter().enumerate() {
            let r = &case.run;
            let model = case.inference.as_ref().unwrap();
            assert_eq!(case.name, ["Baby Jev TCN", "RevTransformer"][i]);
            let output = if i == 0 { &[2][..] } else { &tokens[..] };
            assert_eq!(r.committed.values().next().unwrap(), output);
            assert_eq!(r.forward.internal_words, [277, 91][i]);
            assert!(r.forward.links.iter().all(|l| l.kind == kind));
            assert!(r.forward.total_recv_stalls > 0);
            let counts = if kind == SpatialLinkKind::OpticalWdm {
                [375, 149]
            } else {
                [179, 33]
            };
            assert_eq!(r.forward.eoe_events(), counts[i]);
            assert!(r.horizon.irreversible_boundary_crossed);
            assert!(r.post_commit_refusal.is_some() && r.pre_commit.is_some());
            assert_eq!(model.traces_per_s, 1e12 / r.forward.elapsed_ps as f64);
            assert!(model.inferences_per_s < model.traces_per_s);
            assert!(model.total_pj > r.forward.total_pj);
            assert_eq!(r.restored, second[7 + i].run.restored);
        }
    }
    cases[0].name = "bad|<&\n\"\u{0001}".into();
    cases[0].run.forward.total_pj = f64::NAN;
    cases[0].run.forward.conversion_pj = -0.0;
    assert!(report::to_markdown(&cases).contains("bad&#124;&lt;&amp;"));
    let edited = report::to_json(&cases);
    assert!(!edited.contains("-0.0"));
    let clean = parse_strict(&json).unwrap();
    let edit = parse_strict(&edited).unwrap();
    assert!(
        clean
            .get("provenance")
            .as_str()
            .contains("[I] UNCALIBRATED")
    );
    let clean_cases = clean.get("cases").as_arr();
    assert_eq!(clean_cases.len(), 15);
    assert!(
        edit.get("cases").as_arr()[0]
            .get("forward")
            .get("total_pj")
            .is_null()
    );
    for c in clean_cases {
        assert!(c.get("parity").as_bool() && c.get("restored").as_bool());
        assert_eq!(
            c.get("post_commit_refused").as_bool(),
            c.get("committed_words").as_u64() != 0
        );
        let fwd = c.get("forward");
        let link_words: u64 = fwd
            .get("links")
            .as_arr()
            .iter()
            .map(|l| l.get("words").as_u64())
            .sum();
        assert_eq!(fwd.get("internal_words").as_u64(), link_words);
        let send_stalls: u64 = c
            .get("islands")
            .as_arr()
            .iter()
            .map(|i| i.get("send_stalls").as_u64())
            .sum();
        assert_eq!(fwd.get("total_send_stalls").as_u64(), send_stalls);
    }
}

#[test]
fn sparse_ids_inverse_traffic_and_unused_resident_fifo() {
    let (mut p, _) = linear(SyncWire, 2, false).unwrap();
    let (source, sink) = (RegionId(90), RegionId(8));
    let (forward, inverse, idle) = (ChannelId(17), ChannelId(111), ChannelId(4));
    let mut ch = p.topology.channels[0].clone();
    ch.src = source;
    ch.dst = sink;
    p.topology.channels = [idle, inverse, forward]
        .map(|id| {
            let mut c = ch.clone();
            c.id = id;
            c.name = format!("fifo{}", id.0);
            c
        })
        .into();
    p.topology.regions[0].id = source;
    p.topology.regions[1].id = sink;
    p.topology.regions.reverse();
    p.regions[0].region = source;
    p.regions[1].region = sink;
    p.regions[0].ops = vec![
        Send {
            channel: forward,
            reg: 0,
        },
        Unsend {
            channel: inverse,
            reg: 0,
        },
    ];
    p.regions[1].ops = vec![
        Recv {
            channel: forward,
            reg: 4,
        },
        Unrecv {
            channel: inverse,
            reg: 4,
        },
    ];
    let mut start = SpatialState::zeroed(&p.topology).unwrap();
    start.channels.insert(idle, [77, 88].into());
    start.channels.insert(inverse, [0x1234].into());
    start.registers.get_mut(&source).unwrap()[0] = 73;
    let r = run(&p, &start).unwrap();
    assert_eq!(r.state.registers[&source][0], 0x1234);
    assert_eq!(r.state.channels[&inverse], [73]);
    assert_eq!(r.state.channels[&idle], [77, 88]);
    assert_eq!(r.restored, start);
    assert_eq!(r.forward.links[0].traffic.words, 0);
    assert_eq!(r.forward.links[1].channel.from.0, 0);
    assert_eq!(r.forward.links[2].channel.from.0, 1);
}

#[test]
fn two_independent_commit_ports_and_in_flight_prefix() {
    let (mut p, mut s) = linear(SerDes, 4, true).unwrap();
    let mut side = p.topology.channels[0].clone();
    side.id = ChannelId(61);
    side.link = HybridBond;
    side.name = "side".into();
    let channel = side.id;
    p.topology.channels.push(side);
    p.regions[0].ops[1] = Send { channel, reg: 1 };
    p.regions[1].ops[0] = Commit { channel };
    s.channels.insert(channel, Default::default());
    let r = run(&p, &s).unwrap();
    assert_eq!(r.committed[&channel], [4]);
    assert_eq!(r.committed[&ChannelId(0)], [1, 7, 10, 13, 16, 19, 22]);
    assert_eq!(r.horizon.horizon_events[0].words, [4]);
    assert_ne!(
        r.horizon.horizon_events[0].port,
        r.horizon.horizon_events[1].port
    );
    assert!(r.pre_commit.as_ref().unwrap().internal_words > 1);
    assert_eq!(r.restored, s);
}

#[test]
fn horizons_do_not_reset_the_edge_budget() {
    use recant_engine::gals_exec::GalsError;
    use recant_engine::spatial_bridge::SpatialBridgeError;
    let (p, s) = linear(SerDes, 1, true).unwrap();
    let n = lower(&p).unwrap();
    let r = n.execute_and_verify(&s).unwrap();
    let ticks = r
        .forward
        .islands
        .iter()
        .map(|i| i.ticks.active_ticks + i.ticks.send_stalls + i.ticks.recv_stalls)
        .sum::<u64>();
    assert_eq!(
        n.execute_and_verify_with_limit(&s, ticks - 1).unwrap_err(),
        SpatialBridgeError::Fabric(SpatialFabricError::Gals(GalsError::StepLimitExceeded))
    );
    assert_eq!(n.execute_and_verify_with_limit(&s, ticks).unwrap(), r);
}
