#![doc = "Live program certificates, concrete model replay and differential execution."]

#[path = "../examples/spatial_prog_certs/suite.rs"]
mod suite;

use recant_mir::spatial::{
    ChannelId, ChannelOp::*, RegionId, SchedulePolicy as MirPolicy, SpatialError, SpatialProgram,
    SpatialState, exec_forward,
};
use recant_smt::cert::{Cex, Outcome};
use recant_smt::model::Val;
use recant_smt::smtlib::{and, eq, lit, not};
use recant_smt::solver::{ATTEMPT_RLIMIT, Z3};
use recant_smt::spatial_prog::{
    SchedulePolicy::{self, *},
    encode, prove_rewrite_equivalence, prove_roundtrip_identity, prove_schedule_invariance,
    replay::initial_state,
    schedule,
};
use std::collections::BTreeMap;
use suite::networks::*;

#[test]
fn live_certificates_and_independent_mir_replays() {
    let rows = suite::run().unwrap();
    let mut totals = BTreeMap::new();
    let mut mutants = mutants().into_iter();
    for row in rows {
        let v = row.verdict;
        assert!(v.query.starts_with("(set-logic QF_BV)\n"));
        assert_eq!(v.query.matches("(check-sat)\n").count(), 2);
        assert_eq!(v.query.matches("(reset)\n").count(), 1);
        assert!((1..=2_000_000).contains(&v.rlimit));
        *totals.entry(row.claim).or_insert(0) += 1;
        if row.claim != "mutant" {
            assert_eq!(
                v.outcome,
                Outcome::Proved,
                "{} {}",
                row.network,
                row.policies
            );
            continue;
        }
        let Outcome::Refuted(model) = v.outcome else {
            panic!("missing model")
        };
        let (name, p, q) = mutants.next().unwrap();
        assert_eq!(row.network, name);
        let input = initial_state(&p, &model, &[]).unwrap();
        let a = exec_forward(&p, &input, MirPolicy::RoundRobin).unwrap();
        let b = exec_forward(&q, &input, MirPolicy::RoundRobin);
        match name {
            "narrow_payload" => assert!(matches!(b, Err(SpatialError::WordTooWide(..)))),
            "dirty_target" => assert!(matches!(b, Err(SpatialError::NonZeroTarget(..)))),
            "commit_order" | "commit_channel" | "short_receipt" => {
                let b = b.unwrap();
                assert_ne!(a.committed, b.committed);
                assert_eq!(a.state, b.state);
            }
            _ => assert_ne!(a.state.registers, b.unwrap().state.registers, "{name}"),
        }
    }
    assert!(mutants.next().is_none());
    assert_eq!(
        totals,
        BTreeMap::from([
            ("schedule", 30),
            ("roundtrip", 27),
            ("rewrite", 3),
            ("mutant", 12)
        ])
    );
}

fn order(p: &SpatialProgram, policy: SchedulePolicy) -> Vec<RegionId> {
    schedule(p, policy)
        .unwrap()
        .into_iter()
        .map(|(id, _)| id)
        .collect()
}

#[test]
fn diamond_orders_match_mir_and_really_differ() {
    let p = diamond();
    let input = SpatialState::zeroed(&p.topology).unwrap();
    let normal = order(&p, RoundRobin);
    let reverse = order(&p, ReverseRoundRobin);
    let drain = order(&p, DrainConsumerFirst);
    assert_ne!(normal, reverse);
    assert_ne!(normal, drain);
    assert_ne!(reverse, drain);
    assert_eq!(
        normal,
        exec_forward(&p, &input, MirPolicy::RoundRobin)
            .unwrap()
            .schedule
    );
    assert_eq!(
        drain,
        exec_forward(&p, &input, MirPolicy::ConsumerFirst)
            .unwrap()
            .schedule
    );
    let mut reversed = p.clone();
    reversed.regions.reverse();
    assert_eq!(
        reverse,
        exec_forward(&reversed, &input, MirPolicy::RoundRobin)
            .unwrap()
            .schedule
    );
    let high = order(&p, HighestChannelFirst);
    assert_eq!(
        &high[..4],
        &[RegionId(0), RegionId(0), RegionId(2), RegionId(1)]
    );
    for policy in SchedulePolicy::ALL {
        assert_eq!(order(&p, policy), order(&p, policy));
    }
}

#[test]
fn capacity_controls_static_credit_and_ring_reuse() {
    for n in 1..=4 {
        let p = burst(n, 32);
        let ids = order(&p, HighestChannelFirst);
        assert_eq!(ids.len(), 18);
        assert_eq!(&ids[..n], vec![RegionId(0); n]);
        assert_eq!(ids[n], RegionId(1));
        let mut input = SpatialState::zeroed(&p.topology).unwrap();
        input
            .registers
            .get_mut(&RegionId(0))
            .unwrap()
            .copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8, 9]);
        let end = differential(&p, &input, HighestChannelFirst).unwrap();
        assert_eq!(end.registers[&RegionId(1)], input.registers[&RegionId(0)]);
        let mut inverse = p.invert().unwrap();
        inverse.regions.reverse();
        assert_eq!(
            &order(&inverse, HighestChannelFirst)[..n],
            vec![RegionId(1); n]
        );
        assert_eq!(
            differential(&inverse, &end, HighestChannelFirst).unwrap(),
            input
        );
    }
}

