#![doc = "Guard, trace and inverse checks for L13-Opt."]

use recant_lawgen::spatial_l13_opt::{Op::*, OptLawError::*, Policy::*, *};
use std::collections::{BTreeMap, BTreeSet};

fn stream() -> Program {
    LawId::Coalesce.comparison().unwrap().original().clone()
}

fn relay() -> Program {
    LawId::ContractRelay
        .comparison()
        .unwrap()
        .original()
        .clone()
}

fn words(p: &Program) -> State {
    let mut s = State::zeroed(p).unwrap();
    s.registers.insert(0, [1, 2, 3, u32::MAX]);
    s
}

#[test]
fn reject_excess_resources_before_scheduling() {
    for cap in [0, MAX_CAPACITY + 1, usize::MAX] {
        let mut p = stream();
        p.channels.get_mut(&0).unwrap().capacity = cap;
        assert_eq!(p.validate(), Err(Bound("capacity")));
    }
    let mut p = stream();
    p.channels.get_mut(&0).unwrap().capacity = MAX_CAPACITY;
    for id in 1..MAX_CHANNELS {
        p.channels.insert(id, p.channels[&0]);
    }
    p.validate().unwrap();
    p.channels.insert(MAX_CHANNELS, p.channels[&0]);
    assert_eq!(p.validate(), Err(Bound("channels")));
    let mut p = stream();
    for r in 2..MAX_REGIONS {
        p.regions.insert(r, vec![]);
    }
    p.validate().unwrap();
    p.regions.insert(MAX_REGIONS, vec![]);
    assert_eq!(p.validate(), Err(Bound("regions")));
    let mut p = LawId::Coalesce.comparison().unwrap().rewritten().clone();
    p.regions.insert(2, vec![AddImm(0, 1); MAX_OPS - 4]);
    p.validate().unwrap();
    p.regions.get_mut(&2).unwrap().push(AddImm(0, 1));
    assert_eq!(p.validate(), Err(Bound("operations")));
    p.regions.insert(2, vec![AddImm(0, 1); MAX_OPS + 1]);
    assert_eq!(p.validate(), Err(Bound("operations")));
}

#[test]
fn reject_bad_operands_topology_and_state_shapes() {
    for op in [
        XorReg(0, 0),
        SwapReg(2, 2),
        Send(0, REGISTERS),
        SendPair(0, [0, 0]),
        Send(1, 0),
        Recv(0, 0),
        Unsend(0, 1),
        AddImm(usize::MAX, 1),
    ] {
        let mut p = stream();
        p.regions.get_mut(&0).unwrap()[0] = op;
        assert!(matches!(p.validate(), Err(Invalid(_))));
    }
    let mut p = stream();
    p.regions.get_mut(&0).unwrap().pop();
    assert_eq!(p.validate(), Err(Invalid("unbalanced FIFO")));
    for dst in [0, 2] {
        let mut p = stream();
        p.channels.get_mut(&0).unwrap().dst = dst;
        assert_eq!(p.validate(), Err(Invalid("channel endpoints")));
    }
    let p = stream();
    let mut s = words(&p);
    s.queues.get_mut(&0).unwrap().extend([1, 2, 3]);
    assert_eq!(execute(&p, &s, Priority, false), Err(Bound("state")));
    s.queues.clear();
    assert_eq!(
        execute(&p, &s, Priority, false),
        Err(Invalid("state shape"))
    );
    let mut s = words(&p);
    s.registers.remove(&1);
    assert_eq!(
        execute(&p, &s, Priority, false),
        Err(Invalid("state shape"))
    );
}

#[test]
fn frames_are_atomic_and_restore_lane_order() {
    let pair = LawId::Coalesce.comparison().unwrap();
    let p = pair.rewritten();
    assert_eq!(p.regions[&0], [SendPair(0, [0, 1])]);
    assert_eq!(p.regions[&1], [RecvPair(0, [0, 1])]);
    let mut state = words(p);
    let run = execute(p, &state, Adversarial, false).unwrap();
    assert_eq!(run.order.len(), 2);
    assert_eq!(run.state.registers[&0], [0, 0, 3, u32::MAX]);
    assert_eq!(run.state.registers[&1], [1, 2, 0, 0]);
    assert_eq!(run.transfers[&0], [1, 2]);
    let back = execute(p, &run.state, Priority, true).unwrap();
    assert_eq!(back.state, state);
    assert_eq!(back.transfers[&0], [2, 1]);
    state.registers.get_mut(&1).unwrap()[1] = 3;
    assert_eq!(execute(p, &state, Priority, false), Err(Dirty(1, 1)));
    assert_eq!(state.registers[&0][0], 1);
    state.queues.get_mut(&0).unwrap().push_back(9);
    assert_eq!(
        pair.check(&state, Priority, Priority),
        Err(Refused("resident tokens"))
    );
}

