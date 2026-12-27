use super::*;
use Fault::*;
use Outcome::*;

fn register(island: IslandId, cycle: usize, reg: usize, bit_mask: u32) -> Fault {
    RegisterBitFlip {
        island,
        cycle,
        reg,
        bit_mask,
    }
}

fn word(transfer_index: usize, bit_mask: u32) -> Fault {
    ChannelWordFlip {
        channel: LINK,
        transfer_index,
        bit_mask,
    }
}

fn run(fault: Fault) -> FaultReport {
    let spec = cases::burst();
    let first = inject_fault(&spec, RoundRobin, fault).unwrap();
    assert_eq!(first, inject_fault(&spec, RoundRobin, fault).unwrap());
    first
}

#[test]
fn register_corruption_propagates_at_the_requested_boundary() {
    let moved = run(register(A, 5, 3, 8));
    assert_eq!(moved.cycle, 5);
    assert_eq!(moved.outcome, TerminalMismatch);
    assert_eq!(moved.affected.islands, [A, B].into());
    assert_eq!(moved.affected.channels, [LINK].into());
    assert_eq!(moved.affected.registers, [(A, 3), (B, 3)].into());
    assert_eq!(moved.terminal.unwrap().registers, [(B, 3)].into());
    assert_eq!(moved.residual.unwrap().registers, [(A, 3)].into());
    let late = run(register(A, 6, 3, 8));
    assert_eq!(late.terminal.unwrap().registers, [(A, 3)].into());
    assert!(late.affected.channels.is_empty());
    assert_eq!(late.error, Some(ClusterError::NonZeroTarget(A, 3)));
}

#[test]
fn register_before_receive_traps_without_overwriting_data() {
    let fault = run(register(B, 2, 1, 1));
    assert_eq!(fault.outcome, DetectedError);
    assert_eq!(fault.error, Some(ClusterError::NonZeroTarget(B, 1)));
    assert_eq!(fault.affected.registers, [(B, 1)].into());
    assert!(fault.terminal.is_none());
}

#[test]
fn zero_word_and_wrapped_slot_are_real_transfers() {
    for (index, cycle, reg) in [(1, 3, 2), (3, 7, 4)] {
        let result = run(word(index, 0x80));
        assert_eq!(result.cycle, cycle);
        assert_eq!(result.outcome, TerminalMismatch);
        assert_eq!(result.affected.channels, [LINK].into());
        assert_eq!(result.affected.islands, [A, B].into());
        assert_eq!(result.terminal.unwrap().registers, [(B, reg)].into());
        assert_eq!(result.residual.unwrap().registers, [(A, reg)].into());
    }
}

#[test]
fn dropped_last_word_localizes_the_starved_receiver() {
    let result = run(ChannelDrop {
        channel: LINK,
        transfer_index: 3,
    });
    assert_eq!(result.cycle, 7);
    assert_eq!(result.outcome, DetectedError);
    assert_eq!(result.error, Some(ClusterError::Deadlock));
    assert_eq!(result.affected.islands, [A, B].into());
    assert_eq!(result.affected.registers, [(B, 4)].into());
    assert_eq!(result.affected.channels, [LINK].into());
}

#[test]
fn duplicate_uses_a_physical_credit_and_never_overwrites_full_storage() {
    let fault = ChannelDuplicate {
        channel: LINK,
        transfer_index: 1,
    };
    let result = run(fault);
    assert_eq!(result.outcome, TerminalMismatch);
    let terminal = result.terminal.unwrap();
    assert_eq!(terminal.channels, [LINK].into());
    assert_eq!(terminal.registers, [(B, 3), (B, 4)].into());
    assert_eq!(result.residual.unwrap().channels, [LINK].into());
    let mut spec = cases::burst();
    spec.channels[0].capacity = 1;
    let error = inject_fault(&spec, RoundRobin, fault).unwrap();
    assert_eq!(error.outcome, DetectedError);
    assert_eq!(error.error, Some(ClusterError::CapacityExceeded(LINK)));
    assert_eq!(error.affected.channels, [LINK].into());
}

#[test]
fn commit_refuses_the_exact_inverse_and_keeps_receipts() {
    for policy in SchedulePolicy::ALL {
        let spec = cases::horizon();
        let fault = PostHorizonReverse {
            island: B,
            commit_channel: LINK,
        };
        let result = inject_fault(&spec, policy, fault).unwrap();
        assert_eq!(result.cycle, 4);
        assert_eq!(result.outcome, DetectedError);
        assert_eq!(result.error, Some(ClusterError::IrreversibleCommit(LINK)));
        assert_eq!(result.affected.islands, [B].into());
        assert_eq!(result.affected.channels, [LINK].into());
        assert!(result.terminal.unwrap().is_empty());
        assert!(result.residual.unwrap().is_empty());
        let changed = inject_fault(&spec, policy, word(0, 1)).unwrap();
        assert_eq!(changed.outcome, TerminalMismatch);
        assert_eq!(changed.terminal.unwrap().channels, [LINK].into());
    }
}

