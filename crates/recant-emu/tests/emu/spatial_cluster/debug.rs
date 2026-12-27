use super::*;
use recant_emu::machine::Trap;
use recant_emu::spatial_debug::{StopReason::*, *};

fn hits(stop: Stop, direction: Dir, tick: usize) -> Vec<WatchHit> {
    assert_eq!((stop.direction, stop.tick), (direction, tick));
    let Hit(hits) = stop.reason else {
        panic!("expected watch hit, got {stop:?}");
    };
    assert_eq!(
        (stop.island, stop.channel),
        (Some(hits[0].island), hits[0].channel)
    );
    hits
}

#[test]
fn pc_and_register_conditions_land_inside_segments_in_both_directions() {
    let mut spec = pair(vec![], vec![]);
    spec.islands[0] = island(
        A,
        "ADDI r1, 7\nADDI r1, 5\nADDI r2, 2\nHALT",
        vec![RunUntilHalt],
    );
    let mut s = Session::new(&spec, RR).unwrap();
    let pc = s.watch(Watch::IslandPc { island: 10, pc: 1 });
    let change = s.watch(Watch::RegisterChanged { island: 10, reg: 1 });
    let value = s.watch(Watch::RegisterValue {
        island: 10,
        reg: 1,
        value: 7,
    });
    s.watch(Watch::RegisterValue {
        island: 10,
        reg: 2,
        value: 7,
    });
    s.watch(Watch::RegisterChanged { island: 42, reg: 1 });
    s.watch(Watch::IslandPc { island: 42, pc: 1 });
    assert!(!s.set_enabled(WatchId(99), false));
    let start = s.snapshot();
    assert_eq!(s.step_forward(0).unwrap().reason, StepLimit);
    let first = hits(s.run_until(9).unwrap(), Dir::Forward, 1);
    assert_eq!(
        first.iter().map(|h| h.id).collect::<Vec<_>>(),
        [pc, change, value]
    );
    assert_eq!(first[0].event, Event::Pc(1));
    assert_eq!(
        first[1].event,
        Event::Register {
            reg: 1,
            before: 0,
            after: 7
        }
    );
    assert_eq!(first[2].event, first[1].event);
    assert!(first.iter().all(|h| h.island == A && h.channel.is_none()));
    assert!(s.set_enabled(change, false));
    assert_eq!(s.run_until(20).unwrap().reason, Halted);
    assert_eq!(s.tick(), 4);
    let back = hits(s.reverse_until(20).unwrap(), Dir::Backward, 1);
    assert_eq!(back.iter().map(|h| h.id).collect::<Vec<_>>(), [pc, value]);
    assert_eq!(
        back[1].event,
        Event::Register {
            reg: 1,
            before: 12,
            after: 7
        }
    );
    assert!(s.set_enabled(change, true));
    let last = hits(s.step_backward(2).unwrap(), Dir::Backward, 0);
    assert_eq!(last.len(), 1);
    assert_eq!(last[0].id, change);
    assert_eq!(s.step_backward(1).unwrap().reason, ReachedStart);
    assert_eq!(s.snapshot(), start);
}

#[test]
fn all_four_moves_report_real_payloads_even_for_zero_and_wrapped_slots() {
    let mut spec = pair(
        vec![send(1), send(2), send(3)],
        vec![recv(1), recv(2), recv(3)],
    );
    spec.channels[0].capacity = 2;
    spec.islands[0].initial_regs[1..=3].copy_from_slice(&[u32::MAX, 0, 17]);
    let mut s = Session::new(&spec, RR).unwrap();
    let any = s.watch(Watch::ChannelTransfer {
        channel: 8,
        word: None,
    });
    let zero = s.watch(Watch::ChannelTransfer {
        channel: 8,
        word: Some(0),
    });
    let reg = s.watch(Watch::RegisterChanged { island: 42, reg: 3 });
    s.watch(Watch::ChannelTransfer {
        channel: 7,
        word: None,
    });
    let mut snapshots = vec![s.snapshot()];
    for (i, word) in [u32::MAX, 0, 17].into_iter().enumerate() {
        for (offset, owner, kind) in [(1, A, Transfer::Send), (2, B, Transfer::Recv)] {
            let h = hits(s.step_forward(10).unwrap(), Dir::Forward, 2 * i + offset);
            assert_eq!(
                h[0],
                WatchHit {
                    id: any,
                    island: owner,
                    channel: Some(AB),
                    event: Event::Transfer(kind, word)
                }
            );
            assert_eq!(h.iter().any(|h| h.id == zero), word == 0);
            assert_eq!(h.iter().any(|h| h.id == reg), word == 17 && owner == B);
            snapshots.push(s.snapshot());
        }
    }
    assert_eq!(s.run_until(1).unwrap().reason, Halted);
    let ring = &snapshots[5].channels[&AB].fifo;
    assert_eq!(
        (&ring.slots, ring.head, ring.tail(), ring.len),
        (&vec![17, 0], 0, 1, 1)
    );
    for (i, word) in [17, 0, u32::MAX].into_iter().enumerate() {
        for (offset, owner, kind) in [(1, B, Transfer::Unrecv), (2, A, Transfer::Unsend)] {
            let tick = 6 - 2 * i - offset;
            let h = hits(s.reverse_until(10).unwrap(), Dir::Backward, tick);
            assert_eq!(
                h[0],
                WatchHit {
                    id: any,
                    island: owner,
                    channel: Some(AB),
                    event: Event::Transfer(kind, word)
                }
            );
            assert_eq!(h.iter().any(|h| h.id == zero), word == 0);
            assert_eq!(h.iter().any(|h| h.id == reg), word == 17 && owner == B);
            assert_eq!(s.snapshot(), snapshots[tick]);
        }
    }
}

