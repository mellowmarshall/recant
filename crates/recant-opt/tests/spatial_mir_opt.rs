#![doc = "End-to-end spatial MIR optimization and executable proof tests."]

use recant_mir::spatial::{
    ChannelOp::*, LinkKind, SchedulePolicy, SpatialError, SpatialProgram, SpatialState, cost,
    exec_backward, exec_forward, wf,
};
use recant_mir::target::TargetArch::{Adiabatic2Lal, OpticalMzi};
use recant_opt::spatial_mir_opt::{
    BufferMode::{self, *},
    Objective::{self, *},
    OptimizedSpatialProgram, SpatialMirOptError as Error, SpatialOptConfig,
    optimize_spatial_program, prove_tight_liveness, suite, verify_rewrite_equivalence,
};

fn depths(p: &SpatialProgram) -> Vec<usize> {
    p.topology.channels.iter().map(|c| c.capacity).collect()
}

fn optimize(p: &SpatialProgram) -> OptimizedSpatialProgram {
    optimize_spatial_program(p, SpatialOptConfig::default()).unwrap()
}

fn optimize_for(
    p: &SpatialProgram,
    objective: Objective,
    buffer_mode: BufferMode,
) -> OptimizedSpatialProgram {
    let config = SpatialOptConfig {
        objective,
        buffer_mode,
        ..Default::default()
    };
    optimize_spatial_program(p, config).unwrap()
}

#[test]
fn canonical_policy_matrices_and_monotone_scores() {
    let cases = suite::cases().unwrap();
    let report = suite::run_suite().unwrap();
    assert_eq!(report.rows.len(), 20);
    for (index, row) in report.rows.iter().enumerate() {
        let case = &cases[index / 4];
        assert_eq!(row.workload, case.name);
        assert_eq!(row.objective, [MinEnergy, MinEdp][index / 2 % 2]);
        assert_eq!(row.buffer_mode, [MinLive, ZeroStall][index % 2]);
        let result = &row.result;
        let p = &result.optimized;
        wf::check(p).unwrap();
        assert_eq!(p.regions, case.program.regions);
        assert!(result.optimized_cost < result.baseline_cost);
        let cost = match row.objective {
            MinEnergy => result.placement.energy_pj,
            MinEdp => result.placement.energy_pj * result.placement.latency_ps,
        };
        assert_eq!(cost, result.optimized_cost);
        assert_eq!(row.proof.forward_policies, 4);
        assert_eq!(row.proof.backward_pairs + row.proof.refused_pairs, 16);
        let reference =
            exec_forward(&case.program, &case.initial, SchedulePolicy::ConsumerFirst).unwrap();
        for fwd in SchedulePolicy::ALL {
            let run = exec_forward(p, &case.initial, fwd).unwrap();
            assert_eq!(run.state, reference.state);
            assert_eq!(run.transfers, reference.transfers);
            assert_eq!(run.committed, reference.committed);
            for back in SchedulePolicy::ALL {
                let restored = exec_backward(p, &run.state, back);
                if case.name == "commit" {
                    let id = p.topology.channels[1].id;
                    assert!(p.regions[2].allows_horizon);
                    assert_eq!(row.proof.committed_words, 3);
                    assert_eq!(row.proof.refused_pairs, 16);
                    assert_eq!(run.committed[&id], [0x8000_0302, 0x8000_030f, 0x8000_031c]);
                    assert_eq!(restored, Err(SpatialError::IrreversibleCommit(id)));
                } else {
                    assert_eq!(row.proof.backward_pairs, 16);
                    assert_eq!(restored.unwrap().state, case.initial);
                }
            }
        }
        let again = optimize_for(p, row.objective, row.buffer_mode);
        assert_eq!(again.baseline_cost, result.optimized_cost);
        assert_eq!(again.optimized, *p);
    }
}

