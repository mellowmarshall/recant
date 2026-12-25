//! The EX stage: the gate-pipelined S2LAL/2LAL datapath, `D` sub-cycles
//! deep (#2 §6: the prefix-tree adder, the Fredkin shifter, the MAC). A
//! value enters at the first sub-cycle and leaves at the last; the model
//! computes it from the operand copies latched at ID, so EX reads no
//! register. EXCH and MXOR make their values in MEM ([`crate::mem`]).

use recant_emu::isa::{Instr, Reg, sext16, zext16};

use crate::uop::{SmallWords, Uop};

/// The values EX makes for `u`'s write targets, index for index with
/// `u.writes`; EXCH and MXOR are left to MEM.
pub fn execute(u: &mut Uop) {
    let v = |r: Reg| u.val(r);
    u.results = match u.ctrl {
        Instr::Swap { a, b } => SmallWords::two(v(b), v(a)),
        Instr::Cswap { c, a, b } if v(c) != 0 => SmallWords::two(v(b), v(a)),
        Instr::Cswap { a, b, .. } => SmallWords::two(v(a), v(b)),
        Instr::Swapbr { .. } | Instr::In { .. } => SmallWords::one(u.aux),
        Instr::Burn { .. } => SmallWords::one(0),
        Instr::Exch { .. } | Instr::Mxor { .. } => SmallWords::empty(),
        _ if u.writes.len() == 1 => SmallWords::one(alu(u)),
        _ => SmallWords::empty(),
    };
}

/// The value EX writes for a plain instruction's single target, from the
/// latched operand values: the instruction's effect (forward) or its undo
/// (`back`). Only ADD, SUB, ADDI, MAC, ROTL and ROTR differ by direction.
fn alu(u: &Uop) -> u32 {
    let back = u.back;
    let acc = |x: u32, v: u32, sub: bool| {
        if sub {
            x.wrapping_sub(v)
        } else {
            x.wrapping_add(v)
        }
    };
    let v = |r: Reg| u.val(r);
    match u.ctrl {
        Instr::Add { d, s } => acc(v(d), v(s), back),
        Instr::Sub { d, s } => acc(v(d), v(s), !back),
        Instr::Addi { d, imm } => acc(v(d), sext16(imm), back),
        Instr::Mac { d, a, b } => acc(v(d), v(a).wrapping_mul(v(b)), back),
        Instr::Xor { d, s } => v(d) ^ v(s),
        Instr::Neg { d } => 0u32.wrapping_sub(v(d)),
        Instr::Xori { d, imm } => v(d) ^ zext16(imm),
        Instr::Andx { d, a, b } => v(d) ^ (v(a) & v(b)),
        Instr::Orx { d, a, b } => v(d) ^ (v(a) | v(b)),
        Instr::Sllx { d, a, sh } => v(d) ^ (v(a) << sh.bits()),
        Instr::Srlx { d, a, sh } => v(d) ^ (v(a) >> sh.bits()),
        Instr::Rotl { d, sh } if back => v(d).rotate_right(sh.bits()),
        Instr::Rotl { d, sh } => v(d).rotate_left(sh.bits()),
        Instr::Rotr { d, sh } if back => v(d).rotate_left(sh.bits()),
        Instr::Rotr { d, sh } => v(d).rotate_right(sh.bits()),
        Instr::Sltux { d, a, b } => v(d) ^ u32::from(v(a) < v(b)),
        _ => unreachable!("alu: a single-target plain instruction"),
    }
}
