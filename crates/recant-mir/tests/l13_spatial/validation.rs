use super::*;

fn reject(edit: impl FnOnce(&mut SpatialProgram), error: SpatialError) {
    let mut p = pair();
    edit(&mut p);
    assert_eq!(wf::check(&p), Err(error.clone()));
    assert_eq!(cost::report(&p), Err(error.clone()));
    assert_eq!(p.invert(), Err(error));
}

#[test]
fn region_identity_clocks_and_traces_are_unambiguous() {
    reject(|p| p.topology.regions[1].id = A, DuplicateRegion(A));
    reject(
        |p| p.topology.regions[1].name = "source".into(),
        DuplicateRegionName("source".into()),
    );
    reject(|p| p.topology.regions[1].clock_period_ps = 0, ZeroClock(B));
    reject(|p| p.regions[1].region = A, DuplicateTrace(A));
    reject(|p| p.regions[1].region = C, UnknownRegion(C));
    reject(|p| p.regions.truncate(1), MissingTrace(B));
}

#[test]
fn channel_ids_and_names_are_unique() {
    reject(
        |p| p.topology.channels.push(channel(AB, B, A, HybridBond)),
        DuplicateChannel(AB),
    );
    reject(
        |p| {
            let mut ch = p.topology.channels[0].clone();
            ch.id = ChannelId(23);
            p.topology.channels.push(ch);
        },
        DuplicateChannelName("stream-17".into()),
    );
}

#[test]
fn topology_rejects_unknown_endpoints_self_loops_and_invalid_buffers() {
    reject(|p| p.topology.channels[0].src = B, SelfLoop(AB));
    reject(|p| p.topology.channels[0].src = D, UnknownRegion(D));
    reject(|p| p.topology.channels[0].dst = D, UnknownRegion(D));
    reject(|p| p.topology.channels[0].capacity = 0, ZeroCapacity(AB));
    for bits in [0, 65, u16::MAX] {
        reject(
            |p| p.topology.channels[0].word_bits = bits,
            InvalidWidth(AB, bits),
        );
    }
    for bits in [1, 32, 64] {
        let mut p = pair();
        p.topology.channels[0].word_bits = bits;
        wf::check_topology(&p.topology).unwrap();
        round_trip(&p, &initial(&p, &[1]));
    }
}

#[test]
fn every_endpoint_checks_ownership_before_matching_tokens() {
    let unknown = ChannelId(2);
    reject(
        |p| p.regions[0].ops[0] = send(unknown, 0),
        UnknownChannel(unknown),
    );
    for op in [
        send(AB, 0),
        Unsend {
            channel: AB,
            reg: 0,
        },
    ] {
        reject(|p| p.regions[1].ops[0] = op, WrongProducer(B, AB));
    }
    for op in [
        recv(AB, 0),
        Unrecv {
            channel: AB,
            reg: 0,
        },
        Commit { channel: AB },
    ] {
        reject(|p| p.regions[0].ops[0] = op, WrongConsumer(A, AB));
    }
    reject(
        |p| p.regions[1].ops[0] = Commit { channel: AB },
        HorizonRequired(B, AB),
    );
}

#[test]
fn every_register_operand_is_checked_and_xor_cannot_erase_itself() {
    for op in [
        send(AB, 4),
        recv(AB, 4),
        Unsend {
            channel: AB,
            reg: 4,
        },
        Unrecv {
            channel: AB,
            reg: 4,
        },
        XorReg { dst: 4, src: 0 },
        XorReg { dst: 0, src: 4 },
        SwapReg { a: 4, b: 1 },
        SwapReg { a: 0, b: 4 },
        AddImm { reg: 4, imm: 1 },
        RotlImm { reg: 4, bits: 9 },
    ] {
        reject(|p| p.regions[0].ops[0] = op, RegisterOutOfBounds(A, 4));
    }
    reject(
        |p| p.regions[0].ops[0] = XorReg { dst: 1, src: 1 },
        AliasedXor(A, 1),
    );
}

#[test]
fn one_direction_and_equal_token_counts_are_required_per_stream() {
    reject(|p| p.regions[0].ops.clear(), TokenImbalance(AB, 0, 1));
    reject(|p| p.regions[1].ops.clear(), TokenImbalance(AB, 1, 0));
    reject(
        |p| {
            p.regions[0].ops.push(Unsend {
                channel: AB,
                reg: 0,
            })
        },
        MixedDirection(AB),
    );
    let mut p = pair().invert().unwrap();
    p.regions[1].ops.clear();
    assert_eq!(wf::check(&p), Err(TokenImbalance(AB, 0, 1)));
}

fn feedback() -> SpatialProgram {
    let mut p = pair();
    let ba = ChannelId(6);
    p.topology.channels.push(channel(ba, B, A, SerDes));
    p.regions[0].ops.push(recv(ba, 1));
    p.regions[1].ops = vec![send(ba, 0), recv(AB, 1)];
    p
}

