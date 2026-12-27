//! Integration tests for the 4-link physical spatial channel fabric,
//! CommitHorizon enforcement, and fail-closed validation.

use recant_engine::config::{Config, Segment, Topology};
use recant_engine::gals_exec::{Dir, IslandClock};
use recant_engine::hetero_bridge::{IslandSpec, IslandTech, Transceiver};
use recant_engine::kernels::Plan;
use recant_engine::op::{Dir as OpDir, Op, Reg};
use recant_engine::spatial_fabric::{
    SpatialChannel, SpatialFabricError, SpatialFabricExecutor, SpatialLinkKind, SpatialLinkSpec,
};
use recant_meter::{Unit, measure};

const TEST_WORDS: [u32; 4] = [0, u32::MAX, 0xdead_beef, 0x0102_0304];

fn relay_pair(
    from_tech: IslandTech,
    to_tech: IslandTech,
    from_clock: IslandClock,
    to_clock: IslandClock,
) -> Vec<(IslandSpec, Plan)> {
    let mut src_cfg = Config::new(Topology { rows: 1, cols: 1 });
    let mut src_slots = vec![vec![Op::Nop]];
    for (r, w) in (1..=4).map(Reg::r).zip(TEST_WORDS) {
        src_cfg.live.push((0, r, w));
        src_slots.push(vec![Op::Send {
            dir: OpDir::S,
            s: r,
        }]);
    }
    src_cfg.segments.push(Segment {
        repeat: 1,
        slots: src_slots,
    });

    let mut dst_cfg = Config::new(Topology { rows: 1, cols: 1 });
    let mut dst_slots = vec![vec![Op::Nop]];
    for r in (1..=4).map(Reg::r) {
        dst_slots.push(vec![Op::Recv {
            dir: OpDir::S,
            d: r,
        }]);
        dst_slots.push(vec![Op::Send {
            dir: OpDir::N,
            s: r,
        }]);
    }
    dst_cfg.segments.push(Segment {
        repeat: 1,
        slots: dst_slots,
    });

    let mut src_spec = from_tech.island("producer");
    src_spec.clock = from_clock;
    let mut dst_spec = to_tech.island("consumer");
    dst_spec.clock = to_clock;
    vec![
        (
            src_spec,
            Plan {
                config: src_cfg,
                inputs: vec![],
            },
        ),
        (
            dst_spec,
            Plan {
                config: dst_cfg,
                inputs: vec![],
            },
        ),
    ]
}

fn channel_between(spec: SpatialLinkSpec) -> SpatialChannel {
    let topo = Topology { rows: 1, cols: 1 };
    let south = topo.port(0, OpDir::S).unwrap();
    SpatialChannel {
        from: (0, south),
        to: (1, south),
        spec,
    }
}

fn north_port() -> usize {
    Topology { rows: 1, cols: 1 }.port(0, OpDir::N).unwrap()
}

#[test]
fn four_links_differentiate_pricing_latency_and_eoe_accounting() {
    assert_eq!(
        SpatialLinkKind::ALL.map(SpatialLinkKind::key),
        ["wire", "hybrid_bond", "serdes", "wdm"]
    );
    for kind in SpatialLinkKind::ALL {
        assert_eq!(SpatialLinkKind::parse_key(kind.key()), Some(kind));
    }
    assert_eq!(SpatialLinkKind::parse_key("unknown"), None);

    let clk = IslandClock {
        period_ps: 200,
        phase_ps: 0,
    };
    let mut energies = Vec::new();
    let mut latencies = Vec::new();
    for kind in SpatialLinkKind::ALL {
        let spec = SpatialLinkSpec::default_for(kind, 2);
        let plans = relay_pair(
            IslandTech::Adiabatic2Lal,
            IslandTech::Adiabatic2Lal,
            clk,
            clk,
        );
        let mut exec = SpatialFabricExecutor::new(plans, &[channel_between(spec)]).unwrap();
        let start = exec.state();
        exec.run(Dir::Forward, 2_000).unwrap();
        let fwd = exec.stats();
        assert_eq!(fwd.internal_words, 4);
        assert_eq!(fwd.internal_burn, 0);
        assert_eq!(exec.state().islands[1].outputs[north_port()], TEST_WORDS);
        let link = &fwd.links[0];
        assert_eq!(link.kind, kind);
        match kind {
            SpatialLinkKind::SyncWire | SpatialLinkKind::HybridBond | SpatialLinkKind::SerDes => {
                assert_eq!(fwd.eo_events, 0);
                assert_eq!(fwd.oe_events, 0);
                assert_eq!(fwd.conversion_pj, 0.0);
                assert_eq!(link.eo_events, 0);
                assert_eq!(link.oe_events, 0);
            }
            SpatialLinkKind::OpticalWdm => {
                assert_eq!(fwd.eo_events, 4);
                assert_eq!(fwd.oe_events, 4);
                assert_eq!(fwd.conversion_pj, 4.0);
                assert_eq!(link.eo_events, 4);
                assert_eq!(link.oe_events, 4);
            }
        }
        energies.push((kind, link.traffic.energy_pj));
        latencies.push((kind, link.effective_flight_ps));
        exec.run(Dir::Backward, 2_000).unwrap();
        assert_eq!(exec.state(), start);
    }
    let energy = |k| energies.iter().find(|&&(x, _)| x == k).unwrap().1;
    let delay = |k| latencies.iter().find(|&&(x, _)| x == k).unwrap().1;
    assert!(energy(SpatialLinkKind::HybridBond) < energy(SpatialLinkKind::SyncWire));
    assert!(energy(SpatialLinkKind::SyncWire) < energy(SpatialLinkKind::OpticalWdm));
    assert!(energy(SpatialLinkKind::OpticalWdm) < energy(SpatialLinkKind::SerDes));
    assert!(delay(SpatialLinkKind::HybridBond) < delay(SpatialLinkKind::SyncWire));
    assert!(delay(SpatialLinkKind::SyncWire) < delay(SpatialLinkKind::SerDes));
    assert!(delay(SpatialLinkKind::SerDes) < delay(SpatialLinkKind::OpticalWdm));
}

