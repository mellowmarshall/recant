use super::networks::{self, *};
use recant_mir::spatial::ChannelOp::*;
use recant_mir::spatial::*;

pub fn chain() -> Case {
    let mut case = pair(1, 32, &[0xfeed_beef]);
    case.name = "single-slot-chain".into();
    let p = &mut case.program;
    let mut sink = p.topology.regions[1].clone();
    sink.id = D;
    sink.name = "sink".into();
    p.topology.regions.push(sink);
    let mut second = link(BD, B, D, LinkKind::HybridBond);
    second.capacity = 1;
    p.topology.channels.push(second);
    p.regions[1].ops.push(Send {
        channel: BD,
        reg: 0,
    });
    p.regions.push(RegionProgram {
        region: D,
        allows_horizon: false,
        ops: vec![Recv {
            channel: BD,
            reg: 0,
        }],
    });
    case.initial.registers.insert(D, vec![0]);
    case.initial.channels.insert(BD, Default::default());
    case
}

fn stress() -> Case {
    let mut case = pair(8, 32, &(0..32).collect::<Vec<_>>());
    case.name = "redundant-32".into();
    let ops = &mut case.program.regions[0].ops;
    ops.clear();
    for reg in 0..32 {
        let peer = (reg + 1) % 32;
        ops.extend([
            AddImm { reg, imm: 0 },
            RotlImm { reg, bits: 32 },
            SwapReg { a: reg, b: peer },
            XorReg {
                dst: peer,
                src: reg,
            },
            AddImm { reg, imm: 37 },
            AddImm {
                reg,
                imm: 37u32.wrapping_neg(),
            },
            XorReg {
                dst: peer,
                src: reg,
            },
            SwapReg { a: peer, b: reg },
            AddImm { reg, imm: 1 },
            AddImm { reg, imm: 2 },
            Send { channel: AB, reg },
        ]);
    }
    case
}

pub fn suite() -> Vec<Case> {
    let mut cases = networks::suite();
    for (capacity, bits) in [(1, 8), (4, 16)] {
        let max = (1 << bits) - 1;
        let mut case = pair(capacity, bits, &[max, 0, 1, max - 1, 2]);
        case.name = format!("resident-u{bits}");
        case.initial.channels.get_mut(&AB).unwrap().push_back(0);
        cases.push(case);
    }
    cases.extend([chain(), stress()]);
    cases
}