#[test]
fn full_and_empty_stalls_identify_the_waiter_and_undo_their_counts() {
    let mut spec = pair(vec![send(1), send(2)], vec![recv(1), recv(2)]);
    spec.islands[0].initial_regs[2] = 23;
    let mut s = Session::new(&spec, RR).unwrap();
    let id = s.watch(Watch::ChannelStall { channel: 8 });
    s.watch(Watch::ChannelStall { channel: 9 });
    let start = s.snapshot();
    for (direction, ticks) in [(Dir::Forward, [1, 2, 3]), (Dir::Backward, [2, 1, 0])] {
        for (tick, (island, kind)) in
            ticks
                .into_iter()
                .zip([(B, Stall::Empty), (A, Stall::Full), (B, Stall::Empty)])
        {
            let stop = if direction == Dir::Forward {
                s.run_until(8)
            } else {
                s.reverse_until(8)
            };
            let h = hits(stop.unwrap(), direction, tick);
            assert_eq!(
                h,
                [WatchHit {
                    id,
                    island,
                    channel: Some(AB),
                    event: Event::Stall(kind)
                }]
            );
            assert_eq!(s.snapshot().channels[&AB].stalls, tick);
        }
    }
    assert_eq!(s.snapshot(), start);
}

#[test]
fn deadlock_has_no_phantom_tick_or_stall_count() {
    for (spec, island, kind, tick) in [
        (pair(vec![], vec![recv(1)]), B, Stall::Empty, 0),
        (pair(vec![send(1), send(2)], vec![]), A, Stall::Full, 1),
    ] {
        let mut s = Session::new(&spec, RR).unwrap();
        let initial = s.snapshot();
        let stop = s.run_until(8).unwrap();
        assert_eq!(stop.reason, Deadlock);
        assert_eq!(
            (stop.tick, stop.island, stop.channel),
            (tick, Some(island), Some(AB))
        );
        let blocked = s.snapshot();
        assert_eq!(blocked.channels[&AB].stalls, 0);
        s.watch(Watch::ChannelStall { channel: 8 });
        assert_eq!(
            hits(s.run_until(3).unwrap(), Dir::Forward, tick)[0].event,
            Event::Stall(kind)
        );
        assert_eq!(s.snapshot(), blocked);
        assert_eq!(s.reverse_until(9).unwrap().reason, ReachedStart);
        assert_eq!(s.snapshot(), initial);
    }
}

#[test]
fn successive_commits_stop_even_when_disabled_and_freeze_only_the_prefix() {
    let commit = Commit { channel: AB };
    let mut spec = pair(
        vec![send(1), send(2), send(3)],
        vec![commit, commit, recv(1)],
    );
    spec.islands[0].initial_regs[1..=3].copy_from_slice(&[41, 0, 99]);
    spec.islands[1].allows_horizon = true;
    let mut s = Session::new(&spec, RR).unwrap();
    let any = s.watch(Watch::CommitHorizon { channel: None });
    let exact = s.watch(Watch::CommitHorizon { channel: Some(8) });
    s.watch(Watch::CommitHorizon { channel: Some(0) });
    let h = hits(s.run_until(10).unwrap(), Dir::Forward, 2);
    assert_eq!(h.iter().map(|h| h.id).collect::<Vec<_>>(), [any, exact]);
    assert_eq!(h[0].event, Event::Commit(41));
    let first = s.snapshot();
    let refusal = s.step_backward(1).unwrap();
    assert_eq!(
        refusal,
        Stop {
            tick: 2,
            direction: Dir::Backward,
            island: Some(B),
            channel: Some(AB),
            reason: HorizonFence
        }
    );
    assert_eq!(s.snapshot(), first);
    s.set_enabled(any, false);
    s.set_enabled(exact, false);
    let next = s.step_forward(99).unwrap();
    assert_eq!((next.tick, next.reason), (4, HorizonFence));
    let second = s.snapshot();
    assert_eq!(second.channels[&AB].fifo.committed, [41, 0]);
    assert!(second.channels[&AB].committed());
    assert_eq!(s.run_until(8).unwrap().reason, Halted);
    let end = s.snapshot();
    for _ in 0..2 {
        let stop = s.reverse_until(99).unwrap();
        assert_eq!((stop.tick, stop.reason), (4, HorizonFence));
        assert_eq!(s.snapshot(), second);
        assert_eq!(s.step_backward(1).unwrap().reason, HorizonFence);
        assert_eq!(s.snapshot(), second);
        assert_eq!(s.step_forward(2).unwrap().reason, Halted);
        assert_eq!(s.snapshot(), end);
    }
}

