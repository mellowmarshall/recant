use recant_mir::spatial::ChannelOp::{self, *};

fn identity(op: ChannelOp) -> bool {
    match op {
        AddImm { imm, .. } => imm == 0,
        RotlImm { bits, .. } => bits % 32 == 0,
        SwapReg { a, b } => a == b,
        _ => false,
    }
}

/// Reduce an already validated trace in linear time. The output prefix is
/// always in normal form. A fold changes only the immediate of its last
/// instruction, and a deletion exposes a shorter normal prefix. No rule
/// matches a transfer or a horizon. Spatial MIR has no immediate XOR.
pub fn simplify(ops: &mut Vec<ChannelOp>) -> usize {
    let original = ops.len();
    let mut len = 0;
    for i in 0..original {
        let mut op = ops[i];
        if identity(op) {
            continue;
        }
        if len > 0 {
            let previous = ops[len - 1];
            match (previous, op) {
                (AddImm { reg, imm }, AddImm { reg: r, imm: n }) if reg == r => {
                    op = AddImm {
                        reg,
                        imm: imm.wrapping_add(n),
                    };
                    len -= 1;
                }
                (RotlImm { reg, bits }, RotlImm { reg: r, bits: n }) if reg == r => {
                    op = RotlImm {
                        reg,
                        bits: bits.wrapping_add(n) % 32,
                    };
                    len -= 1;
                }
                (SwapReg { a, b }, SwapReg { a: x, b: y })
                    if (a, b) == (x, y) || (a, b) == (y, x) =>
                {
                    len -= 1;
                    continue;
                }
                (XorReg { dst, src }, _) if dst != src && previous == op => {
                    len -= 1;
                    continue;
                }
                _ => {}
            }
        }
        if !identity(op) {
            ops[len] = op;
            len += 1;
        }
    }
    ops.truncate(len);
    original - len
}