#[test]
fn optical_wdm_counts_zero_eoe_on_optical_to_optical_and_exact_boundary_eoe() {
    let clk_a = IslandClock {
        period_ps: 100,
        phase_ps: 0,
    };
    let clk_b = IslandClock {
        period_ps: 137,
        phase_ps: 11,
    };
    let wdm = SpatialLinkSpec::default_for(SpatialLinkKind::OpticalWdm, 2);
    for (from, to, fwd_eo, fwd_oe, bwd_eo, bwd_oe) in [
        (IslandTech::PhotonicMzi, IslandTech::PhotonicMzi, 0, 0, 0, 0),
        (
            IslandTech::Adiabatic2Lal,
            IslandTech::PhotonicMzi,
            4,
            0,
            0,
            4,
        ),
        (
            IslandTech::PhotonicMzi,
            IslandTech::AdiabaticS2Lal,
            0,
            4,
            4,
            0,
        ),
        (
            IslandTech::Adiabatic2Lal,
            IslandTech::AdiabaticS2Lal,
            4,
            4,
            4,
            4,
        ),
    ] {
        let plans = relay_pair(from, to, clk_a, clk_b);
        let mut exec = SpatialFabricExecutor::new(plans, &[channel_between(wdm)]).unwrap();
        let initial = exec.state();
        exec.run(Dir::Forward, 4_000).unwrap();
        let fwd = exec.stats();
        assert_eq!((fwd.eo_events, fwd.oe_events), (fwd_eo, fwd_oe));
        if from == IslandTech::PhotonicMzi && to == IslandTech::PhotonicMzi {
            assert_eq!(fwd.conversion_pj, 0.0);
            assert_eq!(fwd.links[0].effective_flight_ps, 180);
        }
        exec.run(Dir::Backward, 4_000).unwrap();
        let bwd = exec.stats();
        assert_eq!((bwd.eo_events, bwd.oe_events), (bwd_eo, bwd_oe));
        assert_eq!(exec.state(), initial);
    }
}

