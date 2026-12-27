#![doc = "Edition 2028 FIFO, clock, retiming and reversal checks against MIR and PISA-T."]

#[path = "support/spatial_bursts.rs"]
mod spatial_bursts;

use recant_ast::runs::{Outcome, runs_with_io};
use recant_backend::spatial_opt;
use recant_mir::spatial::{
    ChannelOp::*, SchedulePolicy, SpatialError, SpatialProgram, SpatialState, exec_backward,
    exec_forward, wf,
};
use recant_mir::spatial_ast::{SpatialAstError, lower_program};
use recant_mir::spatial_declarations;
use recant_opt::spatial_mir_opt::{Objective, SpatialOptConfig, suite};
use recant_opt::spatial_retime::{
    Error, MAX_SEARCH_STATES, Timing, allocate, measure, minimum_capacities, optimize, retime,
    run_suite, verify,
};
use recant_opt::spatial_rewrite::{benchmarks, rewrite_spatial_program};

fn depths(p: &SpatialProgram) -> Vec<usize> {
    p.topology.channels.iter().map(|ch| ch.capacity).collect()
}

fn parity(a: &SpatialProgram, b: &SpatialProgram, initial: &SpatialState) {
    wf::check(b).unwrap();
    let proof = verify(a, b, initial).unwrap();
    assert_eq!(proof.forward_policies, 4);
    for policy in SchedulePolicy::ALL {
        let before = exec_forward(a, initial, policy).unwrap();
        let after = exec_forward(b, initial, policy).unwrap();
        assert_eq!(before.state, after.state);
        assert_eq!(before.transfers, after.transfers);
        assert_eq!(before.committed, after.committed);
        for back in SchedulePolicy::ALL {
            let x = exec_backward(a, &before.state, back);
            let y = exec_backward(b, &after.state, back);
            if before.committed.is_empty() {
                assert_eq!((proof.backward_pairs, proof.refused_pairs), (16, 0));
                let (x, y) = (x.unwrap(), y.unwrap());
                assert_eq!(x.state, *initial);
                assert_eq!(y.state, *initial);
                assert_eq!(x.transfers, y.transfers);
            } else {
                assert_eq!((proof.backward_pairs, proof.refused_pairs), (0, 16));
                let id = *before.committed.keys().next().unwrap();
                assert_eq!(x, Err(SpatialError::IrreversibleCommit(id)));
                assert_eq!(x, y);
            }
        }
    }
}

#[test]
fn every_critical_depth_has_a_deadlock_witness() {
    for (case, expected) in suite::cases().unwrap().into_iter().zip([
        vec![1],
        vec![3, 1, 3, 1],
        vec![1, 1, 1],
        vec![1, 1],
        vec![4, 1],
    ]) {
        let min = minimum_capacities(&case.program, &case.initial).unwrap();
        assert_eq!(depths(&min), expected);
        parity(&case.program, &min, &case.initial);
        for (i, ch) in min.topology.channels.iter().enumerate() {
            let mut trial = min.clone();
            trial.topology.channels[i].capacity -= 1;
            for policy in SchedulePolicy::ALL {
                let failure = if ch.capacity == 1 {
                    SpatialError::ZeroCapacity(ch.id)
                } else {
                    SpatialError::Deadlock
                };
                assert_eq!(exec_forward(&trial, &case.initial, policy), Err(failure));
            }
        }
    }
}

#[test]
fn independent_burst_pairs_exceed_the_exact_search_limit() {
    let (p, s) = spatial_bursts::simultaneous_bursts();
    wf::check(&p).unwrap();
    exec_forward(&p, &s, SchedulePolicy::ClockDriven).unwrap();
    let expected = Error::SearchLimit {
        limit: MAX_SEARCH_STATES,
    };
    assert_eq!(minimum_capacities(&p, &s).unwrap_err(), expected);
    assert_eq!(optimize(&p, &s, usize::MAX).unwrap_err(), expected);
}

