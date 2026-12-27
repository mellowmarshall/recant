use super::*;

#[test]
fn nested_cancellation_elides_all_local_ram_traffic() {
    let mut case = pair(1, 32, &[1, 2]);
    case.program.regions[0].ops = vec![
        SwapReg { a: 1, b: 0 },
        XorReg { dst: 1, src: 0 },
        AddImm { reg: 1, imm: 55 },
        RotlImm { reg: 0, bits: 17 },
        RotlImm { reg: 0, bits: 15 },
        AddImm {
            reg: 1,
            imm: 55u32.wrapping_neg(),
        },
        XorReg { dst: 1, src: 0 },
        SwapReg { a: 0, b: 1 },
    ];
    case.program.regions[1].ops.clear();
    let row = verify(&case.name, &case.program, &case.initial, ProducerFirst).unwrap();
    assert!(row.before.instructions > 30);
    assert_eq!(row.after.instructions, 1);
    assert_eq!(row.after.fstep, 0);
    let image = lower_spatial_to_pisa(&case.program, ProducerFirst).unwrap();
    assert_eq!(image.schedule, [A; 8]);
    for op in [AddImm { reg: 1, imm: 0 }, RotlImm { reg: 0, bits: 64 }] {
        case.program.regions[0].ops = vec![op];
        let image = lower_spatial_to_pisa(&case.program, RoundRobin).unwrap();
        assert_eq!(image.instruction_count(), 1);
    }
}

#[test]
fn hot_addresses_materialize_once_and_no_branch_survives() {
    for n in [1, 2, 4, 8] {
        let case = pair(n, 32, &[4; 24]);
        let image = lower_spatial_to_pisa(&case.program, ProducerFirst).unwrap();
        assert_eq!(image.memory().channels[&AB].len(), n);
        let mut loads = vec![0; n];
        let mut touches = vec![0; n];
        for &word in &image.words {
            match decode(word) {
                Instr::Xori { d, imm } if d.index() >= 4 => {
                    let i = d.index() - 4;
                    assert_eq!(imm as usize, image.memory().channels[&AB].start + i);
                    loads[i] += 1;
                }
                Instr::Exch { a, .. } if a.index() >= 4 => touches[a.index() - 4] += 1,
                Instr::Xori { .. }
                | Instr::Exch { .. }
                | Instr::Mxor { .. }
                | Instr::Parkz { .. }
                | Instr::Wakez { .. }
                | Instr::Halt => {}
                instr => panic!("unexpected pointer or control instruction {instr:?}"),
            }
        }
        assert_eq!(loads, vec![2; n]);
        assert_eq!(touches, vec![48 / n; n]);
    }
}

#[test]
fn large_addresses_register_pressure_and_signed_add_boundaries() {
    let mut case = pair(16, 32, &[0x8000_0001; 25]);
    case.program.topology.regions[1].local_words = 65_537;
    case.initial
        .registers
        .get_mut(&B)
        .unwrap()
        .resize(65_537, 0);
    let ops = &mut case.program.regions[0].ops;
    let mut updates = Vec::new();
    for reg in 0..25 {
        updates.extend([
            AddImm { reg, imm: 0x7fff },
            AddImm { reg, imm: 1 },
            AddImm {
                reg,
                imm: 0xfffffffd,
            },
            RotlImm { reg, bits: 1 },
            RotlImm { reg, bits: 32 },
            RotlImm { reg, bits: 34 },
            XorReg {
                dst: reg,
                src: (reg + 1) % 25,
            },
            SwapReg {
                a: reg,
                b: 24 - reg,
            },
            AddImm {
                reg,
                imm: 0xabc0_1234,
            },
        ]);
    }
    ops.splice(..0, updates);
    case.program.regions[1].ops[24] = Recv {
        channel: AB,
        reg: 65_536,
    };
    let image = lower_spatial_to_pisa(&case.program, ProducerFirst).unwrap();
    assert!(
        image
            .words
            .iter()
            .any(|&w| matches!(decode(w), Instr::Xor { .. }))
    );
    assert!(
        image
            .words
            .iter()
            .any(|&w| matches!(decode(w), Instr::Swap { .. }))
    );
    assert!(
        image
            .words
            .iter()
            .any(|&w| matches!(decode(w), Instr::Exch { a, .. } if a == Reg::from_bits(3)))
    );
    for policy in SchedulePolicy::ALL {
        let row = verify(&case.name, &case.program, &case.initial, policy).unwrap();
        assert!(row.after.instructions < row.before.instructions);
    }
}