#[test]
fn sync_wire_enforces_harmonic_domain_or_explicit_synchronizer_penalty() {
    let a = IslandClock {
        period_ps: 200,
        phase_ps: 0,
    };
    let harmonic = IslandClock {
        period_ps: 100,
        phase_ps: 0,
    };
    let prime = IslandClock {
        period_ps: 137,
        phase_ps: 11,
    };
    let strict_wire = SpatialLinkSpec::SyncWire {
        flight_ps: 40,
        wire_pj_per_word: 0.32,
        synchronizer_penalty_ps: 0,
        synchronizer_pj_per_word: 0.0,
        fifo_depth_words: 2,
    };
    let err = SpatialFabricExecutor::new(
        relay_pair(
            IslandTech::Adiabatic2Lal,
            IslandTech::Adiabatic2Lal,
            a,
            prime,
        ),
        &[channel_between(strict_wire)],
    )
    .err()
    .expect("strict SyncWire must reject prime clock ratio");
    assert!(matches!(
        err,
        SpatialFabricError::IncompatibleClockDomain { .. }
    ));

    let mut harmonic_exec = SpatialFabricExecutor::new(
        relay_pair(
            IslandTech::Adiabatic2Lal,
            IslandTech::Adiabatic2Lal,
            a,
            harmonic,
        ),
        &[channel_between(strict_wire)],
    )
    .unwrap();
    harmonic_exec.run(Dir::Forward, 2_000).unwrap();
    assert!(!harmonic_exec.stats().links[0].synchronizer_active);
    assert_eq!(harmonic_exec.stats().links[0].effective_flight_ps, 40);

    let bridged_wire = SpatialLinkSpec::default_for(SpatialLinkKind::SyncWire, 2);
    let mut bridged = SpatialFabricExecutor::new(
        relay_pair(
            IslandTech::Adiabatic2Lal,
            IslandTech::Adiabatic2Lal,
            a,
            prime,
        ),
        &[channel_between(bridged_wire)],
    )
    .unwrap();
    bridged.run(Dir::Forward, 2_000).unwrap();
    assert!(bridged.stats().links[0].synchronizer_active);
    assert_eq!(bridged.stats().links[0].effective_flight_ps, 160);
    assert!((bridged.stats().links[0].transport_pj - 4.0 * 0.40).abs() < 1e-12);
}

#[test]
fn commit_horizon_blocks_reversal_until_pre_commit_restore() {
    let clk_a = IslandClock {
        period_ps: 100,
        phase_ps: 0,
    };
    let clk_b = IslandClock {
        period_ps: 137,
        phase_ps: 11,
    };
    let spec = SpatialLinkSpec::default_for(SpatialLinkKind::HybridBond, 2);
    let mut exec = SpatialFabricExecutor::new(
        relay_pair(
            IslandTech::Adiabatic2Lal,
            IslandTech::Adiabatic2Lal,
            clk_a,
            clk_b,
        ),
        &[channel_between(spec)],
    )
    .unwrap();
    let initial = exec.state();

    while exec.state().islands[1].outputs[north_port()].len() < 2 {
        assert!(!exec.advance(Dir::Forward, 1).unwrap());
    }
    let pre_commit_state = exec.state();
    let ev1 = exec
        .commit_horizon("partial_commit", 1, north_port())
        .unwrap();
    assert_eq!(ev1.seq, 1);
    assert_eq!(ev1.words, &TEST_WORDS[..2]);
    assert_eq!(ev1.committed_words, 2);
    assert_eq!(ev1.committed_bits, 64);
    assert_eq!(exec.horizon().internal_burn, 0);
    assert!(exec.horizon().irreversible_boundary_crossed);

    exec.run(Dir::Forward, 2_000).unwrap();
    let ev2 = exec
        .commit_horizon("final_commit", 1, north_port())
        .unwrap();
    assert_eq!(ev2.seq, 2);
    assert_eq!(ev2.words, &TEST_WORDS[2..]);
    assert_eq!(exec.horizon().committed_words, 4);
    assert_eq!(exec.horizon().horizon_events.len(), 2);

    let after_commit_state = exec.state();
    let (rev_res, work) = measure(|| exec.run(Dir::Backward, 2_000));
    assert!(matches!(
        rev_res,
        Err(SpatialFabricError::HorizonNotReversible {
            horizon_events: 2,
            committed_words: 4
        })
    ));
    assert_eq!(work.get(Unit::Core), 0);
    assert_eq!(exec.state(), after_commit_state);

    let restored = exec.restore_pre_commit().unwrap();
    assert_eq!(restored, pre_commit_state);
    assert!(!exec.horizon().irreversible_boundary_crossed);
    assert_eq!(exec.horizon().committed_words, 0);
    assert!(exec.horizon().horizon_events.is_empty());

    exec.run(Dir::Backward, 2_000).unwrap();
    assert_eq!(exec.state(), initial);
    assert_eq!(exec.horizon().internal_burn, 0);
}