#[test]
fn coalescing_preserves_multiple_frames_and_scalar_tail() {
    let mut p = stream();
    p.regions
        .get_mut(&0)
        .unwrap()
        .extend([Send(0, 2), Send(0, 3), AddImm(0, 7), Send(0, 0)]);
    p.regions.get_mut(&1).unwrap().extend([
        Recv(0, 2),
        Recv(0, 3),
        AddImm(0, u32::MAX),
        Recv(0, 0),
    ]);
    let pair = Rewrite::Coalesce(0).apply(&p).unwrap();
    assert_eq!(
        pair.rewritten().regions[&0],
        [
            SendPair(0, [0, 1]),
            SendPair(0, [2, 3]),
            AddImm(0, 7),
            Send(0, 0)
        ]
    );
    let state = words(&p);
    for policy in Policy::ALL {
        pair.check(&state, policy, Adversarial).unwrap();
        let run = execute(pair.rewritten(), &state, policy, false).unwrap();
        assert_eq!(run.transfers[&0], [1, 2, 3, u32::MAX, 7]);
    }
}

#[test]
fn coalescing_checks_both_endpoints_credit_and_fences() {
    let rule = Rewrite::Coalesce(0);
    let mut p = stream();
    p.channels.get_mut(&0).unwrap().capacity = 1;
    assert_eq!(rule.apply(&p), Err(Refused("frame capacity")));
    for r in [0, 1] {
        let mut p = stream();
        let ops = p.regions.get_mut(&r).unwrap();
        ops.insert(1, AddImm(0, 1));
        assert_eq!(rule.apply(&p), Err(Refused("nonconsecutive lanes")));
        let mut p = stream();
        let ops = p.regions.get_mut(&r).unwrap();
        ops[1] = ops[0];
        assert_eq!(
            rule.apply(&p),
            Err(Refused("lane direction or register hazard"))
        );
    }
    let mut p = stream();
    p.regions.get_mut(&1).unwrap()[1] = Commit(0);
    assert_eq!(rule.apply(&p), Err(Refused("cross-horizon stream")));
}

#[test]
fn contraction_preserves_depth_words_and_boundary_state() {
    let rule = Rewrite::ContractRelay(1);
    let mut p = relay();
    let pair = rule.apply(&p).unwrap();
    let direct = pair.rewritten();
    assert_eq!(
        direct.channels,
        BTreeMap::from([(
            1,
            Channel {
                src: 0,
                dst: 2,
                capacity: 3
            }
        )])
    );
    assert!(!direct.regions.contains_key(&1));
    assert_eq!(direct.regions[&0], [Send(1, 0), Send(1, 1)]);
    let mut state = words(&p);
    pair.check(&state, RoundRobin, Adversarial).unwrap();
    state.registers.get_mut(&1).unwrap()[3] = 8;
    assert_eq!(
        pair.check(&state, Priority, Priority),
        Err(Refused("live relay boundary"))
    );
    p.channels.get_mut(&0).unwrap().capacity = MAX_CAPACITY - 2;
    rule.apply(&p).unwrap();
    p.channels.get_mut(&0).unwrap().capacity += 1;
    assert_eq!(rule.apply(&p), Err(Bound("contracted depth")));
}

#[test]
fn reject_stateful_miswired_and_committed_relays() {
    let rule = Rewrite::ContractRelay(1);
    let bad = BrokenRewrite::StatefulRelay.comparison().unwrap();
    assert!(matches!(rule.apply(bad.original()), Err(Refused(_))));
    let mut p = relay();
    p.regions.get_mut(&1).unwrap()[1] = Send(1, 1);
    assert_eq!(rule.apply(&p), Err(Refused("stateful relay")));
    let mut p = relay();
    p.channels.insert(2, p.channels[&1]);
    assert_eq!(rule.apply(&p), Err(Refused("relay topology")));
    let mut p = relay();
    p.channels.get_mut(&1).unwrap().src = 0;
    assert_eq!(rule.apply(&p), Err(Invalid("transfer endpoint")));
    let mut p = relay();
    p.regions.get_mut(&2).unwrap()[0] = Commit(1);
    assert_eq!(rule.apply(&p), Err(Refused("cross-horizon stream")));
}

#[test]
fn retiming_requires_independence_even_when_the_values_agree() {
    use BrokenRewrite::*;
    for (id, r, reason) in [
        (Raw, 0, "shared register"),
        (War, 0, "shared register"),
        (Waw, 0, "shared register"),
        (SameChannel, 0, "shared channel"),
        (CommitFence, 1, "commit fence"),
    ] {
        let bad = id.comparison().unwrap();
        assert_eq!(
            Rewrite::RetimeSwap(r, 0).apply(bad.original()),
            Err(Refused(reason))
        );
    }
    let pair = LawId::RetimeSwap.comparison().unwrap();
    assert_eq!(
        &pair.rewritten().regions[&0][..2],
        &[XorReg(1, 2), AddImm(0, 1)]
    );
    assert!(
        Rewrite::RetimeSwap(0, usize::MAX)
            .apply(pair.original())
            .is_err()
    );
    let mut p = stream();
    p.channels.insert(1, p.channels[&0]);
    p.regions.get_mut(&0).unwrap()[1] = Send(1, 1);
    p.regions.get_mut(&1).unwrap()[1] = Recv(1, 1);
    Rewrite::RetimeSwap(0, 0)
        .apply(&p)
        .unwrap()
        .check(&words(&p), Priority, RoundRobin)
        .unwrap();
}

