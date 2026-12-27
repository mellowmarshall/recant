#![doc = "Fast non-Z3 schedule, validation, and model checks for spatial MIR programs."]

#[allow(dead_code)]
#[path = "../examples/spatial_prog_certs/networks.rs"]
mod networks;

use networks::*;
use recant_mir::spatial::{
    ChannelId, RegionId, SchedulePolicy as MirPolicy, SpatialError, SpatialProgram, SpatialState,
    exec_forward,
};
use recant_smt::cert::Cex;
use recant_smt::model::Val;
use recant_smt::spatial_prog::{
    SchedulePolicy::{self, *},
    encode, prove_rewrite_equivalence, prove_roundtrip_identity, prove_schedule_invariance,
    replay::initial_state,
    schedule,
};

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