#[test]
fn diamond_storage_is_globally_minimal_even_when_paths_trade_slots() {
    let [_, mut diamond, ..] = suite::cases().unwrap();
    let p = &mut diamond.program;
    let mut live = Vec::new();
    for left in 1..=7 {
        for right in 1..=7 {
            p.topology.channels[0].capacity = left;
            p.topology.channels[2].capacity = right;
            if exec_forward(p, &diamond.initial, SchedulePolicy::ClockDriven).is_ok() {
                live.push(left + right);
            }
        }
    }
    assert_eq!(live.iter().min(), Some(&6));
    assert_eq!(live.iter().filter(|&&n| n == 6).count(), 5);
    p.topology.channels.reverse();
    p.regions.rotate_left(2);
    let sized = minimum_capacities(p, &diamond.initial).unwrap();
    assert_eq!(depths(&sized), [1, 3, 1, 3]);
    let end = exec_forward(p, &diamond.initial, SchedulePolicy::ClockDriven).unwrap();
    let inverse = p.invert().unwrap();
    let result = optimize(&inverse, &end.state, 10).unwrap();
    parity(&inverse, &result.optimized, &end.state);
}

fn monotone(before: Timing, after: Timing) {
    assert!(after.makespan_ps <= before.makespan_ps);
    assert!(after.send_stalls <= before.send_stalls);
    assert!(after.stalls <= before.stalls);
}

#[test]
fn increasing_sram_never_increases_stalls_or_makespan() {
    for case in suite::cases().unwrap() {
        let (p, s) = (&case.program, &case.initial);
        let min = minimum_capacities(p, s).unwrap();
        let words: usize = depths(&min).iter().sum();
        let mut fixed = measure(&min, s).unwrap();
        let mut combined = fixed;
        for limit in [words, words + 2, words + 4, usize::MAX] {
            let allocated = allocate(p, s, limit).unwrap();
            assert_eq!(p.regions, allocated.regions);
            assert!(depths(&allocated).iter().sum::<usize>() <= limit);
            let next = measure(&allocated, s).unwrap();
            monotone(fixed, next);
            fixed = next;
            let result = optimize(p, s, limit).unwrap();
            assert_eq!(result.after, measure(&result.optimized, s).unwrap());
            assert!(depths(&result.optimized).iter().sum::<usize>() <= limit);
            monotone(combined, result.after);
            combined = result.after;
            parity(p, &result.optimized, s);
        }
        assert_eq!((fixed.send_stalls, combined.send_stalls), (0, 0));
        assert_eq!(fixed, measure(p, s).unwrap());
    }
}

#[test]
fn exact_equal_clock_edges_and_marginal_ties_use_channel_id() {
    let [_, _, mut case, ..] = suite::cases().unwrap();
    let p = &mut case.program;
    let middle = p.topology.channels.remove(1);
    case.initial.channels.remove(&middle.id);
    for (i, ch) in p.topology.channels.iter().enumerate() {
        let channel = ch.id;
        p.regions[2 * i].ops = (0..2).map(|reg| Send { channel, reg }).collect();
        p.regions[2 * i + 1].ops = (0..2).map(|reg| Recv { channel, reg }).collect();
    }
    for (limit, expected, makespan_ps, send_stalls, stalls) in [
        (2, [1, 1], 1600, 2, 6),
        (3, [1, 2], 1600, 1, 4),
        (4, [2, 2], 1200, 0, 2),
    ] {
        let a = allocate(p, &case.initial, limit).unwrap();
        assert_eq!(depths(&a), expected);
        assert_eq!(
            measure(&a, &case.initial).unwrap(),
            Timing {
                makespan_ps,
                send_stalls,
                stalls
            }
        );
    }
    p.topology.channels.reverse();
    assert_eq!(depths(&allocate(p, &case.initial, 3).unwrap()), [2, 1]);
    p.topology.regions[3].clock_period_ps = 100;
    assert_eq!(depths(&allocate(p, &case.initial, 3).unwrap()), [1, 2]);
}