fn literal(word: u32) -> String {
    lit(32, u64::from(word))
}

/// Fix the symbolic inputs to one concrete state. Ask Z3 for a difference
/// in guards, registers or log values against MIR, including on failed runs.
fn differential(
    p: &SpatialProgram,
    input: &SpatialState,
    policy: SchedulePolicy,
) -> Option<SpatialState> {
    let mut encoded = encode(p, policy).unwrap();
    let script = &mut encoded.script;
    for (id, regs) in &input.registers {
        for (name, value) in encoded.inputs[id].iter().zip(regs) {
            script.assert(&eq(name, &literal(*value)));
        }
    }
    let trace = encoded.output;
    let run = exec_forward(p, input, MirPolicy::RoundRobin);
    let mut same = Vec::new();
    if let Ok(ref expected) = run {
        same.push(trace.no_trap());
        assert!(trace.resident().values().all(Vec::is_empty));
        for (id, regs) in &expected.state.registers {
            assert_eq!(trace.registers[id].len(), regs.len());
            for (term, value) in trace.registers[id].iter().zip(regs) {
                same.push(eq(term, &literal(*value)));
            }
        }
        assert!(trace.committed.keys().eq(expected.committed.keys()));
        for (id, words) in &expected.committed {
            assert_eq!(trace.committed[id].len(), words.len());
            for (term, value) in trace.committed[id].iter().zip(words) {
                same.push(eq(term, &literal(*value)));
            }
        }
    } else {
        same.push(not(&trace.no_trap()));
    }
    script.assert(&not(&and(&same)));
    script.raw("(check-sat)");
    let answer = Z3::from_env()
        .unwrap()
        .run_for(script.text(), ATTEMPT_RLIMIT)
        .unwrap();
    assert_eq!(
        answer.stdout.trim(),
        "unsat",
        "{policy:?}: {}",
        script.text()
    );
    run.ok().map(|r| r.state)
}

#[test]
fn arithmetic_commit_and_inverse_agree_with_mir_on_nonzero_words() {
    for p in [linear(), diamond(), pipeline(), horizon()] {
        let mut initial = SpatialState::zeroed(&p.topology).unwrap();
        for (idx, word) in initial
            .registers
            .get_mut(&RegionId(0))
            .unwrap()
            .iter_mut()
            .enumerate()
        {
            *word = (u32::MAX - 3).rotate_left(idx as u32 * 11);
        }
        if p == linear() {
            initial.registers.get_mut(&RegionId(1)).unwrap()[1] = 0x81fe_0275;
        }
        for policy in SchedulePolicy::ALL {
            let end = differential(&p, &initial, policy).unwrap();
            if let Ok(inverse) = p.invert() {
                assert_eq!(differential(&inverse, &end, policy).unwrap(), initial);
            }
        }
    }
}

#[test]
fn dynamic_width_and_zero_guards_apply_at_the_operation() {
    for width in [1, 8, 16, 31, 32, 64] {
        let mut p = burst(3, width);
        p.regions[0].ops.insert(0, AddImm { reg: 0, imm: 1 });
        p.regions[1].ops.insert(0, AddImm { reg: 0, imm: 1 });
        let mut input = SpatialState::zeroed(&p.topology).unwrap();
        input.registers.get_mut(&RegionId(0)).unwrap()[0] = u32::MAX;
        assert!(differential(&p, &input, RoundRobin).is_none());
        input.registers.get_mut(&RegionId(1)).unwrap()[0] = u32::MAX;
        let end = differential(&p, &input, RoundRobin).unwrap();
        let inv = p.invert().unwrap();
        assert_eq!(differential(&inv, &end, ReverseRoundRobin).unwrap(), input);
        let mut dirty = end.clone();
        dirty.registers.get_mut(&RegionId(0)).unwrap()[0] = 1;
        assert!(differential(&inv, &dirty, DrainConsumerFirst).is_none());
        if width < 32 {
            let max = (1u32 << width) - 1;
            input.registers.get_mut(&RegionId(0)).unwrap()[0] = max - 1;
            let mut wide = differential(&p, &input, HighestChannelFirst).unwrap();
            wide.registers.get_mut(&RegionId(1)).unwrap()[0] += 1;
            assert!(differential(&inv, &wide, ReverseRoundRobin).is_none());
            input.registers.get_mut(&RegionId(0)).unwrap()[0] = max;
            assert!(differential(&p, &input, HighestChannelFirst).is_none());
        }
    }
}

