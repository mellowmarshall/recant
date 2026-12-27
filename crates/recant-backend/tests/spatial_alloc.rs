#![doc = "Bank ceilings, ownership, spill bijections and full PISA-T differential execution."]

#[path = "../examples/spatial_alloc/cases.rs"]
mod cases;
#[path = "../examples/spatial_pisa/networks.rs"]
mod networks;

use networks::*;
use recant_backend::spatial::*;
use recant_backend::spatial_alloc::*;
use recant_emu::encoding::{decode, encode};
use recant_emu::isa::{Instr, Reg};
#[path = "spatial_alloc/refusals.rs"]
mod refusals;
use recant_mir::spatial::ChannelOp::*;
use recant_mir::spatial::SchedulePolicy::*;
use recant_mir::spatial::*;
use std::collections::BTreeSet;

fn config(physical_regs: usize) -> AllocConfig {
    AllocConfig { physical_regs }
}

fn lower(case: &Case, bank: usize) -> AllocatedSpatialPisa {
    lower_spatial_allocated(&case.program, &case.initial, RoundRobin, config(bank)).unwrap()
}

fn check(case: &Case, bank: usize) {
    for policy in SchedulePolicy::ALL {
        let (p, input) = (&case.program, &case.initial);
        let image = lower_spatial_allocated(p, input, policy, config(bank)).unwrap();
        let reference = lower_spatial_to_pisa(p, policy).unwrap();
        let expected = exec_forward(p, input, policy).unwrap();
        let run = if expected.committed.is_empty() {
            let base = run_lowered_roundtrip(&reference, input).unwrap();
            assert_eq!(base.execution, expected);
            assert!(base.restored.is_some());
            assert_eq!(
                exec_backward(p, &expected.state, policy).unwrap().state,
                *input
            );
            let (run, meter) = recant_meter::measure(|| image.run_roundtrip(input).unwrap());
            assert!(run.restored);
            assert_eq!(run.forward_steps, run.backward_steps);
            assert_eq!(
                meter.get(recant_meter::Unit::Emu) as usize,
                2 * run.forward_steps + p.regions.len()
            );
            run
        } else {
            assert_eq!(
                run_lowered_forward(&reference, input).unwrap().execution,
                expected
            );
            let id = *expected.committed.keys().next().unwrap();
            assert_eq!(
                image.run_roundtrip(input),
                Err(AllocError::IrreversibleCommit(id))
            );
            image.run_forward(input).unwrap()
        };
        assert_eq!(
            run.execution, expected,
            "{} {policy:?} bank {bank}",
            case.name
        );
        assert_eq!(
            run.forward_steps,
            image
                .instructions
                .values()
                .map(|v| v.len() - 1)
                .sum::<usize>()
        );
    }
}

#[test]
fn canonical_and_wide_networks_recover_every_state() {
    for case in networks::suite().into_iter().chain(cases::suite()) {
        for bank in [3, 4, 16] {
            check(&case, bank);
        }
    }
}

#[test]
fn inverse_traces_and_resident_queues_wrap_both_ways() {
    for capacity in 1..=4 {
        let mut case = pair(capacity, 8, &[9, 0, 11, 13, 7, 1]);
        case.initial
            .channels
            .get_mut(&AB)
            .unwrap()
            .extend([0, 23, 25, 5][..capacity].iter());
        check(&case, 3);
        let end = exec_forward(&case.program, &case.initial, ClockDriven)
            .unwrap()
            .state;
        let inverse = case.program.invert().unwrap();
        let back = lower_spatial_allocated(&inverse, &end, RoundRobin, config(3)).unwrap();
        assert_eq!(
            back.run_roundtrip(&end).unwrap().execution.state,
            case.initial
        );
        check(
            &Case {
                program: inverse,
                initial: end,
                name: "inverse".into(),
            },
            4,
        );
    }
}