#[test]
fn resident_tokens_replace_credits_and_survive_reversal() {
    let [_, _, _, _, mut case] = suite::cases().unwrap();
    let channel = case.program.topology.channels[0].id;
    case.initial
        .channels
        .get_mut(&channel)
        .unwrap()
        .extend([27, 28, 29]);
    let sized = minimum_capacities(&case.program, &case.initial).unwrap();
    assert_eq!(depths(&sized), [7, 1]);
    parity(&case.program, &sized, &case.initial);
    let mut smaller = sized.clone();
    smaller.topology.channels[0].capacity -= 1;
    assert_eq!(
        exec_forward(&smaller, &case.initial, SchedulePolicy::ClockDriven),
        Err(SpatialError::Deadlock)
    );
    let result = optimize(&case.program, &case.initial, 9).unwrap();
    parity(&case.program, &result.optimized, &case.initial);
}

#[test]
fn hoist_send_and_defer_receive_without_crossing_register_dependencies() {
    let [mut case, ..] = suite::cases().unwrap();
    let p = &mut case.program;
    let channel = p.topology.channels[0].id;
    let send = Send { channel, reg: 0 };
    let recv = Recv { channel, reg: 0 };
    let independent = AddImm { reg: 5, imm: 17 };
    let producer = [
        AddImm { reg: 0, imm: 1 },
        SwapReg { a: 2, b: 0 },
        XorReg { dst: 1, src: 0 },
    ];
    let consumer = RotlImm { reg: 0, bits: 5 };
    p.regions[0].ops = producer.to_vec();
    p.regions[0]
        .ops
        .extend([independent, independent, send, AddImm { reg: 0, imm: 3 }]);
    p.regions[1].ops = vec![recv, independent, independent, consumer];
    let after = retime(p, &case.initial).unwrap();
    assert_eq!(after.regions[0].ops[..3], producer);
    assert_eq!(after.regions[0].ops[3], send);
    assert_eq!(
        after.regions[1].ops,
        [independent, independent, recv, consumer]
    );
    let a = measure(p, &case.initial).unwrap();
    let b = measure(&after, &case.initial).unwrap();
    assert_eq!((a.stalls, b.stalls), (6, 2));
    assert_eq!((a.makespan_ps, b.makespan_ps), (4000, 2800));
    parity(p, &after, &case.initial);
    for hazard in 0..3 {
        let mut invalid = after.clone();
        invalid.regions[0].ops.swap(hazard, 3);
        assert_eq!(verify(p, &invalid, &case.initial), Err(Error::Structure));
    }
    let mut invalid = after.clone();
    invalid.regions[1].ops.swap(2, 3);
    assert_eq!(verify(p, &invalid, &case.initial), Err(Error::Structure));
}

#[test]
fn commit_fences_and_same_channel_order_hold_even_when_words_match() {
    let [_, _, _, mut case, _] = suite::cases().unwrap();
    let p = &mut case.program;
    let channel = p.topology.channels[1].id;
    let input = p.topology.channels[0].id;
    case.initial
        .registers
        .get_mut(&p.regions[0].region)
        .unwrap()
        .fill(0);
    p.regions[1].allows_horizon = true;
    p.regions[1].ops = vec![
        Recv {
            channel: input,
            reg: 0,
        },
        Commit { channel: input },
        Send { channel, reg: 0 },
        Recv {
            channel: input,
            reg: 1,
        },
        Send { channel, reg: 1 },
    ];
    p.regions[2].ops.truncate(2);
    let result = optimize(p, &case.initial, 8).unwrap();
    assert_eq!(result.proof.committed_words, 3);
    assert_eq!(result.proof.refused_pairs, 16);
    assert_eq!(
        result.optimized.regions[1].ops[1],
        Commit { channel: input }
    );
    let mut invalid = p.clone();
    invalid.regions[1].ops.swap(1, 2);
    assert_eq!(verify(p, &invalid, &case.initial), Err(Error::Structure));
    let mut invalid = p.clone();
    invalid.regions[0].ops.swap(0, 1);
    assert_eq!(verify(p, &invalid, &case.initial), Err(Error::Structure));
}

