#![doc = "Differential execution of finite spatial traces on the PISA-T word decoder."]

#[path = "../../examples/spatial_pisa/networks.rs"]
mod networks;
mod refusals;
#[path = "../../examples/spatial_pisa/report.rs"]
mod report;

use networks::*;
use recant_backend::spatial::*;
use recant_emu::asm::assemble;
use recant_emu::disasm::disassemble;
use recant_emu::encoding::{decode, encode};
use recant_emu::isa::{Instr, Reg};
use recant_emu::machine::{Dir, Machine, Trap};
use recant_emu::step::{bstep, fstep};
use recant_mir::spatial::ChannelOp::*;
use recant_mir::spatial::SchedulePolicy::*;
use recant_mir::spatial::*;
use std::collections::BTreeSet;

fn load(image: &LoweredSpatialPisa, initial: &SpatialState) -> Machine {
    let mut m = assemble(&image.asm).unwrap().machine;
    let memory = image.memory();
    assert_eq!(m.prog, image.words);
    assert_eq!(m.mem, vec![0; memory.words]);
    for (id, file) in &initial.registers {
        m.mem[memory.regions[id].clone()].copy_from_slice(file);
    }
    for (id, queue) in &initial.channels {
        for (index, value) in queue.iter().enumerate() {
            m.mem[memory.channels[id].start + index] = *value;
        }
    }
    m
}

fn check_image(p: &SpatialProgram, start: &SpatialState, policy: SchedulePolicy) -> SpatialRun {
    let base = lower_spatial_to_pisa(p, policy).unwrap();
    let image = base.for_input(start).unwrap();
    let expected = exec_forward(p, start, policy).unwrap();
    assert_eq!(image.cost, cost::report(p).unwrap());
    assert_eq!(image.schedule_len(), expected.schedule.len());
    assert_eq!(image.schedule, expected.schedule);
    assert_eq!(image.words.last(), Some(&encode(Instr::Halt)));
    for &word in &image.words {
        let instr = decode(word);
        assert_ne!(instr, Instr::Illegal);
        assert!(!instr.is_horizon());
        assert_eq!(encode(instr), word);
    }
    let listing = disassemble(&image.words);
    assert_eq!(assemble(&listing).unwrap().machine.prog, image.words);
    let entry = load(&image, start);
    let mut m = entry.clone();
    for _ in 1..image.instruction_count() {
        fstep(&mut m).unwrap();
    }
    assert_eq!(fstep(&mut m), Err(Trap::THalt));
    assert_eq!(m.pc as usize, image.instruction_count() - 1);
    assert_eq!(m.br, 0);
    assert_eq!(m.dir, Dir::Forward);
    assert_eq!(m.regs, [0; 32]);
    assert_eq!(m.park, [0; 32]);
    for (id, file) in &expected.state.registers {
        assert_eq!(&m.mem[image.memory().regions[id].clone()], file);
    }
    for (id, receipts) in &expected.committed {
        assert_eq!(&m.mem[image.memory().receipts[id].clone()], receipts);
    }
    let forward = run_lowered_forward(&base, start).unwrap();
    assert_eq!(forward.execution, expected);
    assert_eq!(forward.machine, m);
    assert_eq!(forward.forward_steps + 1, image.instruction_count());
    assert_eq!(forward.backward_steps, 0);
    assert!(forward.restored.is_none());
    if expected.committed.is_empty() {
        let both = run_lowered_roundtrip(&base, start).unwrap();
        assert_eq!(both.execution, forward.execution);
        assert_eq!(both.machine, m);
        assert_eq!(both.forward_steps, forward.forward_steps);
        assert_eq!(both.backward_steps, both.forward_steps);
        m.dir = m.dir.flip();
        for _ in 0..forward.forward_steps {
            bstep(&mut m).unwrap();
        }
        m.dir = m.dir.flip();
        assert_eq!(m, entry);
        assert_eq!(both.restored, Some(entry));
    } else {
        assert!(matches!(run_lowered_roundtrip(&base, start),
            Err(SpatialBackendError::IrreversibleCommit(id)) if expected.committed.contains_key(&id)));
    }
    forward
}

