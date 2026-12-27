use super::*;
use crate::spatial_mir_opt::prove_tight_liveness;
use benchmarks::{Case, cases};
use recant_mir::spatial::{
    ChannelId, ChannelOp::*, LinkKind, SchedulePolicy, SpatialError, SpatialState, exec_backward,
    exec_forward, wf,
};
use recant_mir::target::TargetArch::OpticalMzi;

fn config(case: &Case) -> SpatialOptConfig {
    SpatialOptConfig {
        initial: Some(case.initial.clone()),
        objective: Objective::MinEdp,
        ..Default::default()
    }
}

#[test]
fn fixed_point_wraps_and_uses_exact_operands() {
    let xor = XorReg { dst: 1, src: 0 };
    let swap = SwapReg { a: 0, b: 1 };
    let mut ops = vec![
        AddImm {
            reg: 2,
            imm: u32::MAX,
        },
        xor,
        swap,
        AddImm { reg: 0, imm: 0 },
        SwapReg { a: 1, b: 0 },
        SwapReg { a: 1, b: 1 },
        xor,
        AddImm { reg: 2, imm: 4 },
        RotlImm { reg: 0, bits: 32 },
        RotlImm {
            reg: 1,
            bits: u32::MAX,
        },
        RotlImm { reg: 1, bits: 5 },
        swap,
        swap,
        AddImm { reg: 0, imm: 1 },
        AddImm {
            reg: 0,
            imm: u32::MAX,
        },
    ];
    assert_eq!(simplify(&mut ops), 13);
    assert_eq!(
        ops,
        [AddImm { reg: 2, imm: 3 }, RotlImm { reg: 1, bits: 4 }]
    );
    assert_eq!(simplify(&mut ops), 0);
    let mut distinct = vec![
        xor,
        XorReg { dst: 0, src: 1 },
        XorReg { dst: 0, src: 2 },
        swap,
        SwapReg { a: 1, b: 2 },
        AddImm { reg: 1, imm: 1 },
        AddImm {
            reg: 2,
            imm: u32::MAX,
        },
        RotlImm { reg: 1, bits: 13 },
        RotlImm { reg: 2, bits: 19 },
    ];
    let original = distinct.clone();
    assert_eq!(simplify(&mut distinct), 0);
    assert_eq!(distinct, original);
}

#[test]
fn all_channel_operations_are_barriers() {
    let channel = ChannelId(3);
    let reg = 1;
    for barrier in [
        Send { channel, reg },
        Recv { channel, reg },
        Commit { channel },
        Unsend { channel, reg },
        Unrecv { channel, reg },
    ] {
        let xor = XorReg { dst: 0, src: 1 };
        let mut ops = vec![xor, barrier, xor];
        assert_eq!(simplify(&mut ops), 0);
        assert_eq!(ops, [xor, barrier, xor]);
    }
}

#[test]
fn invalid_original_guards_are_never_optimized_away() {
    let [mut pipeline, _, mut sensor, _, _] = cases().unwrap();
    let r = &mut pipeline.program.regions[0];
    let id = r.region;
    r.ops.insert(0, AddImm { reg: 10, imm: 0 });
    assert_eq!(
        rewrite_spatial_program(&pipeline.program, config(&pipeline)),
        Err(Error::Mir(SpatialError::RegisterOutOfBounds(id, 10)))
    );
    let ch = sensor.program.topology.channels[0].id;
    sensor.program.regions[0].ops = vec![
        Send {
            channel: ch,
            reg: 0,
        },
        Send {
            channel: ch,
            reg: 1,
        },
    ];
    sensor.program.regions[2].ops.clear();
    assert_eq!(
        rewrite_spatial_program(&sensor.program, config(&sensor)),
        Err(Error::Mir(SpatialError::WordTooWide(ch, 0x8000_ffff)))
    );
}

#[test]
fn relay_filters_dirty_state_residents_width_changes_and_extra_ports() {
    let [_, _, _, _, mut c] = cases().unwrap();
    let untouched = |state: &SpatialState, p: &recant_mir::spatial::SpatialProgram| {
        let mut trial = p.clone();
        let mut projected = state.clone();
        exec_forward(p, state, SchedulePolicy::ClockDriven).unwrap();
        assert!(relay::contract(&mut trial, &mut projected).is_empty());
        assert_eq!((&trial, &projected), (p, state));
    };
    let p = &mut c.program;
    let mut live = c.initial.clone();
    live.registers.get_mut(&p.regions[1].region).unwrap()[9] = 42;
    untouched(&live, p);
    for ch in &p.topology.channels {
        let mut resident = c.initial.clone();
        resident.channels.get_mut(&ch.id).unwrap().push_back(5);
        untouched(&resident, p);
    }
    p.topology.channels[1].word_bits = 32;
    untouched(&c.initial, p);
    p.topology.channels[1].word_bits = 16;
    let mut extra = p.topology.channels[0].clone();
    extra.id = ChannelId(99);
    extra.name = "idle".into();
    c.initial.channels.insert(extra.id, Default::default());
    p.topology.channels.push(extra);
    untouched(&c.initial, p);
}