#[test]
fn local_independence_cannot_change_a_remote_fifo_order_or_introduce_a_cycle() {
    let mut p = stream();
    p.regions.get_mut(&0).unwrap().insert(1, AddImm(2, 1));
    p.regions.get_mut(&1).unwrap().insert(0, AddImm(2, 1));
    assert_eq!(
        Rewrite::RetimeSwap(0, 1).apply(&p),
        Err(Refused("dependent event order"))
    );
    let mut p = stream();
    p.channels.insert(
        1,
        Channel {
            src: 1,
            dst: 0,
            capacity: 1,
        },
    );
    p.regions.insert(0, vec![Send(0, 0), Recv(1, 1)]);
    p.regions.insert(1, vec![Recv(0, 0), Send(1, 1)]);
    assert_eq!(Rewrite::RetimeSwap(0, 0).apply(&p), Err(Deadlock));
}

#[test]
fn receipts_are_irreversible_and_distinguish_crossings() {
    let case = BrokenRewrite::CommitFence.comparison().unwrap();
    let p = case.original();
    let state = words(p);
    let a = execute(p, &state, Priority, false).unwrap();
    let b = execute(case.rewritten(), &state, Priority, false).unwrap();
    assert_eq!(a.state.receipts, [(0, 2)]);
    assert_eq!(b.state.receipts, [(0, 1)]);
    assert_eq!(execute(p, &a.state, Priority, true), Err(Horizon));
    assert_eq!(execute(p, &state, Priority, true), Err(Horizon));
    assert_eq!(Commit(0).inverse(), Err(Horizon));
    let mut fenced = p.clone();
    fenced
        .regions
        .get_mut(&1)
        .unwrap()
        .extend([AddImm(2, 1), SwapReg(0, 3)]);
    let pair = Rewrite::RetimeSwap(1, 2).apply(&fenced).unwrap();
    pair.check(&state, Priority, Adversarial).unwrap();
    assert_eq!(pair.obligation(Priority), Err(Horizon));
}

#[test]
fn occupied_fifos_preserve_the_oldest_word_through_undo() {
    let p = stream();
    let mut s = words(&p);
    s.queues.get_mut(&0).unwrap().push_back(7);
    let a = execute(&p, &s, Priority, false).unwrap();
    assert_eq!(a.transfers[&0], [7, 1]);
    assert_eq!(a.state.queues[&0], [2]);
    let b = execute(&p, &a.state, Adversarial, true).unwrap();
    assert_eq!(b.state, s);
}

#[test]
fn four_schedulers_and_every_pair_of_directions() {
    let counts = run_oracle().unwrap();
    assert_eq!(counts, BTreeMap::from(LawId::ALL.map(|law| (law, 1600))));
    let p = Program {
        regions: (0..3).map(|r| (r, vec![AddImm(0, 1); 3])).collect(),
        channels: BTreeMap::new(),
    };
    let orders = Policy::ALL.map(|policy| {
        let run = execute(&p, &words(&p), policy, false).unwrap();
        run.order.into_iter().map(|(r, _)| r).collect::<Vec<_>>()
    });
    assert_eq!(orders[1], [0, 1, 2, 0, 1, 2, 0, 1, 2]);
    assert_eq!(orders[2], [0, 0, 0, 1, 1, 1, 2, 2, 2]);
    assert_eq!(orders[3], [2, 2, 2, 1, 1, 1, 0, 0, 0]);
    assert_eq!(BTreeSet::from(orders).len(), 4);
}

#[test]
fn every_fault_has_a_concrete_distinguishing_input() {
    assert_eq!(BTreeSet::from(BrokenRewrite::ALL).len(), 7);
    for fault in BrokenRewrite::ALL {
        let pair = fault.comparison().unwrap();
        let s = words(pair.original());
        for policy in Policy::ALL {
            assert!(
                pair.distinguishes(&s, policy).unwrap(),
                "{fault:?} {policy:?}"
            );
            assert!(pair.check(&s, policy, policy).is_err());
        }
        if fault == BrokenRewrite::Undersize {
            assert_eq!(
                execute(pair.rewritten(), &s, Priority, false),
                Err(Deadlock)
            );
        }
        if fault == BrokenRewrite::SameChannel {
            let zero = State::zeroed(pair.original()).unwrap();
            assert!(!pair.distinguishes(&zero, Priority).unwrap());
        }
    }
}