#[test]
fn uniform_and_individual_minima_have_real_deadlock_witnesses() {
    for (case, expected) in suite::cases().unwrap().into_iter().zip([
        vec![1],
        vec![3, 1, 3, 1],
        vec![1, 1, 1],
        vec![1, 1],
        vec![4, 1],
    ]) {
        let result = optimize(&case.program);
        let p = &result.optimized;
        assert_eq!(depths(p), expected);
        let n = *expected.iter().max().unwrap();
        assert_eq!(result.buffers.n_min_live, n as u64);
        for depth in 1..=n {
            let mut trial = p.clone();
            for ch in &mut trial.topology.channels {
                ch.capacity = depth;
            }
            for policy in SchedulePolicy::ALL {
                let actual = exec_forward(&trial, &case.initial, policy);
                if depth < n {
                    assert_eq!(actual, Err(SpatialError::Deadlock));
                } else {
                    actual.unwrap();
                }
            }
        }
        for ch in &p.topology.channels {
            let proof = prove_tight_liveness(p, &case.initial, ch.id);
            if ch.capacity == 1 {
                assert_eq!(proof, Err(Error::NotTight(ch.id)));
            } else {
                proof.unwrap();
            }
            assert_eq!(
                prove_tight_liveness(&case.program, &case.initial, ch.id),
                Err(Error::NotTight(ch.id))
            );
        }
    }
}

#[test]
fn profiles_follow_ids_and_distinguish_bursts_from_atomic_firings() {
    let [linear, mut diamond, _, _, narrow] = suite::cases().unwrap();
    let result = optimize(&linear.program);
    let encoder = &result.regions[0];
    assert_eq!(
        (encoder.rotations, encoder.xors, encoder.transfers),
        (1, 1, 1)
    );
    assert_eq!(result.regions[1].swaps, 1);
    diamond.program.topology.regions.reverse();
    diamond.program.regions.rotate_left(2);
    diamond.program.topology.channels.rotate_left(1);
    let result = optimize(&diamond.program);
    assert_eq!(result.regions[1].adds, 2);
    assert_eq!(result.channels[3].bursts, [7]);
    assert_eq!(result.channels[1].bursts, [1; 7]);
    assert_eq!(depths(&result.optimized), [1, 3, 1, 3]);
    verify_rewrite_equivalence(&diamond.program, &result.optimized, &diamond.initial).unwrap();
    let result = optimize(&narrow.program);
    assert_eq!(result.channels[0].bursts, [4, 3]);
    assert_eq!(result.channels[1].bursts, [1, 1]);
    assert_eq!(result.channels[0].words, 7);
    assert!(
        result
            .optimized
            .topology
            .channels
            .iter()
            .all(|c| c.word_bits == 5)
    );
}

#[test]
fn zero_stall_respects_same_edge_credit_and_preserves_clock_order() {
    let [mut linear, _, _, _, _] = suite::cases().unwrap();
    let p = &mut linear.program;
    let id = p.topology.channels[0].id;
    p.regions[0].ops = (0..6).map(|reg| Send { channel: id, reg }).collect();
    p.regions[1].ops = (0..6).map(|reg| Recv { channel: id, reg }).collect();
    let result = optimize_for(p, MinEnergy, ZeroStall);
    assert_eq!(result.buffers.n_min_live, 1);
    assert_eq!(result.buffers.n_zero_stall, 2);
    assert_eq!(depths(&result.optimized), [2]);
    for case in suite::cases().unwrap() {
        for objective in [MinEnergy, MinEdp] {
            let result = optimize_for(&case.program, objective, ZeroStall);
            let p = &result.optimized;
            let mut full = p.clone();
            for ch in &mut full.topology.channels {
                ch.capacity = usize::MAX;
            }
            let clock = |program| {
                exec_forward(program, &case.initial, SchedulePolicy::ClockDriven).unwrap()
            };
            assert_eq!(clock(p), clock(&full));
            assert_eq!(
                *depths(p).iter().max().unwrap() as u64,
                result.buffers.n_zero_stall
            );
            assert_eq!(
                depths(p),
                result
                    .buffers
                    .peaks
                    .iter()
                    .map(|&d| d as usize)
                    .collect::<Vec<_>>()
            );
        }
    }
}

