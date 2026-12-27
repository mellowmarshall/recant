mod contracts;
mod debug;
mod debug_reports;
#[path = "../../examples/spatial_cluster/networks.rs"]
mod networks;
mod reports;

use recant_emu::asm::assemble;
use recant_emu::machine::{Dir, PEAK};
use recant_emu::spatial_cluster::{IslandAction::*, *};
use recant_meter::{Unit, measure};

const A: IslandId = IslandId(10);
const B: IslandId = IslandId(42);
const AB: ChannelId = ChannelId(8);
const RR: SchedulePolicy = SchedulePolicy::RoundRobin;

fn send(reg: usize) -> IslandAction {
    Send { channel: AB, reg }
}

fn recv(reg: usize) -> IslandAction {
    Recv { channel: AB, reg }
}

fn island(id: IslandId, src: &str, actions: Vec<IslandAction>) -> IslandSpec {
    IslandSpec::from_program(
        id,
        format!("i{}", id.0),
        ProfileArch::Pisa,
        10,
        assemble(src).unwrap(),
        actions,
    )
    .unwrap()
}

fn pair(src: Vec<IslandAction>, dst: Vec<IslandAction>) -> SpatialClusterSpec {
    SpatialClusterSpec {
        islands: vec![island(A, "HALT", src), island(B, "HALT", dst)],
        channels: vec![ClusterChannelSpec {
            id: AB,
            name: "bus".into(),
            src: A,
            dst: B,
            capacity: 1,
            word_bits: 32,
            link: ClusterLinkKind::SyncWire,
        }],
    }
}

fn round_trip(spec: &SpatialClusterSpec) -> SpatialCluster<'_> {
    let initial = ClusterState::initial(spec).unwrap();
    let reference = exec_forward(spec, RR).unwrap();
    let mut restored = 0;
    for forward in SchedulePolicy::ALL {
        let run = exec_forward(spec, forward).unwrap();
        assert_eq!(run.state(), reference.state());
        assert_eq!(run.profile(), reference.profile());
        for backward in SchedulePolicy::ALL {
            let (start, work) = measure(|| exec_backward(&run, backward).unwrap());
            assert_eq!(work.get(Unit::Emu), run.profile().total_steps());
            assert_eq!(start, initial, "{forward:?} then {backward:?}");
            restored += 1;
        }
    }
    assert_eq!(restored, 16);
    reference
}

#[test]
fn real_programs_restore_across_all_policy_pairs() {
    let spec = networks::linear();
    let run = round_trip(&spec);
    let sink = &run.state().machines[&IslandId(2)];
    assert_eq!((sink.regs[1], sink.mem[0], sink.pc, sink.br), (4, 9, 5, 0));
    assert_eq!(run.profile().total_steps(), 5);
    assert_eq!(run.profile().islands[&IslandId(2)].finish_ps, 105);
    let diamond = networks::diamond();
    let run = round_trip(&diamond);
    assert_eq!(run.state().machines[&IslandId(3)].regs[1], 14);
    assert_eq!(run.profile().total_steps(), 4);
    let pipeline = networks::pipeline();
    let run = round_trip(&pipeline);
    let source = &run.state().machines[&IslandId(1)];
    assert_eq!(&source.regs[1..9], &[0, 0, 0, 0, 12, 0, 0, 28]);
    assert_eq!((source.pc, source.regs[30], source.regs[31]), (4, 0, 0));
    assert_eq!(run.state().machines[&IslandId(3)].mem[0], 8);
    assert_eq!(run.profile().total_steps(), 43);
    for link in run.profile().links.values() {
        assert_eq!((link.sends, link.receives, link.commits), (4, 4, 0));
    }
}

#[test]
fn segment_boundaries_keep_branch_register_parks_and_metered_attempts() {
    let mut spec = pair(vec![], vec![recv(3)]);
    spec.islands[0] = island(
        A,
        ".pc body
         .br 2
         .park r4, 1
         .reg r1, 11
         .data 0, 23
         HALT
         body: CBRA 2
         WAKE r4
         EXCH r1, [r0]
         PARK r2
         branch: BRA goal
         ADDI r1, 99
         goal: CBRA branch
         HALT",
        vec![RunPisaSegment { max_steps: 5 }, send(1)],
    );
    let run = round_trip(&spec);
    let end = &run.state().machines[&A];
    assert_eq!((end.pc, end.br, end.dir), (7, 2, Dir::Forward));
    assert_eq!((end.park[2], end.park[4], end.mem[0]), (PEAK, 0, 11));
    assert_eq!(run.state().machines[&B].regs[3], 23);
    spec.islands[0]
        .actions
        .extend([RunPisaSegment { max_steps: 9 }, RunUntilHalt]);
    let (_, work) = measure(|| exec_forward(&spec, RR).unwrap());
    assert_eq!(work.get(Unit::Emu), 8);
    let run = round_trip(&spec);
    assert_eq!(run.profile().total_steps(), 6);
    assert_eq!(run.state().machines[&A].br, 0);
}