#[test]
fn relay_rejects_arithmetic_commits_wrong_registers_and_self_loops() {
    let [_, _, _, _, c] = cases().unwrap();
    let mut p = c.program.clone();
    let input = p.topology.channels[0].id;
    let output = p.topology.channels[1].id;
    for op in [AddImm { reg: 0, imm: 1 }, RotlImm { reg: 0, bits: 7 }] {
        let mut impure = p.clone();
        impure.regions[1].ops.insert(1, op);
        assert!(relay::contract(&mut impure, &mut c.initial.clone()).is_empty());
    }
    for (i, op) in [
        (6, Commit { channel: input }),
        (
            7,
            Send {
                channel: output,
                reg: 1,
            },
        ),
    ] {
        let mut impure = p.clone();
        impure.regions[1].allows_horizon = true;
        impure.regions[1].ops[i] = op;
        let result = rewrite_spatial_program(&impure, config(&c)).unwrap();
        assert!(result.contractions.is_empty());
    }
    let sink = p.regions.pop().unwrap();
    p.topology.regions.pop();
    p.topology.channels[1].dst = p.regions[0].region;
    p.regions[0].allows_horizon = true;
    p.regions[0].ops.extend(sink.ops);
    let mut initial = c.initial;
    initial.registers.remove(&sink.region);
    wf::check(&p).unwrap();
    assert!(relay::contract(&mut p, &mut initial).is_empty());
}

#[test]
fn contraction_prices_legal_ports_and_preserves_the_relay_credit() {
    let [mut c, mut chain, _, _, _] = cases().unwrap();
    let p = &mut chain.program;
    p.regions.reverse();
    p.topology.channels.reverse();
    let mut state = chain.initial.clone();
    assert_eq!(relay::contract(p, &mut state).len(), 2);
    assert_eq!(p.topology.channels.len(), 1);
    assert_eq!(p.topology.channels[0].link, LinkKind::OpticalWdm);
    assert_eq!(p.topology.channels[0].capacity, 6);
    wf::check(p).unwrap();
    let p = &mut c.program;
    for r in &mut p.regions {
        simplify(&mut r.ops);
    }
    for ch in &mut p.topology.channels {
        ch.capacity = 1;
    }
    p.topology.regions[2].clock_period_ps = 173;
    assert_eq!(relay::contract(p, &mut c.initial).len(), 1);
    let direct = &p.topology.channels[0];
    assert_eq!(direct.link, LinkKind::HybridBond);
    assert_eq!(direct.capacity, 3);
    wf::check(p).unwrap();
}

#[test]
fn placed_batches_match_all_schedules_including_exact_commit_errors() {
    for c in cases().unwrap() {
        let result = rewrite_spatial_program(&c.program, config(&c)).unwrap();
        let p = &result.placement.optimized;
        wf::check(p).unwrap();
        for ch in &p.topology.channels {
            let spec = |id| p.topology.regions.iter().find(|r| r.id == id).unwrap();
            let (a, b) = (spec(ch.src), spec(ch.dst));
            if a.arch == OpticalMzi || b.arch == OpticalMzi {
                assert_eq!(ch.link, LinkKind::OpticalWdm);
            }
            if a.clock_period_ps != b.clock_period_ps {
                assert_ne!(ch.link, LinkKind::SyncWire);
            }
            if ch.capacity > 1 {
                prove_tight_liveness(p, &result.initial, ch.id).unwrap();
            }
        }
        let reference = exec_forward(&c.program, &c.initial, SchedulePolicy::RoundRobin).unwrap();
        for forward in SchedulePolicy::ALL {
            let got = exec_forward(p, &result.initial, forward).unwrap();
            for (id, words) in &got.state.registers {
                assert_eq!(words, &reference.state.registers[id]);
            }
            assert_eq!(got.committed, reference.committed);
            for backward in SchedulePolicy::ALL {
                let back = exec_backward(p, &got.state, backward);
                if c.name == "commit_horizon" {
                    let ch = c.program.topology.channels[1].id;
                    assert_eq!(got.committed[&ch], [0xffff, 0, 0x8000, 0xff]);
                    assert_eq!(back, Err(SpatialError::IrreversibleCommit(ch)));
                } else {
                    assert_eq!(back.unwrap().state, result.initial);
                }
            }
        }
    }
}