#[test]
fn faults_are_retryable_and_do_not_consume_scheduler_turns() {
    let mut spec = pair(vec![send(1)], vec![recv(1)]);
    spec.islands[1].initial_regs[1] = 7;
    let mut s = Session::new(&spec, RR).unwrap();
    s.step_forward(1).unwrap();
    let before = s.snapshot();
    for _ in 0..2 {
        assert_eq!(s.run_until(9), Err(ClusterError::NonZeroTarget(B, 1)));
        assert_eq!(s.snapshot(), before);
    }
    assert_eq!(s.reverse_until(8).unwrap().reason, ReachedStart);
    let mut spec = pair(vec![], vec![]);
    spec.islands[0] = island(A, "ADDI r1, 9\nHALT", vec![RunPisa { steps: 2 }]);
    let mut s = Session::new(&spec, RR).unwrap();
    let start = s.snapshot();
    assert_eq!(
        s.step_forward(9),
        Err(ClusterError::Pisa(A, 1, Trap::THalt))
    );
    assert_eq!((s.tick(), s.state().machines[&A].regs[1]), (1, 9));
    assert_eq!(s.step_backward(1).unwrap().reason, ReachedStart);
    assert_eq!(s.snapshot(), start);
}

#[test]
fn empty_segments_and_halting_attempts_preserve_meter_and_order() {
    let spec = pair(
        vec![RunPisa { steps: 0 }, send(1), RunUntilHalt],
        vec![
            RunPisaSegment { max_steps: 0 },
            recv(1),
            RunPisaSegment { max_steps: 4 },
        ],
    );
    for policy in SchedulePolicy::ALL {
        let mut s = Session::new(&spec, policy).unwrap();
        let start = s.snapshot();
        let reference = exec_forward(&spec, policy).unwrap();
        let (_, cost) = measure(|| {
            for id in reference.schedule() {
                assert_eq!(s.step_forward(1).unwrap().island, Some(*id));
            }
        });
        assert_eq!(cost.get(Unit::Emu), 2);
        assert_eq!(s.tick(), 6);
        assert_eq!(s.state(), reference.state());
        let (_, cost) = measure(|| s.step_backward(6).unwrap());
        assert_eq!(cost.get(Unit::Emu), 0);
        assert_eq!(s.snapshot(), start);
    }
}

#[test]
fn paused_segments_keep_their_turn_with_other_ready_islands() {
    let mut spec = pair(vec![], vec![]);
    for (id, slot) in [(A, 0), (B, 1)] {
        spec.islands[slot] = island(id, "ADDI r1, 1\nADDI r2, 2\nHALT", vec![RunUntilHalt]);
    }
    for policy in SchedulePolicy::ALL {
        let mut s = Session::new(&spec, policy).unwrap();
        let run = exec_forward(&spec, policy).unwrap();
        let first = run.schedule()[0];
        let second = run.schedule()[1];
        let stop = s.step_forward(1).unwrap();
        assert_eq!((stop.island, stop.reason), (Some(first), StepLimit));
        let checkpoint = s.snapshot();
        for _ in 0..2 {
            assert_eq!(s.step_forward(1).unwrap().island, Some(first));
            assert_eq!(s.state().machines[&second].pc, 0);
            assert_eq!(s.step_forward(2).unwrap().island, Some(second));
            assert!(s.snapshot().islands[&first].halted);
            s.step_backward(3).unwrap();
            assert_eq!(s.snapshot(), checkpoint);
        }
        let (stop, work) = measure(|| s.run_until(10).unwrap());
        assert_eq!(stop.reason, Halted);
        assert_eq!(work.get(Unit::Emu), 5);
        assert_eq!(s.state(), run.state());
        let (_, work) = measure(|| s.step_backward(6).unwrap());
        assert_eq!(work.get(Unit::Emu), 4);
    }
}
