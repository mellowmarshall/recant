#![doc = "Live spatial PISA-T translation validation and emulator replays."]

#[path = "../../examples/spatial_pisa_certs/suite.rs"]
mod suite;

use recant_backend::spatial::{
    SpatialBackendError, lower_spatial_to_pisa, run_lowered_forward, run_lowered_roundtrip,
};
use recant_emu::machine::Trap;
use recant_mir::spatial::{
    ChannelId, ChannelOp, RegionId, SchedulePolicy::*, SpatialError, SpatialState, exec_forward,
};
use recant_opt::spatial_mir_opt::{Objective::*, SpatialOptConfig, optimize_spatial_program};
use recant_smt::cert::Outcome;
use recant_smt::solver;
use recant_smt::spatial_l13_cert::SPATIAL_RLIMIT;
use recant_smt::spatial_pisa::{Mutant, Obligation::*, Translation};
use std::collections::BTreeMap;
use suite::networks::{burst, cases, commit, linear};

#[test]
fn live_certificates_and_replayed_binary_mutants() {
    assert_eq!(solver::version(), "5.3.3");
    let mut totals = BTreeMap::new();
    for row in suite::run().unwrap() {
        let v = row.verdict;
        assert!(row.instructions > 1 && row.words > 0);
        assert!(!row.network.is_empty() && !row.policy.is_empty() && !row.property.is_empty());
        assert!(v.query.starts_with("(set-logic QF_BV)\n"));
        assert_eq!(v.query.matches("(check-sat)\n").count(), 2);
        let (sat, claim) = v.query.split_once("(check-sat)\n(reset)\n").unwrap();
        assert!(
            claim
                .strip_prefix(sat)
                .unwrap()
                .starts_with("(assert (! (not ")
        );
        assert!(v.rlimit > 0 && v.rlimit <= SPATIAL_RLIMIT);
        let key = match v.outcome {
            Outcome::Proved => row.pipeline,
            Outcome::Refuted(model) => {
                assert_eq!(model.len(), sat.matches("(declare-const ").count());
                "mutant"
            }
            outcome => panic!("{outcome:?}"),
        };
        *totals.entry(key).or_insert(0) += 1;
    }
    assert_eq!(
        totals,
        BTreeMap::from([
            ("direct", 39),
            ("min_energy", 39),
            ("min_edp", 39),
            ("mutant", 14),
        ])
    );
}

#[test]
fn nonzero_examples_match_the_backend_projection_and_reversal_policy() {
    for case in cases().unwrap() {
        let p = &case.program;
        let mut initial = case.initial.clone();
        let index = usize::from(case.name == "inverse_u16");
        let source = p.regions[index].region;
        for (i, word) in initial
            .registers
            .get_mut(&source)
            .unwrap()
            .iter_mut()
            .enumerate()
        {
            *word = if p.topology.channels[0].word_bits < 32 {
                255 - i as u32
            } else {
                u32::MAX - i as u32
            };
        }
        let mir = exec_forward(p, &initial, RoundRobin).unwrap();
        for objective in [None, Some(MinEnergy), Some(MinEdp)] {
            let t = Translation::new(p, &initial, case.policy, objective).unwrap();
            let run = run_lowered_forward(t.image(), &initial).unwrap();
            assert_eq!(run.execution.state, mir.state);
            assert_eq!(run.execution.committed, mir.committed);
            assert_eq!(run.execution.transfers, mir.transfers);
            let reverse = run_lowered_roundtrip(t.image(), &initial);
            if mir.committed.is_empty() {
                let result = reverse.unwrap();
                assert_eq!(result.backward_steps, run.forward_steps);
                assert_eq!(result.restored.unwrap().pc, 0);
            } else {
                assert_eq!(
                    reverse.unwrap_err(),
                    SpatialBackendError::IrreversibleCommit(ChannelId(0))
                );
            }
        }
    }
}

#[test]
fn optimized_images_use_resized_slots_but_the_original_specification() {
    let p = burst(4, 32);
    let mut initial = SpatialState::zeroed(&p.topology).unwrap();
    initial
        .channels
        .get_mut(&ChannelId(0))
        .unwrap()
        .extend([1, 2]);
    for objective in [MinEnergy, MinEdp] {
        let config = SpatialOptConfig {
            objective,
            initial: Some(initial.clone()),
            ..Default::default()
        };
        let optimized = optimize_spatial_program(&p, config).unwrap().optimized;
        let lowered = lower_spatial_to_pisa(&optimized, ClockDriven).unwrap();
        let image = lowered.for_input(&initial).unwrap();
        let t = Translation::new(&p, &initial, ClockDriven, Some(objective)).unwrap();
        assert_eq!(t.image().words, image.words);
        assert_eq!(t.image().memory().channels[&ChannelId(0)].len(), 2);
        let proof = t.prove(Forward).unwrap();
        assert_eq!(proof.outcome, Outcome::Proved);
        assert!(proof.query.contains("capacity 4 width 32"));
        assert_eq!(proof.query.matches("(declare-const fifo_init_").count(), 4);
        assert_eq!(proof.query.matches("(declare-const r_init_").count(), 36);
    }
}

