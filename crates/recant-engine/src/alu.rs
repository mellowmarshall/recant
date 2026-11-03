//! The PE-local semantics: bit-exact 32-bit two's-complement words, as
//! PISA-T v0.1 (`spec/isa/README.md`) for the shared operations.

use crate::op::{NREGS, Op, Reg};

/// A PE register file. r0 is stored but always reads 0.
pub type Regs = [u32; NREGS];

/// The value of `r` (0 for r0).
pub fn get(regs: &Regs, r: Reg) -> u32 {
    if r == Reg::ZERO { 0 } else { regs[r.index()] }
}

/// The high 32 bits of the signed 64-bit product (`MULHX`).
pub fn mulh(a: u32, b: u32) -> u32 {
    ((i64::from(a as i32) * i64::from(b as i32)) >> 32) as u32
}

/// Apply a local operation (any operation but the moves and `NOP`, which
/// change nothing here). The operand rules of [`Op::check`] must hold.
pub fn apply(op: Op, regs: &mut Regs) {
    let g = |r: Reg| get(regs, r);
    let (d, v) = match op {
        Op::Add { d, s } => (d, g(d).wrapping_add(g(s))),
        Op::Sub { d, s } => (d, g(d).wrapping_sub(g(s))),
        Op::Xor { d, s } => (d, g(d) ^ g(s)),
        Op::Neg { d } => (d, g(d).wrapping_neg()),
        Op::Andx { d, a, b } => (d, g(d) ^ (g(a) & g(b))),
        Op::Orx { d, a, b } => (d, g(d) ^ (g(a) | g(b))),
        Op::Mac { d, a, b } => (d, g(d).wrapping_add(g(a).wrapping_mul(g(b)))),
        Op::Msub { d, a, b } => (d, g(d).wrapping_sub(g(a).wrapping_mul(g(b)))),
        Op::Mulhx { d, a, b } => (d, g(d) ^ mulh(g(a), g(b))),
        Op::Sltux { d, a, b } => (d, g(d) ^ u32::from(g(a) < g(b))),
        Op::Sllx { d, a, sh } => (d, g(d) ^ (g(a) << sh)),
        Op::Srlx { d, a, sh } => (d, g(d) ^ (g(a) >> sh)),
        Op::Rotl { d, sh } => (d, g(d).rotate_left(u32::from(sh))),
        Op::Rotr { d, sh } => (d, g(d).rotate_right(u32::from(sh))),
        Op::Swap { a, b } => {
            regs.swap(a.index(), b.index());
            return;
        }
        Op::Cswap { c, a, b } => {
            if g(c) != 0 {
                regs.swap(a.index(), b.index());
            }
            return;
        }
        Op::Nop | Op::Send { .. } | Op::Recv { .. } | Op::Unsend { .. } | Op::Unrecv { .. } => {
            return;
        }
    };
    regs[d.index()] = v;
}