#[test]
fn wrapping_preserves_fifo_order_zero_payloads_and_residual_words() {
    let words = [0, 1, 44, 55, 0, u32::MAX, 7, 20, 9, 10, 11, 12, 13, 14];
    for n in 1..=4 {
        let mut spec = pair((1..=14).map(send).collect(), (1..=13).map(recv).collect());
        spec.channels[0].capacity = n;
        spec.islands[0].initial_regs[1..=14].copy_from_slice(&words);
        spec.islands[1].clock_period_ps = 17;
        let run = round_trip(&spec);
        let ring = &run.state().channels[&AB];
        assert_eq!((ring.head, ring.len), (13 % n, 1));
        assert_eq!(ring.words().collect::<Vec<_>>(), [14]);
        assert_eq!(ring.slots.iter().filter(|&&v| v != 0).count(), 1);
        assert_eq!(&run.state().machines[&A].regs[1..=14], &[0; 14]);
        assert_eq!(&run.state().machines[&B].regs[1..=13], &words[..13]);
        spec.islands[1].actions.push(recv(14));
        let run = round_trip(&spec);
        assert_eq!(run.state().channels[&AB].slots, vec![0; n]);
        assert_eq!(run.state().channels[&AB].len, 0);
        assert_eq!(&run.state().machines[&B].regs[1..=14], &words);
    }
}

#[test]
fn policies_select_different_ready_actions() {
    let c = IslandId(90);
    let cb = ChannelId(99);
    let mut spec = pair(
        vec![send(1), send(2)],
        vec![
            recv(1),
            recv(2),
            Recv {
                channel: cb,
                reg: 3,
            },
        ],
    );
    spec.channels[0].capacity = 2;
    spec.channels.push(ClusterChannelSpec {
        src: c,
        id: cb,
        name: "aux".into(),
        ..spec.channels[0].clone()
    });
    spec.islands.insert(
        1,
        island(
            c,
            "HALT",
            vec![
                RunPisa { steps: 0 },
                Send {
                    channel: cb,
                    reg: 1,
                },
            ],
        ),
    );
    round_trip(&spec);
    let order = |policy| exec_forward(&spec, policy).unwrap().schedule().to_vec();
    assert_eq!(order(RR), [A, c, B, A, c, B, B]);
    assert_eq!(
        order(SchedulePolicy::ReverseRoundRobin),
        [c, A, B, c, A, B, B]
    );
    assert_eq!(order(SchedulePolicy::ConsumerFirst), [c, A, B, A, B, c, B]);
    assert_eq!(
        order(SchedulePolicy::HighestChannelFirst),
        [A, B, A, B, c, c, B]
    );
    spec.islands[1].actions.remove(0);
    let highest = exec_forward(&spec, SchedulePolicy::HighestChannelFirst).unwrap();
    assert_eq!(highest.schedule()[0], c);
}

#[test]
fn waits_for_data_and_returned_credit_on_local_edges() {
    let mut spec = pair(vec![send(1), send(2)], vec![recv(1), recv(2)]);
    spec.islands[1].clock_period_ps = 17;
    let serial = round_trip(&spec);
    assert_eq!(serial.profile().islands[&A].finish_ps, 50);
    assert_eq!(serial.profile().islands[&B].finish_ps, 68);
    spec.channels[0].capacity = 2;
    let buffered = round_trip(&spec);
    assert_eq!(buffered.profile().islands[&A].finish_ps, 20);
    assert_eq!(buffered.profile().islands[&B].finish_ps, 51);
}

#[test]
fn commits_are_ordered_per_channel_and_block_all_inverses() {
    let commit = Commit { channel: AB };
    let mut spec = pair(
        vec![send(1), send(2), send(3)],
        vec![commit, recv(4), commit],
    );
    spec.islands[0].initial_regs[1..=3].copy_from_slice(&[23, 71, 0]);
    spec.islands[1].allows_horizon = true;
    let reference = exec_forward(&spec, RR).unwrap();
    for policy in SchedulePolicy::ALL {
        let run = exec_forward(&spec, policy).unwrap();
        assert_eq!(run.state(), reference.state());
        assert_eq!(run.profile(), reference.profile());
        let ring = &run.state().channels[&AB];
        assert_eq!(ring.receipt_limit, 2);
        assert_eq!(ring.committed, [23, 0]);
        assert_eq!((ring.len, ring.slots[0]), (0, 0));
        assert_eq!(run.state().machines[&B].regs[4], 71);
        assert_eq!(run.profile().links[&AB].commits, 2);
        assert!(
            run.profile()
                .to_folded()
                .contains("channel:bus(wire);commit 4")
        );
        for backward in SchedulePolicy::ALL {
            assert_eq!(
                exec_backward(&run, backward),
                Err(ClusterError::IrreversibleCommit(AB))
            );
        }
    }
}
