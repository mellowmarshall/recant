#![doc = "Differential witnesses for schedule-specialized spatial images."]

#[path = "../../examples/spatial_pisa_opt/cases.rs"]
mod cases;
mod faults;
#[path = "../../examples/spatial_pisa/networks.rs"]
mod networks;
mod registers;

use networks::*;
use recant_backend::spatial;
use recant_backend::spatial_opt::*;
use recant_emu::asm::assemble;
use recant_emu::encoding::decode;
use recant_emu::isa::{Instr, Reg};
use recant_emu::machine::{Dir, Machine, Trap};
use recant_emu::step::{bstep, fstep};
use recant_mir::spatial::ChannelOp::*;
use recant_mir::spatial::SchedulePolicy::*;
use recant_mir::spatial::*;
use std::borrow::Cow;

fn load(image: &LoweredSpatialPisa, initial: &SpatialState) -> Machine {
    let mut m = assemble(&image.asm).unwrap().machine;
    assert_eq!(m.prog, image.words);
    assert_eq!(m.mem.len(), image.memory().words);
    for (id, words) in &initial.registers {
        m.mem[image.memory().regions[id].clone()].copy_from_slice(words);
    }
    for (id, queue) in &initial.channels {
        for (addr, &word) in image.memory().channels[id].clone().zip(queue) {
            m.mem[addr] = word;
        }
    }
    m
}

#[test]
fn all_networks_match_mir_and_recover_every_machine_word_or_refuse() {
    for case in cases::suite() {
        let Case {
            name,
            program,
            initial,
        } = &case;
        for policy in SchedulePolicy::ALL {
            let row = verify(name, program, initial, policy).unwrap();
            let base = lower_spatial_to_pisa(program, policy).unwrap();
            let image = base.for_input(initial).unwrap();
            assert_eq!(image.cost, cost::report(program).unwrap());
            let entry = load(&image, initial);
            let mut m = entry.clone();
            let expected = exec_forward(program, initial, policy).unwrap();
            let mut guards = 0;
            for _ in 1..image.instruction_count() {
                guards += usize::from(matches!(decode(m.prog[m.pc as usize]), Instr::Parkz { .. }));
                fstep(&mut m).unwrap();
            }
            assert_eq!(fstep(&mut m), Err(Trap::THalt));
            assert_eq!(m.regs, [0; 32]);
            assert_eq!(m.park, [0; 32]);
            assert_eq!(m.br, 0);
            let before = spatial::lower_spatial_to_pisa(program, policy).unwrap();
            let before = before.for_input(initial).unwrap();
            assert_eq!(
                guards,
                before
                    .words
                    .iter()
                    .filter(|&&w| matches!(decode(w), Instr::Parkz { .. }))
                    .count()
            );
            assert_eq!(row.before.instructions, before.words.len());
            assert_eq!(row.after.instructions, image.words.len());
            assert_eq!(row.before.fstep + 1, row.before.instructions);
            assert_eq!(row.after.fstep + 1, row.after.instructions);
            assert_eq!(row.before.ram_words, before.memory().words);
            assert_eq!(row.after.ram_words, m.mem.len());
            assert!(row.after.ram_words <= row.before.ram_words);
            assert!(
                row.after.instructions < row.before.instructions,
                "{name} {policy:?}"
            );
            assert_eq!(row.restored, expected.committed.is_empty());
            let run = run_lowered_forward(&base, initial).unwrap();
            assert_eq!(run.execution, expected);
            assert_eq!(run.machine, m);
            if row.restored {
                assert_eq!(row.after.bstep, row.after.fstep);
                m.dir = Dir::Backward;
                for _ in 0..row.after.bstep {
                    bstep(&mut m).unwrap();
                }
                m.dir = Dir::Forward;
                assert_eq!(m, entry);
                let inverse = program.invert().unwrap();
                verify(name, &inverse, &expected.state, policy).unwrap();
            } else {
                assert_eq!((row.before.bstep, row.after.bstep), (0, 0));
                assert_eq!(
                    run_lowered_roundtrip(&base, initial),
                    Err(SpatialBackendError::IrreversibleCommit(AB))
                );
                assert_eq!(
                    m.mem[image.memory().receipts[&AB].clone()],
                    [47, 0, u32::MAX]
                );
            }
        }
    }
}

