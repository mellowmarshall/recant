use super::simplify;
use recant_mir::spatial::ChannelOp::{self, *};

/// XOR a selected field of the frame into the corresponding positions
/// of a lane. Adding 2^30 to x toggles bit 30 and XORs old bit 30 into
/// bit 31, with overflow discarded. Thus x XOR (x + 2^30) has only a
/// constant bit 30 and the selected bit in position 31. Restore x after
/// each probe. The lane tracks the frame one bit ahead, so the selected
/// bit lands in its original position and the constant one bit below.
/// After the last probe the frame and lane are back in their own coordinates.
fn extract(ops: &mut Vec<ChannelOp>, frame: usize, lane: usize, shift: u32, width: u32) {
    let xor = XorReg {
        dst: lane,
        src: frame,
    };
    let carry = 1_u32 << 30;
    for bit in (shift..shift + width).rev() {
        let first = bit == shift + width - 1;
        ops.extend([
            RotlImm {
                reg: frame,
                bits: if first {
                    30_u32.wrapping_sub(bit) % 32
                } else {
                    1
                },
            },
            RotlImm {
                reg: lane,
                bits: if first { 31 - bit } else { 1 },
            },
            xor,
            AddImm {
                reg: frame,
                imm: carry,
            },
            xor,
            AddImm {
                reg: frame,
                imm: carry.wrapping_neg(),
            },
        ]);
    }
    ops.extend([
        RotlImm {
            reg: frame,
            bits: shift + 2,
        },
        RotlImm {
            reg: lane,
            bits: shift + 1,
        },
    ]);
}

/// On entry each register contains one zero-extended lane. Rotation
/// places its bits in a disjoint field. After XOR into the frame,
/// extraction cancels that lane exactly, leaving the known probe bias.
/// Subtracting the bias leaves zero. No extra registers are allocated.
/// Reversing the sequence splits an arbitrary u32 into its original lanes.
pub(super) fn pack(regs: &[usize], width: u16) -> Vec<ChannelOp> {
    let mut ops = Vec::new();
    let frame = regs[0];
    let bits = u32::from(width);
    for (i, &lane) in regs.iter().enumerate().skip(1) {
        let shift = i as u32 * bits;
        ops.extend([
            RotlImm {
                reg: lane,
                bits: shift,
            },
            XorReg {
                dst: frame,
                src: lane,
            },
        ]);
        extract(&mut ops, frame, lane, shift, bits);
        let bias = ((1_u32 << bits) - 1) << (shift - 1);
        ops.push(AddImm {
            reg: lane,
            imm: bias.wrapping_neg(),
        });
    }
    simplify(&mut ops);
    ops
}

pub(super) fn unpack(regs: &[usize], width: u16) -> Vec<ChannelOp> {
    pack(regs, width)
        .into_iter()
        .rev()
        .map(|op| op.invert().expect("frame operations are reversible"))
        .collect()
}