#[test]
fn contradictions_are_vacuous_and_domain_changes_refute_in_both_directions() {
    let mut p = burst(1, 8);
    p.regions[0].ops.insert(0, AddImm { reg: 0, imm: 256 });
    let zero = [(RegionId(0), 0)];
    for v in [
        prove_schedule_invariance(&p, RoundRobin, ReverseRoundRobin, &zero),
        prove_roundtrip_identity(&p, RoundRobin, HighestChannelFirst, &zero),
        prove_rewrite_equivalence(&p, &p, DrainConsumerFirst, &zero),
    ] {
        assert_eq!(v.unwrap().outcome, Outcome::Vacuous);
    }
    let q = burst(2, 16);
    for (a, b) in [(&p, &q), (&q, &p)] {
        let v = prove_rewrite_equivalence(a, b, HighestChannelFirst, &[]).unwrap();
        assert!(matches!(v.outcome, Outcome::Refuted(_)));
    }
}

#[test]
fn malformed_programs_and_state_interfaces_fail_closed() {
    let mut dead = pipeline();
    dead.regions[0].ops.reverse();
    let mut bad = linear();
    bad.topology.channels[0].capacity = 0;
    for policy in SchedulePolicy::ALL {
        assert_eq!(schedule(&dead, policy), Err(SpatialError::Deadlock));
        assert!(encode(&bad, policy).is_err());
        assert!(prove_schedule_invariance(&dead, policy, RoundRobin, &[]).is_err());
        assert!(prove_rewrite_equivalence(&linear(), &bad, policy, &[]).is_err());
        assert!(
            prove_roundtrip_identity(&horizon(), policy, RoundRobin, &[])
                .unwrap_err()
                .contains("IrreversibleCommit")
        );
    }
    let mut more = linear();
    more.topology.regions[1].local_words += 1;
    assert!(prove_rewrite_equivalence(&linear(), &more, RoundRobin, &[]).is_err());
    for pair in [(RegionId(0), 2), (RegionId(42), 0)] {
        assert!(
            prove_roundtrip_identity(&linear(), RoundRobin, ReverseRoundRobin, &[pair]).is_err()
        );
    }
    let mut wrong = horizon();
    wrong.regions[1].allows_horizon = false;
    assert!(matches!(
        schedule(&wrong, RoundRobin),
        Err(SpatialError::HorizonRequired(_, ChannelId(0)))
    ));
}

#[test]
fn input_models_are_total_typed_and_mask_checked() {
    let p = linear();
    let mut words = vec![
        ("r_init_1_0".to_string(), Val::Bv(0)),
        ("r_init_0_0".to_string(), Val::Bv(25)),
        ("r_init_0_1".to_string(), Val::Bv(17)),
        ("r_init_1_1".to_string(), Val::Bv(0)),
    ];
    let model = Cex::new(words.clone());
    assert_eq!(
        initial_state(&p, &model, &[]).unwrap().registers[&RegionId(0)],
        [25, 17]
    );
    assert!(initial_state(&p, &model, &[(RegionId(0), 1)]).is_err());
    words.push(words[0].clone());
    assert!(initial_state(&p, &Cex::new(words.clone()), &[]).is_err());
    words.last_mut().unwrap().0 = "extra".into();
    assert!(initial_state(&p, &Cex::new(words.clone()), &[]).is_err());
    words.pop();
    for bad in [Val::Bool(false), Val::Bv(1 << 32)] {
        words[0].1 = bad;
        assert!(initial_state(&p, &Cex::new(words.clone()), &[]).is_err());
    }
    words.remove(0);
    assert!(initial_state(&p, &Cex::new(words), &[]).is_err());
}

#[test]
fn sparse_region_ids_and_reordered_declarations_share_the_same_inputs() {
    let mut p = linear();
    let id = RegionId(u32::MAX);
    p.regions[0].region = id;
    p.topology.regions[0].id = id;
    p.topology.channels[0].src = id;
    p.topology.channels[0].capacity = usize::MAX;
    let mut q = p.clone();
    q.regions.reverse();
    q.topology.regions.reverse();
    let v = prove_rewrite_equivalence(&p, &q, RoundRobin, &[]).unwrap();
    assert_eq!(v.outcome, Outcome::Proved);
    assert!(v.query.contains("r_init_4294967295_1"));
    p.topology.regions[0].local_words = usize::MAX;
    assert!(encode(&p, RoundRobin).is_err());
}

#[test]
fn zero_mask_can_restrict_an_otherwise_refuted_rewrite() {
    let p = linear();
    let mut q = p.clone();
    q.regions[0].ops.remove(1);
    let mask = [(RegionId(0), 1)];
    assert_eq!(
        prove_rewrite_equivalence(&p, &q, ReverseRoundRobin, &mask)
            .unwrap()
            .outcome,
        Outcome::Proved
    );
    let result = prove_rewrite_equivalence(&p, &q, ReverseRoundRobin, &[]).unwrap();
    let Outcome::Refuted(model) = result.outcome else {
        panic!("unmasked rewrite must fail")
    };
    assert_ne!(
        initial_state(&p, &model, &[]).unwrap().registers[&RegionId(0)][1],
        0
    );
}