#[test]
fn bank_bounds_disjoint_slots_and_reversible_words() {
    for case in cases::suite() {
        for bank in [3, 4, 8, 16, 32] {
            let image = lower(&case, bank);
            verify_static(&image).unwrap();
            let plan = &image.allocation;
            let mut addresses = BTreeSet::new();
            if plan.staging {
                addresses.insert(0);
            }
            for range in plan
                .memory
                .channels
                .values()
                .chain(plan.memory.receipts.values())
            {
                for addr in range.clone() {
                    assert!(addresses.insert(addr));
                }
            }
            for (&id, island) in &plan.islands {
                let mut taken = BTreeSet::new();
                for &home in &island.homes {
                    match home {
                        Home::Register(r) => {
                            assert!(r != Reg::ZERO && r.index() < bank && taken.insert(r));
                        }
                        Home::Spill(addr) => {
                            assert!(plan.memory.regions[&id].contains(&addr));
                            assert!(addresses.insert(addr));
                        }
                    }
                }
                assert_eq!(image.instructions[&id].last(), Some(&Instr::Halt));
                for &op in &image.instructions[&id] {
                    assert!(!op.is_horizon());
                    assert_eq!(decode(encode(op)), op);
                    assert!(op.operands().iter().all(|r| r.index() < bank));
                }
            }
            assert!(addresses.into_iter().eq(0..plan.memory.words));
        }
    }
}

#[test]
fn cold_words_spill_and_hot_words_stay_resident() {
    let mut case = cases::wide(12);
    let image = lower(&case, 4);
    for island in image.allocation.islands.values() {
        assert_eq!(island.live.peak, 12);
        assert!(island.live.interferes(0, 11));
        assert_eq!(
            island.live.touches,
            [19, 19, 19, 19, 19, 19, 19, 19, 19, 19, 19, 22]
        );
        assert_eq!(island.homes[11], Home::Register(Reg::from_bits(2)));
        assert_eq!(island.homes[0], Home::Register(Reg::from_bits(3)));
        assert!(
            island.homes[1..11]
                .iter()
                .all(|h| matches!(h, Home::Spill(_)))
        );
    }
    assert_eq!(image.spill_pairs(), 380);
    case.program.topology.regions.reverse();
    assert_eq!(lower(&case, 4).allocation, image.allocation);
    assert_eq!(lower(&case, 16).spill_pairs(), 0);
}

#[test]
fn commit_fences_split_intervals_and_refuse_reversal() {
    let mut case = pair(1, 32, &[0x1234_5678, 99]);
    let body = &mut case.program.regions[1];
    body.allows_horizon = true;
    body.ops = vec![
        Recv {
            channel: AB,
            reg: 0,
        },
        AddImm { reg: 0, imm: 1 },
        Commit { channel: AB },
        XorReg { dst: 0, src: 1 },
    ];
    case.initial.registers.get_mut(&B).unwrap()[1] = u32::MAX;
    check(&case, 3);
    let image = lower(&case, 3);
    let live = &image.allocation.islands[&B].live;
    assert_eq!(
        live.ranges,
        [
            LiveRange {
                reg: 0,
                start: 0,
                end: 2
            },
            LiveRange {
                reg: 0,
                start: 3,
                end: 4
            },
            LiveRange {
                reg: 1,
                start: 3,
                end: 4
            },
        ]
    );
    assert_eq!(live.peak, 2);
    assert_eq!(
        image
            .run_forward(&case.initial)
            .unwrap()
            .execution
            .committed[&AB],
        [99]
    );
    case.program.regions[0].ops.truncate(1);
    case.program.regions[1].ops.truncate(2);
    check(&case, 3);
}

#[test]
fn ownership_splits_ranges_at_both_transfer_ends() {
    let mut case = pair(1, 32, &[7, 0]);
    case.program.regions[0].ops = vec![
        Send {
            channel: AB,
            reg: 0,
        },
        AddImm { reg: 0, imm: 9 },
        Send {
            channel: AB,
            reg: 0,
        },
    ];
    case.program.regions[1]
        .ops
        .insert(1, SwapReg { a: 1, b: 1 });
    let image = lower(&case, 3);
    let send = &image.allocation.islands[&A].live;
    assert_eq!(send.ranges.len(), 2);
    assert_eq!((send.ranges[0].end, send.ranges[1].start), (1, 1));
    let recv = &image.allocation.islands[&B].live;
    assert_eq!(recv.ranges.len(), 3);
    assert_eq!(recv.touches, [1, 2]);
    assert_eq!(recv.peak, 1);
    assert!(!recv.interferes(0, 1));
    check(&case, 3);
}