#[test]
fn resident_stream_stays_narrow_and_other_stream_can_pack() {
    let [_, _, mut c, _, _] = cases().unwrap();
    let id = c.program.topology.channels[0].id;
    c.initial.channels.get_mut(&id).unwrap().extend([42, 9]);
    let mut config = config(&c);
    config.min_capacity = 5;
    let result = rewrite_spatial_program(&c.program, config).unwrap();
    assert!(!result.frames.contains_key(&id));
    assert_eq!(
        result.frames.get(&c.program.topology.channels[1].id),
        Some(&8)
    );
    assert_eq!(result.proof.backward_pairs, 16);
    let p = &result.placement.optimized;
    assert!(p.topology.channels.iter().all(|ch| ch.capacity >= 5));
    assert_eq!(p.topology.channels[0].word_bits, 16);
    let run = exec_forward(p, &result.initial, SchedulePolicy::ProducerFirst).unwrap();
    assert_eq!(run.state.channels[&id], [0xffff, 0x8000]);
}

#[test]
fn suite_requires_strict_wins_and_records_the_policy_matrices() {
    let report = benchmarks::run_suite().unwrap();
    assert_eq!(report.rows.len(), 20);
    for row in &report.rows {
        assert_eq!(row.proof.forward_policies, 4);
        let counts = (
            row.proof.backward_pairs,
            row.proof.refused_pairs,
            row.proof.committed_words,
        );
        assert_eq!(
            counts,
            if row.workload == "commit_horizon" {
                (0, 16, 4)
            } else {
                (16, 0, 0)
            }
        );
        assert!(row.after.energy_pj < row.before.energy_pj);
        assert!(row.after.edp < row.before.edp);
        assert!(row.after.eoe < row.before.eoe);
        assert!(row.after.slots < row.before.slots);
        let frames = row.workload == "sensor_streams" && row.objective == Objective::MinEdp;
        assert_eq!(row.framed, if frames { 2 } else { 0 });
        if frames {
            assert_eq!((row.before.words, row.after.words), (6, 2));
        }
        if row.workload == "redundant_pipeline" {
            assert_eq!((row.simplified, row.relays), (36, 1));
            assert_eq!((row.before.instructions, row.after.instructions), (56, 12));
        }
        if row.workload == "four_island_chain" {
            assert_eq!((row.relays, row.after.channels, row.after.words), (2, 1, 6));
        }
    }
}

#[test]
fn reports_are_deterministic_and_escape_untrusted_labels() {
    let mut a = benchmarks::run_suite().unwrap();
    let b = benchmarks::run_suite().unwrap();
    assert_eq!(a.to_json(), b.to_json());
    assert_eq!(a.to_markdown(), b.to_markdown());
    a.rows.truncate(1);
    a.rows[0].workload = "x|<a>&\n\u{0}\"\\";
    a.rows[0].after.energy_pj = f64::NAN;
    let json = a.to_json();
    let md = a.to_markdown();
    assert!(json.contains(PROVENANCE) && md.contains(PROVENANCE));
    assert!(json.contains(r#"x|\u003ca\u003e\u0026\n\u0000\"\\"#));
    assert!(json.contains("\"energy_pj\":null"));
    assert!(md.contains(r"x&#124;&#60;a&#62;&#38;\u000a\u0000"));
    assert_eq!(md.lines().filter(|l| l.starts_with('|')).count(), 3);
}

#[test]
fn verification_rejects_divergent_streams_even_if_final_registers_agree() {
    let [mut c, _, _, _, _] = cases().unwrap();
    let p = &mut c.program;
    let mut changed = p.clone();
    changed.regions[0].ops.insert(0, AddImm { reg: 0, imm: 1 });
    changed.regions[2].ops.push(AddImm {
        reg: 0,
        imm: u32::MAX,
    });
    let run = |program| exec_forward(program, &c.initial, SchedulePolicy::ConsumerFirst).unwrap();
    assert_eq!(run(p).state, run(&changed).state);
    assert_eq!(
        verify::prove(
            p,
            &c.initial,
            &changed,
            &c.initial,
            &[],
            &Default::default()
        ),
        Err(Error::ForwardMismatch)
    );
}

#[test]
fn reverse_traces_keep_inverse_channel_operations_and_resident_state() {
    let [_, mut c, _, _, _] = cases().unwrap();
    for ch in &c.program.topology.channels {
        c.initial
            .channels
            .get_mut(&ch.id)
            .unwrap()
            .push_back(ch.id.0);
    }
    let end = exec_forward(&c.program, &c.initial, SchedulePolicy::RoundRobin)
        .unwrap()
        .state;
    let inverse = c.program.invert().unwrap();
    let result = rewrite_spatial_program(
        &inverse,
        SpatialOptConfig {
            initial: Some(end),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(result.contractions.is_empty() && result.frames.is_empty());
    assert_eq!(result.placement.optimized.regions, inverse.regions);
    let run = exec_forward(
        &result.placement.optimized,
        &result.initial,
        SchedulePolicy::ClockDriven,
    )
    .unwrap();
    assert_eq!(run.state, c.initial);
    assert_eq!(result.proof.backward_pairs, 16);
}