#[test]
fn invalid_inputs_and_cyclic_dependencies_fail_closed() {
    let [mut case, ..] = suite::cases().unwrap();
    let p = &mut case.program;
    let id = p.topology.channels[0].id;
    assert_eq!(
        optimize(p, &case.initial, 0),
        Err(Error::Budget {
            minimum: 1,
            available: 0
        })
    );
    assert_eq!(
        allocate(p, &case.initial, 0),
        Err(Error::Budget {
            minimum: 1,
            available: 0
        })
    );
    assert_eq!(
        retime(p, &SpatialState::default()),
        Err(Error::Mir(SpatialError::StateShape))
    );
    p.topology.channels[0].capacity = 0;
    assert_eq!(
        optimize(p, &case.initial, 2),
        Err(Error::Mir(SpatialError::ZeroCapacity(id)))
    );
    p.topology.channels[0].capacity = 1;
    let mut back = p.topology.channels[0].clone();
    std::mem::swap(&mut back.src, &mut back.dst);
    back.name = "feedback".into();
    back.id.0 += 1;
    let channel = back.id;
    p.topology.channels.push(back);
    p.regions[0].ops.insert(0, Recv { channel, reg: 0 });
    p.regions[1].ops.push(Send { channel, reg: 1 });
    assert_eq!(
        optimize(p, &case.initial, 8),
        Err(Error::Mir(SpatialError::Deadlock))
    );
}

#[test]
fn compose_after_relay_contraction_and_stream_coalescing() {
    let mut frames = 0;
    for case in benchmarks::cases().unwrap() {
        let rewrite = rewrite_spatial_program(
            &case.program,
            SpatialOptConfig {
                initial: Some(case.initial),
                objective: Objective::MinEdp,
                ..Default::default()
            },
        )
        .unwrap();
        frames += rewrite.frames.len();
        let p = &rewrite.placement.optimized;
        let result = optimize(p, &rewrite.initial, usize::MAX).unwrap();
        parity(p, &result.optimized, &rewrite.initial);
        let checked = spatial_opt::verify(
            case.name,
            &result.optimized,
            &rewrite.initial,
            SchedulePolicy::ClockDriven,
        )
        .unwrap();
        assert_eq!(checked.restored, result.proof.committed_words == 0);
    }
    assert_eq!(frames, 2);
}

#[test]
fn checked_in_edition_2028_vectors_preserve_stores_outputs_and_failures() {
    let mut counts = [0; 3];
    for source in [
        include_str!("../../../spec/lang/ed2028/pipeline_2stage.rc"),
        include_str!("../../../spec/lang/ed2028/hetero_links.rc"),
        include_str!("../../../spec/lang/ed2028/fft_islands.rc"),
        include_str!("../../../spec/lang/ed2028/commit_horizon.rc"),
    ] {
        let ast = recant_syntax::contracts::parse(source).unwrap();
        let graph = recant_syntax::spatial::parse(source).unwrap();
        let lowered = lower_program(&ast.program, &spatial_declarations!(ast, graph)).unwrap();
        let p = &lowered.program;
        for vector in runs_with_io(source).unwrap() {
            let start = &vector.run.start;
            let input = lowered.initial_state(start);
            let Outcome::Ok(expected) = vector.run.want else {
                match input {
                    Ok(state) => assert!(matches!(
                        optimize(p, &state, usize::MAX),
                        Err(Error::Mir(SpatialError::NonZeroTarget(..)))
                    )),
                    Err(e) => assert!(matches!(
                        e,
                        SpatialAstError::Spatial(SpatialError::CapacityExceeded(_))
                    )),
                }
                counts[2] += 1;
                continue;
            };
            let input = input.unwrap();
            let result = optimize(p, &input, usize::MAX).unwrap();
            let b = &result.optimized;
            parity(p, b, &input);
            let run = exec_forward(b, &input, SchedulePolicy::ClockDriven).unwrap();
            assert_eq!(lowered.final_store(start, &run).unwrap(), expected);
            assert_eq!(lowered.output_words(&run).unwrap(), vector.output);
            let machine =
                spatial_opt::verify("edition_2028", b, &input, SchedulePolicy::ClockDriven)
                    .unwrap();
            assert_eq!(machine.restored, !vector.run.horizon);
            counts[usize::from(vector.run.horizon)] += 1;
        }
    }
    assert_eq!(counts, [4, 1, 2]);
}

