use super::{Objective::*, SpatialOptConfig, coalesce, frame, rewrite_spatial_program};
use recant_mir::spatial::{
    ChannelId,
    ChannelOp::{self, *},
    ChannelSpec, LinkKind, RegionId, RegionProgram, RegionSpec, SchedulePolicy, SpatialProgram,
    SpatialState, cost, exec_backward, exec_forward, wf,
};
use recant_mir::target::TargetArch;

/// Each bit is an affine Boolean expression in the 32 independent input
/// bits and one constant. Reject any carry requiring a nonlinear product.
/// Equality of the masks proves equality on all 2^32 assignments at once.
const ONE: u64 = 1 << 32;
type Word = [u64; 32];

fn product(a: u64, b: u64) -> u64 {
    match (a, b) {
        (0, _) | (_, 0) => 0,
        (ONE, x) | (x, ONE) => x,
        _ => panic!("nonlinear carry"),
    }
}

fn symbolic(mut regs: Vec<Word>, ops: Vec<ChannelOp>) -> Vec<Word> {
    for op in ops {
        match op {
            RotlImm { reg, bits } => regs[reg].rotate_right((bits % 32) as usize),
            XorReg { dst, src } => {
                for i in 0..32 {
                    regs[dst][i] ^= regs[src][i];
                }
            }
            AddImm { reg, imm } => {
                let mut carry = 0;
                for (i, bit) in regs[reg].iter_mut().enumerate() {
                    let x = *bit;
                    let y = u64::from((imm >> i) & 1) * ONE;
                    *bit = x ^ y ^ carry;
                    if i < 31 {
                        carry = product(x, y) ^ product(x ^ y, carry);
                    }
                }
            }
            _ => panic!("unexpected codec operation"),
        }
    }
    regs
}

#[test]
fn exact_symbolic_full_domain_both_directions_and_clean_lanes() {
    for width in [8, 16] {
        let regs: Vec<_> = (0..32 / width).rev().collect();
        let mut packed = vec![[0; 32]; regs.len()];
        let mut lanes = packed.clone();
        for bit in 0..32 {
            packed[regs[0]][bit] = 1 << bit;
            lanes[regs[bit / width]][bit % width] = 1 << bit;
        }
        assert_eq!(
            symbolic(lanes.clone(), frame::pack(&regs, width as u16)),
            packed
        );
        assert_eq!(symbolic(packed, frame::unpack(&regs, width as u16)), lanes);
    }
}

fn stream(width: u16, frames: usize) -> SpatialProgram {
    let mut p = SpatialProgram::default();
    let channel = ChannelId(42);
    let n = usize::from(32 / width) * frames;
    for id in [RegionId(5), RegionId(8)] {
        let sending = id == RegionId(5);
        p.topology.regions.push(RegionSpec {
            id,
            name: format!("port{}", id.0),
            arch: TargetArch::PisaT,
            clock_period_ps: 200,
            local_words: n,
        });
        p.regions.push(RegionProgram {
            region: id,
            allows_horizon: false,
            ops: (0..n)
                .map(|reg| {
                    if sending {
                        Send { channel, reg }
                    } else {
                        Recv {
                            channel,
                            reg: n - 1 - reg,
                        }
                    }
                })
                .collect(),
        });
    }
    p.topology.channels.push(ChannelSpec {
        id: channel,
        name: "samples".into(),
        word_bits: width,
        capacity: 1,
        src: RegionId(5),
        dst: RegionId(8),
        link: LinkKind::SerDes,
    });
    p
}

#[test]
fn mir_frames_preserve_asymmetric_payloads_at_one_credit() {
    let patterns = [
        0,
        u32::MAX,
        0x8000_00ff,
        0x00ff_8000,
        0xffff_0000,
        0x0000_ffff,
        0xff00_817e,
        0x1234_abcd,
        0x80ff_0001,
    ];
    for bits in [8, 16] {
        let p = stream(bits, patterns.len());
        let mut initial = SpatialState::zeroed(&p.topology).unwrap();
        let input = initial.registers.get_mut(&RegionId(5)).unwrap();
        for (i, word) in input.iter_mut().enumerate() {
            let n = usize::from(32 / bits);
            *word = (patterns[i / n] >> ((i % n) * usize::from(bits))) & ((1 << bits) - 1);
        }
        let packed = coalesce::candidate(&p, 0).unwrap();
        let expected = exec_forward(&p, &initial, SchedulePolicy::RoundRobin).unwrap();
        for fwd in SchedulePolicy::ALL {
            let got = exec_forward(&packed, &initial, fwd).unwrap();
            assert_eq!(got.state, expected.state);
            assert_eq!(got.transfers[&ChannelId(42)], patterns);
            for back in SchedulePolicy::ALL {
                let restored = exec_backward(&packed, &got.state, back).unwrap();
                assert_eq!(restored.state, initial);
            }
        }
    }
}

#[test]
fn faster_link_alone_cannot_pay_for_extra_instructions() {
    for link in [LinkKind::SerDes, LinkKind::HybridBond, LinkKind::OpticalWdm] {
        let mut p = stream(16, 1);
        p.topology.channels[0].link = link;
        let packed = coalesce::candidate(&p, 0).unwrap();
        let a = cost::report(&p).unwrap();
        let b = cost::report(&packed).unwrap();
        assert_eq!(a.total_pj, b.total_pj);
        assert!(b.total_latency_ps < a.total_latency_ps);
        for objective in [MinEnergy, MinEdp] {
            let r = rewrite_spatial_program(
                &p,
                SpatialOptConfig {
                    objective,
                    ..Default::default()
                },
            )
            .unwrap();
            assert!(r.frames.is_empty());
            assert_eq!(r.placement.optimized.regions, p.regions);
        }
    }
}

#[test]
fn only_complete_distinct_adjacent_forward_groups_qualify() {
    let p = stream(16, 2);
    for side in 0..2 {
        let mut conflict = p.clone();
        conflict.regions[side]
            .ops
            .insert(1, AddImm { reg: 1, imm: 1 });
        assert!(coalesce::candidate(&conflict, 0).is_none());
        let mut alias = p.clone();
        alias.regions[side].ops[1] = alias.regions[side].ops[0];
        assert!(coalesce::candidate(&alias, 0).is_none());
    }
    let mut tail = p.clone();
    for region in &mut tail.regions {
        region.ops.pop();
    }
    wf::check(&tail).unwrap();
    assert!(coalesce::candidate(&tail, 0).is_none());
    assert!(coalesce::candidate(&p.invert().unwrap(), 0).is_none());
    let mut commit = p.clone();
    commit.regions[1].allows_horizon = true;
    commit.regions[1].ops[3] = Commit {
        channel: ChannelId(42),
    };
    wf::check(&commit).unwrap();
    assert!(coalesce::candidate(&commit, 0).is_none());
    let mut wire = p.clone();
    wire.topology.channels[0].link = LinkKind::SyncWire;
    assert!(coalesce::candidate(&wire, 0).is_none());
    for bits in [1, 7, 12, 17, 32, 64] {
        let mut other = p.clone();
        other.topology.channels[0].word_bits = bits;
        assert!(coalesce::candidate(&other, 0).is_none());
    }
}