#[test]
fn resident_queues_and_capacity_floors_survive_both_modes() {
    let [_, _, _, _, mut narrow] = suite::cases().unwrap();
    let id = narrow.program.topology.channels[0].id;
    narrow
        .initial
        .channels
        .get_mut(&id)
        .unwrap()
        .extend([30, 29, 28]);
    for buffer_mode in [MinLive, ZeroStall] {
        for min_capacity in [1, 9] {
            let result = optimize_spatial_program(
                &narrow.program,
                SpatialOptConfig {
                    buffer_mode,
                    min_capacity,
                    initial: Some(narrow.initial.clone()),
                    ..Default::default()
                },
            )
            .unwrap();
            let p = &result.optimized;
            assert_eq!(result.buffers.n_min_live, min_capacity.max(7) as u64);
            assert!(depths(p).iter().all(|&d| d >= min_capacity));
            assert!(depths(p)[0] >= 7);
            let proof = verify_rewrite_equivalence(&narrow.program, p, &narrow.initial).unwrap();
            assert_eq!(proof.backward_pairs, 16);
            let run = exec_forward(p, &narrow.initial, SchedulePolicy::RoundRobin).unwrap();
            assert_eq!(run.state.channels[&id], [11, 12, 13]);
            if min_capacity == 1 && buffer_mode == MinLive {
                prove_tight_liveness(p, &narrow.initial, id).unwrap();
            }
        }
    }
}

#[test]
fn optical_endpoints_pay_mir_prices_in_both_directions() {
    let [linear, _, mut mixed, _, _] = suite::cases().unwrap();
    for ch in &mut mixed.program.topology.channels {
        ch.link = LinkKind::SyncWire;
    }
    let result = optimize(&mixed.program);
    assert_eq!(result.baseline_cost, 81.0);
    assert_eq!(result.placement.eoe_count(), 3);
    assert_eq!(result.placement.energy_pj, 69.0);
    let actual = cost::report(&result.optimized).unwrap();
    for cut in &result.placement.cuts {
        assert_eq!(cut.link, LinkKind::OpticalWdm);
        let ch = &result.optimized.topology.channels[cut.edge];
        let price = actual.links.iter().find(|c| c.id == ch.id).unwrap();
        assert_eq!(price.conversions_per_word, 1);
        assert!((cut.eoe_pj - 9.6).abs() < 1e-12);
        assert_eq!(cut.link_pj + cut.eoe_pj, price.total_pj);
    }
    let optical = optimize(&linear.program);
    assert_eq!(optical.placement.eoe_count(), 0);
    assert_eq!(optical.placement.cuts[0].link, LinkKind::OpticalWdm);
    assert_eq!(optical.placement.cuts[0].link_pj, 0.8);
    assert!(
        optical
            .optimized
            .topology
            .regions
            .iter()
            .all(|r| r.arch == OpticalMzi)
    );
}

#[test]
fn optical_additions_and_commits_require_electrical_placement() {
    let [mut linear, ..] = suite::cases().unwrap();
    let p = &mut linear.program;
    for r in &mut p.topology.regions {
        r.arch = OpticalMzi;
        r.clock_period_ps = 50;
    }
    let channel = p.topology.channels[0].id;
    let add = AddImm { reg: 0, imm: 1 };
    let send = Send { channel, reg: 0 };
    for (op, input) in [(add, vec![]), (Commit { channel }, vec![send])] {
        p.regions[0].ops = input;
        p.regions[1].allows_horizon = matches!(op, Commit { .. });
        for (objective, rotations) in [(MinEnergy, 5), (MinEdp, 2)] {
            p.regions[1].ops = vec![RotlImm { reg: 0, bits: 3 }; rotations];
            p.regions[1].ops.push(op);
            let result = optimize_for(p, objective, MinLive);
            let region = &result.optimized.topology.regions[1];
            assert_eq!(region.arch, Adiabatic2Lal, "{op:?} {objective:?}");
            assert!(matches!(region.clock_period_ps, 100 | 200 | 300));
            assert!(result.optimized_cost <= result.baseline_cost);
            verify_rewrite_equivalence(p, &result.optimized, &linear.initial).unwrap();
        }
    }
}