fn deadlocked(p: &SpatialProgram) {
    assert_eq!(wf::check(p), Err(Deadlock));
    for policy in SchedulePolicy::ALL {
        assert_eq!(exec_forward(p, &initial(p, &[]), policy), Err(Deadlock));
    }
}

#[test]
fn data_dependency_cycle_is_distinct_from_productive_feedback() {
    let mut p = feedback();
    let run = round_trip(&p, &initial(&p, &[71]));
    assert_eq!(run.state.registers[&B][1], 71);
    for body in &mut p.regions {
        body.ops.reverse();
    }
    deadlocked(&p);
}

#[test]
fn bounded_credit_cycle_disappears_with_one_more_slot() {
    let mut p = feedback();
    for body in &mut p.regions {
        let [push, pop] = body.ops[..] else {
            unreachable!()
        };
        body.ops = vec![push, push, pop, pop];
    }
    deadlocked(&p);
    p.topology.channels[0].capacity = 2;
    round_trip(&p, &initial(&p, &[]));
}

#[test]
fn state_shape_width_and_initial_capacity_fail_closed() {
    let mut p = pair();
    p.topology.channels[0].word_bits = 8;
    let run = |s: &SpatialState| exec_forward(&p, s, ConsumerFirst);
    let mut start = initial(&p, &[256]);
    assert_eq!(run(&start), Err(WordTooWide(AB, 256)));
    start.channels.get_mut(&AB).unwrap().push_back(512);
    assert_eq!(run(&start), Err(WordTooWide(AB, 512)));
    start.channels.get_mut(&AB).unwrap().push_back(1);
    assert_eq!(run(&start), Err(CapacityExceeded(AB)));
    start.channels.clear();
    assert_eq!(run(&start), Err(StateShape));
    let mut start = initial(&p, &[]);
    start.registers.get_mut(&B).unwrap().clear();
    assert_eq!(run(&start), Err(RegisterCount(B)));
    start.registers.insert(C, vec![]);
    assert_eq!(run(&start), Err(StateShape));
}

#[test]
fn both_pop_directions_require_a_zero_destination() {
    let p = pair();
    let mut state = initial(&p, &[23]);
    state.registers.get_mut(&B).unwrap()[0] = 13;
    assert_eq!(
        exec_forward(&p, &state, RoundRobin),
        Err(NonZeroTarget(B, 0))
    );
    assert_eq!(
        exec_backward(&p, &state, RoundRobin),
        Err(NonZeroTarget(A, 0))
    );
    assert_eq!(state.registers[&A][0], 23);
    assert_eq!(state.registers[&B][0], 13);
}

/// Enumerate issue orders directly from FIFO occupancy, without a dependency
/// graph. Every maximal interleaving must agree about reaching the end.
fn finishes(p: &SpatialProgram, pcs: [usize; 2], lengths: [usize; 2]) -> bool {
    if pcs == [4, 4] {
        assert_eq!(lengths, [0, 0]);
        return true;
    }
    let mut outcome = None;
    for side in 0..2 {
        let mut next = lengths;
        match p.regions[side].ops.get(pcs[side]) {
            Some(Send { .. }) if next[side] < p.topology.channels[side].capacity => next[side] += 1,
            Some(Recv { .. }) if next[1 - side] > 0 => next[1 - side] -= 1,
            _ => continue,
        }
        let mut after = pcs;
        after[side] += 1;
        let reached = finishes(p, after, next);
        assert_eq!(*outcome.get_or_insert(reached), reached);
    }
    outcome.unwrap_or(false)
}

#[test]
fn exhaustive_two_word_feedback_matches_all_interleavings() {
    let mut p = feedback();
    let orders = [3, 5, 6, 9, 10, 12];
    let mut live = 0;
    for left in orders {
        for right in orders {
            for (side, mask) in [left, right].into_iter().enumerate() {
                let tx = p.topology.channels[side].id;
                let rx = p.topology.channels[1 - side].id;
                let (mut sent, mut received) = (0, 0);
                let ops = &mut p.regions[side].ops;
                ops.clear();
                for i in 0..4 {
                    if mask & (1 << i) != 0 {
                        ops.push(send(tx, sent));
                        sent += 1;
                    } else {
                        ops.push(recv(rx, 2 + received));
                        received += 1;
                    }
                }
            }
            for capacities in [[1, 1], [1, 2], [2, 1], [2, 2]] {
                for (ch, capacity) in p.topology.channels.iter_mut().zip(capacities) {
                    ch.capacity = capacity;
                }
                if finishes(&p, [0; 2], [0; 2]) {
                    live += 1;
                    let mut state = initial(&p, &[11, 12]);
                    state.registers.insert(B, vec![21, 22, 0, 0]);
                    let run = round_trip(&p, &state);
                    assert_eq!(run.state.registers[&A], [0, 0, 21, 22]);
                    assert_eq!(run.state.registers[&B], [0, 0, 11, 12]);
                } else {
                    deadlocked(&p);
                }
            }
        }
    }
    assert_eq!(live, 79);
}