#[test]
fn strict_fail_closed_validation_rejects_all_invalid_inputs() {
    let clk = IslandClock {
        period_ps: 100,
        phase_ps: 0,
    };
    let good_plans = || {
        relay_pair(
            IslandTech::Adiabatic2Lal,
            IslandTech::Adiabatic2Lal,
            clk,
            clk,
        )
    };
    let good_ch = channel_between(SpatialLinkSpec::default_for(SpatialLinkKind::HybridBond, 2));

    for bad_x in [
        0.0,
        -0.5,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::MAX,
    ] {
        let mut p = good_plans();
        p[0].0.pj_per_op = bad_x;
        assert!(SpatialFabricExecutor::new(p, &[good_ch]).is_err());

        for spec in [
            SpatialLinkSpec::SyncWire {
                flight_ps: 40,
                wire_pj_per_word: bad_x,
                synchronizer_penalty_ps: 120,
                synchronizer_pj_per_word: 0.08,
                fifo_depth_words: 2,
            },
            SpatialLinkSpec::HybridBond {
                flight_ps: 15,
                bond_pj_per_word: bad_x,
                vertical_lanes: 16,
                fifo_depth_words: 2,
            },
            SpatialLinkSpec::SerDes {
                flight_ps: 360,
                serdes_pj_per_bit: bad_x,
                fifo_depth_words: 2,
            },
            SpatialLinkSpec::OpticalWdm {
                wavelength_lanes: 4,
                flight_ps: 180,
                laser_comb_pj_per_bit: bad_x,
                transceiver: Transceiver::default(),
                fifo_depth_words: 2,
            },
        ] {
            assert!(SpatialFabricExecutor::new(good_plans(), &[channel_between(spec)]).is_err());
        }
    }

    for bad_sync_pj in [-0.01, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let spec = SpatialLinkSpec::SyncWire {
            flight_ps: 40,
            wire_pj_per_word: 0.32,
            synchronizer_penalty_ps: 120,
            synchronizer_pj_per_word: bad_sync_pj,
            fifo_depth_words: 2,
        };
        assert!(SpatialFabricExecutor::new(good_plans(), &[channel_between(spec)]).is_err());
    }

    for bad_spec in [
        SpatialLinkSpec::default_for(SpatialLinkKind::SyncWire, 0),
        SpatialLinkSpec::default_for(SpatialLinkKind::HybridBond, 0),
        SpatialLinkSpec::default_for(SpatialLinkKind::SerDes, 0),
        SpatialLinkSpec::default_for(SpatialLinkKind::OpticalWdm, 0),
        SpatialLinkSpec::SyncWire {
            flight_ps: 0,
            wire_pj_per_word: 0.32,
            synchronizer_penalty_ps: 120,
            synchronizer_pj_per_word: 0.08,
            fifo_depth_words: 2,
        },
        SpatialLinkSpec::HybridBond {
            flight_ps: 0,
            bond_pj_per_word: 0.064,
            vertical_lanes: 64,
            fifo_depth_words: 2,
        },
        SpatialLinkSpec::HybridBond {
            flight_ps: 15,
            bond_pj_per_word: 0.064,
            vertical_lanes: 0,
            fifo_depth_words: 2,
        },
        SpatialLinkSpec::SerDes {
            flight_ps: 0,
            serdes_pj_per_bit: 0.125,
            fifo_depth_words: 2,
        },
        SpatialLinkSpec::OpticalWdm {
            wavelength_lanes: 0,
            flight_ps: 180,
            laser_comb_pj_per_bit: 0.015_625,
            transceiver: Transceiver::default(),
            fifo_depth_words: 2,
        },
        SpatialLinkSpec::OpticalWdm {
            wavelength_lanes: 4,
            flight_ps: 0,
            laser_comb_pj_per_bit: 0.015_625,
            transceiver: Transceiver::default(),
            fifo_depth_words: 2,
        },
    ] {
        assert!(SpatialFabricExecutor::new(good_plans(), &[channel_between(bad_spec)]).is_err());
    }

    let mut dup = good_plans();
    dup[1].0.name = "producer".into();
    assert!(matches!(
        SpatialFabricExecutor::new(dup, &[good_ch]),
        Err(SpatialFabricError::DuplicateIslandName(_))
    ));

    let mut zero_clk = good_plans();
    zero_clk[0].0.clock.period_ps = 0;
    assert!(SpatialFabricExecutor::new(zero_clk, &[good_ch]).is_err());

    let self_loop = SpatialChannel {
        from: good_ch.from,
        to: good_ch.from,
        spec: good_ch.spec,
    };
    assert!(matches!(
        SpatialFabricExecutor::new(good_plans(), &[self_loop]),
        Err(SpatialFabricError::SelfLoop { island: 0 })
    ));

    let photonic_plans = relay_pair(IslandTech::PhotonicMzi, IslandTech::Adiabatic2Lal, clk, clk);
    assert!(SpatialFabricExecutor::new(photonic_plans, &[good_ch]).is_err());

    let mut exec = SpatialFabricExecutor::new(good_plans(), &[good_ch]).unwrap();
    assert!(exec.commit_horizon("", 1, north_port()).is_err());
    assert!(exec.commit_horizon("empty_port", 1, north_port()).is_err());
    assert!(
        exec.commit_horizon("internal_port", 0, good_ch.from.1)
            .is_err()
    );
    assert!(exec.restore_pre_commit().is_err());
}
