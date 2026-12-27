use super::networks::{self, *};
use recant_backend::spatial_alloc::{AllocError, report::Comparison, run_suite};
use recant_mir::spatial::{ChannelOp::*, LinkKind};

pub fn wide(words: usize) -> Case {
    let input: Vec<_> = (1..=words as u32)
        .map(|i| i.wrapping_mul(0x9e37_79b9))
        .collect();
    let mut case = pair(3, 32, &input);
    case.name = format!("wide_arx_{words}reg");
    let mut ops = Vec::new();
    for round in 0..3 {
        for reg in 0..words {
            let peer = (reg + 1) % words;
            ops.extend([
                AddImm {
                    reg,
                    imm: 0x89ab_cdef ^ (reg as u32 + round),
                },
                RotlImm {
                    reg,
                    bits: 31 - round * 7,
                },
                XorReg {
                    dst: peer,
                    src: reg,
                },
                SwapReg {
                    a: reg,
                    b: (reg + words / 2) % words,
                },
            ]);
        }
        ops.push(AddImm {
            reg: words - 1,
            imm: 7,
        });
    }
    case.program.regions[0].ops.splice(..0, ops.iter().copied());
    case.program.regions[1].ops.extend(ops);
    case
}

pub fn suite() -> Vec<Case> {
    let mut cases = Vec::new();
    for mut case in networks::suite() {
        match case.name.as_str() {
            "linear" | "diamond" | "commit" => {}
            "pipeline-wire" => {
                case.name = "heterogeneous".into();
                for (ch, kind) in case.program.topology.channels.iter_mut().zip([
                    LinkKind::HybridBond,
                    LinkKind::SerDes,
                    LinkKind::OpticalWdm,
                ]) {
                    ch.link = kind;
                }
            }
            "pipeline-serdes" => {
                case.name = "multi_rate".into();
                for (island, period) in case.program.topology.regions.iter_mut().zip([1, 13, 3, 91])
                {
                    island.clock_period_ps = period;
                }
            }
            _ => continue,
        }
        cases.push(case);
    }
    cases.extend([wide(8), wide(12)]);
    cases
}

pub fn sweep() -> Result<Vec<Comparison>, AllocError> {
    run_suite(
        suite()
            .iter()
            .map(|c| (c.name.as_str(), &c.program, &c.initial)),
        &[3, 4, 8, 16],
    )
}