#[test]
fn exact_ties_keep_original_clocks_and_all_link_profiles_are_priced() {
    let [mut linear, _, _, _, _] = suite::cases().unwrap();
    let p = &mut linear.program;
    let id = p.topology.channels[0].id;
    p.regions[0].ops = vec![Send {
        channel: id,
        reg: 0,
    }];
    p.regions[1].ops = vec![Recv {
        channel: id,
        reg: 0,
    }];
    for link in LinkKind::ALL {
        p.topology.channels[0].link = link;
        let result = optimize(p);
        assert_eq!(result.baseline_cost, cost::report(p).unwrap().total_pj);
        assert_eq!(result.optimized_cost, 0.16);
        if link == LinkKind::HybridBond {
            assert_eq!(result.optimized.topology.regions, p.topology.regions);
            assert_eq!(result.optimized_cost, result.baseline_cost);
        }
    }
}

#[test]
fn inverse_traces_preserve_launch_direction_and_state() {
    let [_, diamond, _, _, _] = suite::cases().unwrap();
    let end = exec_forward(
        &diamond.program,
        &diamond.initial,
        SchedulePolicy::ClockDriven,
    )
    .unwrap();
    let inverse = diamond.program.invert().unwrap();
    let result = optimize(&inverse);
    assert!(result.channels.iter().all(|c| c.reverse));
    assert_eq!(result.buffers.n_min_live, 3);
    let witness = verify_rewrite_equivalence(&inverse, &result.optimized, &end.state).unwrap();
    assert_eq!(witness.backward_pairs, 16);
}

#[test]
fn refuse_invalid_overrides_malformed_traces_and_feedback() {
    let [linear, _, _, mut horizon, _] = suite::cases().unwrap();
    let err =
        |p: &SpatialProgram| optimize_spatial_program(p, SpatialOptConfig::default()).unwrap_err();
    assert_eq!(
        optimize_spatial_program(
            &linear.program,
            SpatialOptConfig {
                min_capacity: 0,
                ..Default::default()
            }
        )
        .unwrap_err(),
        Error::ZeroCapacity
    );
    horizon.program.regions[2].allows_horizon = false;
    assert!(matches!(
        err(&horizon.program),
        Error::Mir(SpatialError::HorizonRequired(..))
    ));
    let mut p = linear.program;
    p.topology.channels[0].capacity = 0;
    assert!(matches!(err(&p), Error::Mir(SpatialError::ZeroCapacity(_))));
    p.topology.channels[0].capacity = 1;
    let mut back = p.topology.channels[0].clone();
    std::mem::swap(&mut back.src, &mut back.dst);
    back.name = "feedback".into();
    back.id.0 += 1;
    let channel = back.id;
    p.topology.channels.push(back);
    wf::check(&p).unwrap();
    assert_eq!(err(&p), Error::Cycle);
    p.regions[0].ops.insert(0, Recv { channel, reg: 0 });
    p.regions[1].ops.push(Send { channel, reg: 1 });
    assert_eq!(err(&p), Error::Mir(SpatialError::Deadlock));
}

#[test]
fn verifier_rejects_invisible_edits_and_invalid_states() {
    let [linear, _, _, _, _] = suite::cases().unwrap();
    let mut p = linear.program.clone();
    p.regions[0].allows_horizon = true;
    assert_eq!(
        verify_rewrite_equivalence(&linear.program, &p, &linear.initial),
        Err(Error::Structure)
    );
    let invalid = SpatialOptConfig {
        initial: Some(SpatialState::default()),
        ..Default::default()
    };
    assert_eq!(
        optimize_spatial_program(&p, invalid),
        Err(Error::Mir(SpatialError::StateShape))
    );
}