#[test]
fn deterministic_reports_include_real_costs_and_execution_proofs() {
    let mut a = run_suite().unwrap();
    let b = run_suite().unwrap();
    assert_eq!(a.to_json(), b.to_json());
    assert_eq!(a.to_markdown(), b.to_markdown());
    assert_eq!(a.rows.len(), 6);
    for row in &a.rows {
        let result = &row.result;
        monotone(result.before, result.after);
        assert_eq!(result.after.send_stalls, 0);
        assert!(row.steps.iter().all(|&steps| steps > 0));
        assert!(row.edp_js[1] <= row.edp_js[0]);
        assert!(row.energy_pj > 0.0);
    }
    assert_eq!(a.rows[1].result.before.stalls, 78);
    assert_eq!(a.rows[1].result.after.stalls, 17);
    assert!(a.to_json().contains("\"refused_pairs\":16"));
    assert!(a.to_markdown().contains("2450 → 1250"));
    a.rows[0].workload = "a|b\"\n".into();
    a.rows[0].energy_pj = f64::INFINITY;
    a.rows[0].edp_js = [f64::NAN, f64::NEG_INFINITY];
    assert!(a.to_json().contains("a|b\\\"\\n"));
    assert!(a.to_json().contains("\"energy_pj\":null"));
    assert!(a.to_markdown().contains("a&#124;b"));
    assert!(a.to_markdown().contains("| null | null → null |"));
}

#[test]
fn all_two_stream_burst_orders_match_exhaustive_mir_minima() {
    let [_, _, _, _, mut case] = suite::cases().unwrap();
    let p = &mut case.program;
    let orders: Vec<_> = (0u32..32).filter(|m| m.count_ones() == 2).collect();
    let id = p.topology.channels[0].id;
    for resident in [0, 2] {
        case.initial
            .channels
            .get_mut(&id)
            .unwrap()
            .resize(resident, 11);
        for &send in &orders {
            for &recv in &orders {
                let channel =
                    |mask: u32, reg: usize| p.topology.channels[((mask >> reg) & 1) as usize].id;
                p.regions[0].ops = (0..5)
                    .map(|reg| Send {
                        channel: channel(send, reg),
                        reg,
                    })
                    .collect();
                p.regions[1].ops = (0..5)
                    .map(|reg| Recv {
                        channel: channel(recv, reg),
                        reg,
                    })
                    .collect();
                let mut trial = p.clone();
                let mut minimum = usize::MAX;
                for a in 1..=3 + resident {
                    for b in 1..=2 {
                        trial.topology.channels[0].capacity = a;
                        trial.topology.channels[1].capacity = b;
                        if exec_forward(&trial, &case.initial, SchedulePolicy::RoundRobin).is_ok() {
                            minimum = minimum.min(a + b);
                        }
                    }
                }
                let sized = minimum_capacities(p, &case.initial).unwrap();
                assert_eq!(depths(&sized).iter().sum::<usize>(), minimum);
            }
        }
    }
}

#[test]
fn idle_queues_keep_resident_words_and_empty_batches_need_no_storage() {
    let empty = optimize(&SpatialProgram::default(), &SpatialState::default(), 0).unwrap();
    assert_eq!(empty.after, Timing::default());
    assert!(empty.minimum.is_empty());
    let [mut case, ..] = suite::cases().unwrap();
    for region in &mut case.program.regions {
        region.ops.clear();
    }
    let id = case.program.topology.channels[0].id;
    case.initial
        .channels
        .get_mut(&id)
        .unwrap()
        .extend([9, 8, 7]);
    let result = optimize(&case.program, &case.initial, 3).unwrap();
    assert_eq!(depths(&result.optimized), [3]);
    assert_eq!(result.after, Timing::default());
}