fn reversible_loop() -> SpatialClusterSpec {
    image(".br -2\n.reg r1, 3\ntop: CBNZ r1, back\nADDI r1, -1\nback: BNZ r1, top\nHALT")
}

#[test]
fn shortening_a_reversible_loop_leaves_only_a_backward_residual() {
    let spec = reversible_loop();
    let result = inject_fault(&spec, ClockDriven, register(A, 1, 1, 1)).unwrap();
    assert_eq!(result.outcome, BackwardResidual);
    assert!(result.terminal.unwrap().is_empty());
    assert_eq!(result.residual.unwrap().registers, [(A, 1)].into());
}

fn assert_step_limit(report: &FaultReport) {
    assert_eq!(report.outcome, DetectedError);
    assert_eq!(report.error, Some(ClusterError::StepLimit(A)));
    assert!(report.affected.islands.contains(&A));
    assert!(report.terminal.is_none());
    assert!(report.residual.is_none());
    assert!(report.passed());
}

#[test]
fn high_bit_flip_extending_a_loop_reports_step_limit() {
    let report =
        inject_fault(&reversible_loop(), ClockDriven, register(A, 1, 1, 0x1_0000)).unwrap();
    assert_step_limit(&report);
}

#[test]
fn even_stride_loop_reports_step_limit_for_every_policy() {
    let spec =
        image(".br -2\n.reg r1, 4\ntop: CBNZ r1, back\nADDI r1, -2\nback: BNZ r1, top\nHALT");
    let suite = run_suite([("even-stride-loop", spec)]).unwrap();
    for policy in SchedulePolicy::ALL {
        let faults = &suite.cases["even-stride-loop"].policies[&policy].faults;
        assert_eq!(faults.len(), 1);
        assert_eq!(faults[0].fault, register(A, 1, 1, 1));
        assert_step_limit(&faults[0]);
    }
    assert!(suite.passed());
}

#[test]
fn invalid_masks_cycles_registers_and_link_coordinates_are_refused() {
    let spec = cases::burst();
    let reject = |fault| inject_fault(&spec, ClockDriven, fault).unwrap_err();
    for fault in [register(A, 1, 1, 0), word(0, 0)] {
        assert_eq!(reject(fault), VerifyError::InvalidMask(0));
    }
    assert_eq!(reject(word(0, 256)), VerifyError::InvalidMask(256));
    for cycle in [0, 9, usize::MAX] {
        assert_eq!(
            reject(register(A, cycle, 1, 1)),
            VerifyError::InvalidCycle(cycle)
        );
    }
    for reg in [0, 32, usize::MAX] {
        assert_eq!(
            reject(register(A, 1, reg, 1)),
            VerifyError::Cluster(ClusterError::InvalidRegister(A, reg))
        );
    }
    let absent = IslandId(99);
    assert_eq!(
        reject(register(absent, 1, 1, 1)),
        VerifyError::Cluster(ClusterError::UnknownIsland(absent))
    );
    assert_eq!(
        reject(ChannelDrop {
            channel: ChannelId(0),
            transfer_index: 0
        }),
        VerifyError::Cluster(ClusterError::UnknownChannel(ChannelId(0)))
    );
    for fault in [
        word(4, 1),
        ChannelDrop {
            channel: LINK,
            transfer_index: 4,
        },
        ChannelDuplicate {
            channel: LINK,
            transfer_index: 4,
        },
    ] {
        assert_eq!(reject(fault), VerifyError::InvalidTransfer(LINK, 4));
    }
    assert_eq!(
        reject(PostHorizonReverse {
            island: B,
            commit_channel: LINK
        }),
        VerifyError::InvalidHorizon(B, LINK)
    );
    assert_eq!(
        inject_fault(
            &cases::horizon(),
            RoundRobin,
            PostHorizonReverse {
                island: A,
                commit_channel: LINK
            }
        ),
        Err(VerifyError::InvalidHorizon(A, LINK))
    );
}

#[test]
fn preexisting_deadlock_is_never_attributed_to_the_fault() {
    let mut spec = cases::burst();
    spec.islands[0].actions.clear();
    assert_eq!(
        inject_fault(&spec, Priority, word(0, 1)),
        Err(VerifyError::Cluster(ClusterError::Deadlock))
    );
}

#[test]
fn a_masked_loop_change_before_a_commit_fails_the_suite() {
    let mut spec = cases::horizon();
    let mut source = reversible_loop();
    spec.islands[0] = source.islands.remove(0);
    spec.islands[0].actions.push(Send {
        channel: LINK,
        reg: 1,
    });
    let report = run_suite([("masked", spec)]).unwrap();
    for row in report.cases["masked"].policies.values() {
        assert_eq!(row.faults[0].outcome, Masked);
        assert!(row.faults[0].affected.registers.contains(&(A, 1)));
    }
    assert!(!report.passed());
    assert!(report.to_json().contains(r#""passed":false"#));
}