#[test]
fn specialization_depends_on_lengths_only_and_rejects_bad_shapes() {
    let p = burst(3, 8);
    let mut a = SpatialState::zeroed(&p.topology).unwrap();
    a.channels.get_mut(&ChannelId(0)).unwrap().extend([0, 1, 2]);
    let mut b = a.clone();
    b.channels.get_mut(&ChannelId(0)).unwrap()[0] = 256;
    b.registers.get_mut(&RegionId(20)).unwrap()[1] = u32::MAX;
    let t = Translation::new(&p, &a, ConsumerFirst, None).unwrap();
    let u = Translation::new(&p, &b, ConsumerFirst, None).unwrap();
    assert_eq!(
        t.prove(Forward).unwrap().query,
        u.prove(Forward).unwrap().query
    );
    assert!(matches!(
        exec_forward(&p, &b, RoundRobin),
        Err(SpatialError::WordTooWide(..))
    ));
    assert!(matches!(
        run_lowered_forward(u.image(), &b),
        Err(SpatialBackendError::Trap {
            trap: Trap::TNull,
            ..
        })
    ));
    b.channels.get_mut(&ChannelId(0)).unwrap().push_back(0);
    assert!(Translation::new(&p, &b, ConsumerFirst, None).is_err());
    a.registers.clear();
    assert!(Translation::new(&p, &a, RoundRobin, None).is_err());
}

#[test]
fn a_contradictory_trace_cannot_prove_lowering_or_reversal() {
    let mut p = burst(2, 8);
    let consumer = &mut p.regions[1].ops;
    consumer[1] = consumer[0];
    consumer.insert(1, ChannelOp::AddImm { reg: 0, imm: 256 });
    let initial = SpatialState::zeroed(&p.topology).unwrap();
    let t = Translation::new(&p, &initial, RoundRobin, None).unwrap();
    for check in [Forward, Backward] {
        assert_eq!(t.prove(check).unwrap().outcome, Outcome::Vacuous);
    }
    assert_eq!(t.prove(NullGuards).unwrap().outcome, Outcome::Proved);
}

#[test]
fn dirty_spare_slot_is_refuted_with_three_resident_words() {
    let p = burst(4, 32);
    let mut initial = SpatialState::zeroed(&p.topology).unwrap();
    initial
        .channels
        .get_mut(&ChannelId(0))
        .unwrap()
        .extend(0..3);
    let t = Translation::new(&p, &initial, ProducerFirst, None).unwrap();
    assert!(matches!(
        t.challenge(Mutant::DirtySlot).unwrap().outcome,
        Outcome::Refuted(_)
    ));
}

#[test]
fn guard_queries_require_a_rejection_and_mutants_require_an_edit() {
    let mut p = commit();
    p.regions[1].ops[0] = ChannelOp::Commit {
        channel: ChannelId(0),
    };
    let initial = SpatialState::zeroed(&p.topology).unwrap();
    let t = Translation::new(&p, &initial, RoundRobin, None).unwrap();
    assert_eq!(t.prove(NullGuards).unwrap().outcome, Outcome::Vacuous);
    assert_eq!(t.prove(Backward).unwrap().outcome, Outcome::Proved);
    assert!(t.challenge(Mutant::DropWidth).is_err());
    assert!(t.challenge(Mutant::Subtract).is_err());

    let p = linear();
    let initial = SpatialState::zeroed(&p.topology).unwrap();
    let t = Translation::new(&p, &initial, RoundRobin, None).unwrap();
    assert!(t.challenge(Mutant::BypassCommit).is_err());
}

#[test]
fn a_failed_receive_is_tnull_even_with_a_zero_payload() {
    let p = linear();
    let mut initial = SpatialState::zeroed(&p.topology).unwrap();
    initial.registers.get_mut(&RegionId(20)).unwrap()[0] = 0x8123_4567u32.wrapping_neg();
    initial.registers.get_mut(&RegionId(17)).unwrap()[0] = 1;
    let t = Translation::new(&p, &initial, ProducerFirst, None).unwrap();
    assert!(matches!(
        exec_forward(&p, &initial, RoundRobin),
        Err(SpatialError::NonZeroTarget(..))
    ));
    assert!(matches!(
        run_lowered_forward(t.image(), &initial),
        Err(SpatialBackendError::Trap {
            trap: Trap::TNull,
            ..
        })
    ));
    assert_eq!(t.prove(NullGuards).unwrap().outcome, Outcome::Proved);
}