#[test]
fn peak_occupancy_and_raw_residual_slots_in_both_directions() {
    for capacity in [1, 2, 3, 4, 8, 16] {
        let mut case = pair(capacity, 16, &(0..19).collect::<Vec<_>>());
        let program = &case.program;
        for policy in SchedulePolicy::ALL {
            let empty = lower_spatial_to_pisa(program, policy).unwrap();
            for count in 0..=capacity {
                let start = &mut case.initial;
                start
                    .channels
                    .insert(AB, (0..count as u32).map(|i| i * 3).collect());
                let image = empty.for_input(start).unwrap();
                assert_eq!(matches!(image, Cow::Borrowed(_)), count == 0);
                let run = run_lowered_roundtrip(&image, start).unwrap();
                let expected = exec_forward(program, start, policy).unwrap();
                assert_eq!(run.execution, expected);
                let mut len = count;
                let mut peak = len;
                for &id in &expected.schedule {
                    if id == A {
                        len += 1;
                        peak = peak.max(len);
                    } else {
                        len -= 1;
                    }
                }
                let slots = image.memory().channels[&AB].clone();
                assert_eq!(slots.len(), peak);
                let mut physical = vec![0; peak];
                for (i, &word) in expected.state.channels[&AB].iter().enumerate() {
                    physical[(19 + i) % peak] = word;
                }
                assert_eq!(run.machine.mem[slots], physical);
                let inverse = program.invert().unwrap();
                let back = lower_spatial_to_pisa(&inverse, policy).unwrap();
                let back = back.for_input(&expected.state).unwrap();
                let undo = run_lowered_roundtrip(&back, &expected.state).unwrap();
                assert_eq!(
                    undo.execution,
                    exec_forward(&inverse, &expected.state, policy).unwrap()
                );
                assert_eq!(&undo.execution.state, start);
                let slots = back.memory().channels[&AB].clone();
                let n = slots.len();
                let mut reversed = vec![0; n];
                for (i, &word) in start.channels[&AB].iter().enumerate() {
                    reversed[(n - 19 % n + i) % n] = word;
                }
                assert_eq!(undo.machine.mem[slots], reversed);
                assert_eq!(
                    image
                        .for_input(&SpatialState::zeroed(&program.topology).unwrap())
                        .unwrap()
                        .words,
                    empty.words
                );
            }
        }
    }
}

#[test]
fn only_disjoint_empty_single_slots_can_share_storage() {
    let mut case = cases::chain();
    let image = lower_spatial_to_pisa(&case.program, ProducerFirst).unwrap();
    let slots = &image.memory().channels;
    assert_eq!(slots[&AB], slots[&BD]);
    assert_eq!(slots[&AB].len(), 1);
    assert_eq!(image.memory().words, 4);
    case.initial.channels.get_mut(&AB).unwrap().push_back(0);
    let resident = image.for_input(&case.initial).unwrap();
    assert_ne!(
        resident.memory().channels[&AB],
        resident.memory().channels[&BD]
    );
    assert_eq!(resident.memory().words, 5);
    verify("resident", &case.program, &case.initial, ProducerFirst).unwrap();
    let mut two = pair(1, 8, &[0, 5]);
    let mut other = link(AC, A, B, LinkKind::OpticalWdm);
    other.capacity = 1;
    two.program.topology.channels.push(other);
    two.initial.channels.insert(AC, Default::default());
    two.program.regions[0].ops[1] = Send {
        channel: AC,
        reg: 1,
    };
    two.program.regions[1].ops[1] = Recv {
        channel: AC,
        reg: 1,
    };
    let overlap = lower_spatial_to_pisa(&two.program, ProducerFirst).unwrap();
    assert_ne!(
        overlap.memory().channels[&AB],
        overlap.memory().channels[&AC]
    );
    verify("overlap", &two.program, &two.initial, ProducerFirst).unwrap();
    let separate = lower_spatial_to_pisa(&two.program, ConsumerFirst).unwrap();
    assert_eq!(
        separate.memory().channels[&AB],
        separate.memory().channels[&AC]
    );
}