#[test]
fn reports_replay_byte_for_byte_and_escape_fields() {
    let mut a = suite::run_suite().unwrap();
    let b = suite::run_suite().unwrap();
    assert_eq!(a.to_json(), b.to_json());
    assert_eq!(a.to_markdown(), b.to_markdown());
    for text in [a.to_json(), a.to_markdown()] {
        assert!(text.contains("[I] UNCALIBRATED"));
        assert!(!text.contains("-0.0"));
    }
    a.rows[0].workload = "a|\"\nb";
    a.rows[0].result.optimized_cost = -0.0;
    a.rows[1].result.optimized_cost = f64::INFINITY;
    let json = a.to_json();
    assert!(json.contains("a|\\\"\\nb"));
    assert!(json.contains("\"optimized_cost\":0,"));
    assert!(json.contains("\"optimized_cost\":null,"));
    assert!(a.to_markdown().contains("a&#124;"));
}

#[test]
fn empty_and_idle_networks_have_no_invented_work() {
    let empty = SpatialProgram::default();
    let result = optimize(&empty);
    assert_eq!(result.optimized, empty);
    assert_eq!(result.buffers.n_min_live, 0);
    let [mut linear, _, _, _, _] = suite::cases().unwrap();
    for r in &mut linear.program.regions {
        r.ops.clear();
    }
    let idle = optimize(&linear.program);
    assert_eq!(idle.optimized_cost, 0.0);
    assert_eq!(idle.channels[0].words, 0);
    assert_eq!(depths(&idle.optimized), [1]);
}

/// Independent edge-by-edge reference for simultaneous equal clocks.
/// Both actors observe the queues at the start of the clock edge.
fn unbounded_peaks(sends: &[usize], receives: &[usize]) -> [u64; 2] {
    let mut peak = [1; 2];
    let mut queued = [0; 2];
    let mut next = 0;
    for &src in sends {
        let dst = receives[next];
        let ready = queued[dst] > 0;
        queued[src] += 1;
        peak[src] = peak[src].max(queued[src]);
        if ready {
            queued[dst] -= 1;
            next += 1;
        }
    }
    peak
}

#[test]
fn all_balanced_interleavings_of_two_three_word_streams() {
    let [_, _, _, _, mut narrow] = suite::cases().unwrap();
    let p = &mut narrow.program;
    let orders: Vec<Vec<usize>> = (0_u32..64)
        .filter(|mask| mask.count_ones() == 3)
        .map(|mask| (0..6).map(|bit| ((mask >> bit) & 1) as usize).collect())
        .collect();
    assert_eq!(orders.len(), 20);
    for sends in &orders {
        for receives in &orders {
            p.regions[0].ops = sends
                .iter()
                .enumerate()
                .map(|(reg, &i)| Send {
                    channel: p.topology.channels[i].id,
                    reg,
                })
                .collect();
            p.regions[1].ops = receives
                .iter()
                .enumerate()
                .map(|(reg, &i)| Recv {
                    channel: p.topology.channels[i].id,
                    reg,
                })
                .collect();
            let result = optimize(p);
            assert_eq!(result.buffers.peaks, unbounded_peaks(sends, receives));
            let mut trial = p.clone();
            let min = (1..=3)
                .find(|&n| {
                    for ch in &mut trial.topology.channels {
                        ch.capacity = n;
                    }
                    exec_forward(&trial, &narrow.initial, SchedulePolicy::RoundRobin).is_ok()
                })
                .unwrap();
            assert_eq!(result.buffers.n_min_live, min as u64);
            for ch in &result.optimized.topology.channels {
                if ch.capacity > 1 {
                    prove_tight_liveness(&result.optimized, &narrow.initial, ch.id).unwrap();
                }
            }
        }
    }
}