#[test]
fn minimum_atomic_bank_includes_zero_but_excludes_shift_immediates() {
    let mut case = pair(1, 32, &[7, 9]);
    case.program.regions[0].ops = vec![XorReg { dst: 0, src: 1 }];
    case.program.regions[1].ops.clear();
    for bank in [1, 2] {
        assert_eq!(
            allocate_spatial_program(&case.program, config(bank)),
            Err(AllocError::InsufficientBank(3, bank))
        );
    }
    assert_eq!(
        allocate_spatial_program(&case.program, config(0)),
        Err(AllocError::InsufficientBank(1, 0))
    );
    assert_eq!(
        allocate_spatial_program(&case.program, config(33)),
        Err(AllocError::BankTooLarge(33))
    );
    check(&case, 3);
    case.program.regions[0].ops = vec![
        RotlImm {
            reg: 1,
            bits: u32::MAX,
        },
        AddImm {
            reg: 1,
            imm: 0xffff_8000,
        },
    ];
    assert_eq!(
        allocate_spatial_program(&case.program, config(1)),
        Err(AllocError::InsufficientBank(2, 1))
    );
    check(&case, 2);
    case.program.regions[0].ops.push(AddImm {
        reg: 1,
        imm: 0x8000,
    });
    assert_eq!(
        allocate_spatial_program(&case.program, config(2)),
        Err(AllocError::InsufficientBank(3, 2))
    );
    check(&pair(1, 32, &[u32::MAX]), 2);
    let empty = SpatialProgram::default();
    assert!(
        verify_allocated(
            "empty",
            &empty,
            &SpatialState::default(),
            RoundRobin,
            config(1)
        )
        .unwrap()
        .restored
    );
}

#[test]
fn high_addresses_unused_values_and_full_width_additions_roundtrip() {
    let mut case = pair(65_537, 64, &[u32::MAX, 0x1234_5678, 0x8000_0000]);
    case.program.regions[0].ops.insert(
        0,
        AddImm {
            reg: 2,
            imm: 0xabcd_ef01,
        },
    );
    case.program.topology.regions[0].local_words += 1;
    case.initial
        .registers
        .get_mut(&A)
        .unwrap()
        .push(0x4711_aaaa);
    check(&case, 3);
    check(&case, 4);
}

#[test]
fn reports_are_deterministic_escaped_and_measured() {
    let mut rows = cases::sweep().unwrap();
    let again = cases::sweep().unwrap();
    assert_eq!(rows.len(), 7 * 4 * 4);
    let json = report::to_json(&rows);
    let md = report::to_markdown(&rows);
    assert_eq!(json, report::to_json(&again));
    assert_eq!(md, report::to_markdown(&again));
    assert!(json.starts_with(r#"{"schema":"recant.backend.spatial_alloc.v1","runs":["#));
    assert!(
        json.contains(r#""register_reduction":29,"spill_slots":22,"spills":418,"unspills":418"#)
    );
    assert!(
        json.contains(r#""word_delta":-1,"baseline_steps":2932,"steps":4218,"step_overhead":1286"#)
    );
    assert!(md.contains("| 2932 → 4218 | +1286 | 4218 | restored |"));
    assert!(md.contains("| 72 → 64 | -8 | 0 | refused |"));
    for r in &rows {
        assert_eq!(r.restored, r.network != "commit");
        assert!(r.used_regs <= r.physical_regs);
        assert_eq!(r.spills, r.unspills);
        assert_eq!(r.baseline_used_regs, 4);
        assert_eq!(
            r.total_regs,
            r.physical_regs
                * if matches!(
                    r.network.as_str(),
                    "diamond" | "heterogeneous" | "multi_rate"
                ) {
                    4
                } else {
                    2
                }
        );
        assert_eq!(r.backward_steps, if r.restored { r.steps } else { 0 });
    }
    rows[0].network = "α|_\n<>&\"\\\0".into();
    assert!(report::to_json(&rows).contains(r#"α|_\n<>&\"\\\u0000"#));
    assert!(report::to_markdown(&rows).contains(r#"α\|\_ &lt;&gt;&amp;"\\ "#));
}