#[test]
fn huge_declarations_never_materialize_data_ram_during_codegen() {
    let words = (u32::MAX as usize).min(isize::MAX as usize / size_of::<u32>());
    let mut case = pair(1, 32, &[7]);
    let p = &mut case.program;
    p.topology.channels[0].capacity = words - 2;
    let compact = lower_spatial_to_pisa(p, RoundRobin).unwrap();
    assert_eq!(compact.memory().words, 3);
    assert!(compact.asm.starts_with(".mem 3\n"));
    assert_eq!(
        run_lowered_roundtrip(&compact, &case.initial)
            .unwrap()
            .execution
            .state
            .registers[&B],
        [7]
    );
    p.topology.channels[0].capacity = 1;
    p.topology.regions[0].local_words = words - 2;
    let large = lower_spatial_to_pisa(p, RoundRobin).unwrap();
    assert_eq!(large.memory().words, words);
    assert!(large.asm.starts_with(&format!(".mem {words}\n")));
    assert!(large.instruction_count() < 40);
    p.topology.regions[0].local_words += 1;
    assert_eq!(
        lower_spatial_to_pisa(p, RoundRobin).unwrap_err(),
        SpatialBackendError::MemoryLimit
    );
}

#[test]
fn unused_queue_can_later_hold_resident_tokens() {
    let mut case = pair(8, 8, &[]);
    let base = lower_spatial_to_pisa(&case.program, RoundRobin).unwrap();
    assert_eq!(base.memory().words, 0);
    let run = run_lowered_roundtrip(&base, &case.initial).unwrap();
    assert_eq!(run.forward_steps, 0);
    case.initial.channels.get_mut(&AB).unwrap().extend([0, 77]);
    let image = base.for_input(&case.initial).unwrap();
    assert_eq!(image.memory().channels[&AB], 0..2);
    assert_eq!(
        run_lowered_roundtrip(&base, &case.initial)
            .unwrap()
            .machine
            .mem,
        [0, 77]
    );
    case.initial.channels.get_mut(&AB).unwrap().extend([0; 7]);
    assert_eq!(
        base.for_input(&case.initial).unwrap_err(),
        SpatialBackendError::Invalid(SpatialError::CapacityExceeded(AB))
    );
    case.initial.channels.clear();
    assert_eq!(
        base.for_input(&case.initial).unwrap_err(),
        SpatialBackendError::Invalid(SpatialError::StateShape)
    );
}

#[test]
fn stable_escaped_reports_price_only_successful_steps() {
    let case = pair(1, 8, &[6]);
    let label = "α|*_`[x]\\<>\r\n&\"\x00\x1f";
    let mut row = verify(label, &case.program, &case.initial, RoundRobin).unwrap();
    let m = row.after;
    assert_eq!(m.lal2(), m.fstep as u128 * 64);
    assert_eq!(m.s2lal(), m.fstep as u128 * 128);
    assert_eq!(report::to_json(&[]).lines().count(), 1);
    for restored in [true, false] {
        row.restored = restored;
        let rows = std::slice::from_ref(&row);
        let json = report::to_json(rows);
        let md = report::to_markdown(rows);
        let status = if restored { "restored" } else { "refused" };
        assert!(json.contains(r#""network":"α|*_`[x]\\<>\r\n&\"\u0000\u001f""#));
        assert!(md.contains(r#"α\|\*\_\`\[x\]\\&lt;&gt;  &amp;"  "#));
        assert!(json.contains(&format!(
            r#""2lal_pulses":{},"s2lal_pulses":{}"#,
            m.lal2(),
            m.s2lal()
        )));
        assert!(json.contains(&format!(r#""reverse":"{status}""#)));
        assert!(md.contains(status));
        assert!(json.contains("[I] UNCALIBRATED") && md.contains("[I] UNCALIBRATED"));
        assert_eq!(json, report::to_json(rows));
        assert_eq!(md, report::to_markdown(rows));
    }
}