#[test]
fn report_escapes_labels_and_rejects_non_finite_costs() {
    let name = "α\"\\|\r\n\0\x1f_";
    assert_eq!(
        report::json_string(name),
        r#""α\"\\|\u000d\u000a\u0000\u001f_""#
    );
    assert_eq!(report::markdown_cell(name), r#"α"\\\|    \_"#);
    let mut cost = cost::report(&pair(1, 32, &[7]).program).unwrap();
    assert_eq!(report::checked_energy(&cost), Ok(cost.total_pj));
    cost.total_pj = -0.0;
    assert_eq!(report::checked_energy(&cost).unwrap().to_bits(), 0);
    assert!(!cost.to_json().contains(r#""total_pj":-0"#));
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        cost.total_pj = bad;
        assert!(report::checked_energy(&cost).is_err());
    }
    cost.total_pj = 0.0;
    cost.links[0].bandwidth_gbps = f64::INFINITY;
    assert!(report::checked_energy(&cost).is_err());
}

#[test]
fn canonical_networks_match_every_policy_and_inverse_bit_for_bit() {
    for case in suite() {
        let p = &case.program;
        let mut schedules = BTreeSet::new();
        let mut words = BTreeSet::new();
        let reference = verify_schedule_invariance(p, &case.initial).unwrap();
        for policy in SchedulePolicy::ALL {
            let run = check_image(p, &case.initial, policy);
            assert_eq!(run.execution.state, reference.state);
            assert_eq!(run.execution.transfers, reference.transfers);
            assert_eq!(run.execution.committed, reference.committed);
            schedules.insert(run.execution.schedule);
            words.insert(run.machine.prog.to_vec());
            if reference.committed.is_empty() {
                let inverse = p.invert().unwrap();
                let back = check_image(&inverse, &reference.state, policy);
                assert_eq!(back.execution.state, case.initial);
            }
        }
        if case.name.starts_with("pipeline-") {
            assert_eq!(schedules.len(), 4);
            assert_eq!(words.len(), 4);
        }
    }
}

#[test]
fn resident_tokens_wrap_in_both_directions_and_zero_uses_credit() {
    for capacity in 1..=4 {
        for count in 0..=capacity {
            let mut case = pair(capacity, 8, &[9, 0, 11, 3, 8, 29, 6]);
            case.initial
                .channels
                .get_mut(&AB)
                .unwrap()
                .extend(&[3, 0, 5, 1][..count]);
            for policy in SchedulePolicy::ALL {
                let run = check_image(&case.program, &case.initial, policy);
                let image = lower_spatial_to_pisa(&case.program, policy).unwrap();
                let ring = &run.machine.mem[image.memory().channels[&AB].clone()];
                let mut physical = vec![0; capacity];
                for (i, &word) in run.execution.state.channels[&AB].iter().enumerate() {
                    physical[(7 + i) % capacity] = word;
                }
                assert_eq!(ring, physical);
                let inverse = case.program.invert().unwrap();
                let undone = check_image(&inverse, &run.execution.state, policy);
                assert_eq!(undone.execution.state, case.initial);
            }
        }
    }
}

#[test]
fn full_words_signed_boundaries_carry_and_rotation_modulo_32() {
    let mut case = pair(1, 64, &[0x89ab_cdef, 0xfedc_ba98]);
    for imm in [
        0,
        0x7fff,
        0x8000,
        0xffff,
        0x10000,
        0xffff_8000,
        0x8000_0000,
        0x8000_0001,
        0xffff_ffff,
        0x1234_5678,
    ] {
        for bits in [0, 1, 15, 16, 31, 32, u32::MAX] {
            case.program.regions[0].ops = vec![
                AddImm { reg: 0, imm },
                RotlImm { reg: 0, bits },
                XorReg { dst: 1, src: 0 },
                SwapReg { a: 1, b: 1 },
                SwapReg { a: 1, b: 0 },
                Send {
                    channel: AB,
                    reg: 0,
                },
                Send {
                    channel: AB,
                    reg: 1,
                },
            ];
            let run = check_image(&case.program, &case.initial, RoundRobin);
            let rotated = 0x89ab_cdefu32.wrapping_add(imm).rotate_left(bits);
            assert_eq!(
                run.execution.state.registers[&B],
                [rotated ^ 0xfedc_ba98, rotated]
            );
        }
    }
}

#[test]
fn compile_only_maximum_ram_preserves_header_and_instruction_words() {
    let words = (u32::MAX as usize).min(isize::MAX as usize / size_of::<u32>());
    let mut program = pair(1, 32, &[7]).program;
    let small = lower_spatial_to_pisa(&program, RoundRobin).unwrap();
    program.topology.channels[0].capacity = words - 2;
    let large = lower_spatial_to_pisa(&program, RoundRobin).unwrap();
    assert_eq!(large.memory().channels[&AB], 2..words);
    assert_eq!(large.memory().words, words);
    assert!(large.asm.starts_with(&format!(".mem {words}\n")));
    assert_eq!(large.words, small.words);
}

#[test]
fn sorted_layout_handles_large_addresses_and_many_files() {
    let mut case = pair(2, 32, &[2]);
    let p = &mut case.program;
    p.topology.regions[1].local_words = 65_537;
    p.regions[1].ops = vec![
        Recv {
            channel: AB,
            reg: 65_536,
        },
        AddImm {
            reg: 65_536,
            imm: 0x1234_5678,
        },
    ];
    for n in 0..40 {
        let mut spec = p.topology.regions[0].clone();
        spec.id = RegionId(1000 + n);
        spec.name = format!("r{n}");
        p.regions.push(RegionProgram {
            region: spec.id,
            allows_horizon: false,
            ops: vec![AddImm { reg: 0, imm: n }],
        });
        p.topology.regions.push(spec);
    }
    let mut start = SpatialState::zeroed(&p.topology).unwrap();
    start.registers.insert(A, vec![2]);
    let first = lower_spatial_to_pisa(p, RoundRobin).unwrap();
    assert_eq!(first.memory().regions[&B], 0..65_537);
    assert_eq!(first.memory().regions[&A], 65_537..65_538);
    assert_eq!(first.memory().channels[&AB], 65_578..65_580);
    p.topology.regions.reverse();
    let next = lower_spatial_to_pisa(p, RoundRobin).unwrap();
    assert_eq!(first.memory(), next.memory());
    assert_eq!(first.asm, next.asm);
    let run = check_image(p, &start, ClockDriven);
    assert_eq!(run.execution.state.registers[&B][65_536], 0x1234_567a);
}

#[test]
fn commit_receipts_use_distinct_channel_ranges_and_preserve_pop_order() {
    let mut case = pair(1, 32, &[9, 12, 0]);
    let p = &mut case.program;
    p.topology
        .channels
        .push(link(AC, A, B, LinkKind::HybridBond));
    p.regions[0].ops[1] = Send {
        channel: AC,
        reg: 1,
    };
    p.regions[1].allows_horizon = true;
    p.regions[1].ops = vec![
        Commit { channel: AB },
        Commit { channel: AC },
        Commit { channel: AB },
    ];
    let image = lower_spatial_to_pisa(p, ProducerFirst).unwrap();
    let map = image.memory();
    assert_eq!(map.channels[&AC], 6..8);
    assert_eq!(map.channels[&AB], 8..9);
    assert_eq!(map.receipts[&AC], 9..10);
    assert_eq!(map.receipts[&AB], 10..12);
    let mut start = case.initial;
    start.channels.insert(AC, Default::default());
    for policy in SchedulePolicy::ALL {
        let run = check_image(p, &start, policy);
        assert_eq!(run.machine.mem[9..], [12, 9, 0]);
    }
}

#[test]
fn empty_program_halts_without_a_backward_step() {
    let run = check_image(
        &SpatialProgram::default(),
        &SpatialState::default(),
        ClockDriven,
    );
    assert_eq!(run.forward_steps, 0);
    assert!(run.machine.mem.is_empty());
}

#[test]
fn clock_edges_follow_the_last_dependency_even_after_a_long_stall() {
    let mut case = pair(1, 32, &[1, 2]);
    let p = &mut case.program;
    p.topology.regions[1].clock_period_ps = 3;
    for body in &mut p.regions {
        body.ops.truncate(1);
        body.ops.extend([AddImm { reg: 1, imm: 1 }; 2]);
    }
    for (period, order) in [(7, [A, B, B, A, B, A]), (u64::MAX, [A, B, B, B, A, A])] {
        p.topology.regions[0].clock_period_ps = period;
        let run = check_image(p, &case.initial, ClockDriven);
        assert_eq!(run.execution.schedule, order);
    }
}

#[test]
fn unexpected_output_at_halt_is_rejected() {
    let mut image = lower_spatial_to_pisa(&SpatialProgram::default(), RoundRobin).unwrap();
    image.words.insert(0, encode(Instr::Out { s: Reg::ZERO }));
    assert_eq!(
        run_lowered_forward(&image, &SpatialState::default()),
        Err(SpatialBackendError::MachineMismatch)
    );
}

#[test]
fn step_accounting_includes_the_stopping_attempt_and_uses_the_binary() {
    let case = pair(1, 32, &[1]);
    let mut image = lower_spatial_to_pisa(&case.program, RoundRobin).unwrap();
    let (run, work) =
        recant_meter::measure(|| run_lowered_roundtrip(&image, &case.initial).unwrap());
    assert_eq!(
        work.get(recant_meter::Unit::Emu),
        (run.forward_steps + run.backward_steps + 1) as u64
    );
    image.words[0] = encode(Instr::Illegal);
    assert_eq!(
        run_lowered_forward(&image, &case.initial),
        Err(SpatialBackendError::Trap {
            pc: 0,
            trap: Trap::TDecode
        })
    );
}
