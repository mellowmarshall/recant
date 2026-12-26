use crate::encoding::decode;
use crate::isa::{Instr, Reg, sext16, zext16};
use crate::vm_compile::{mark_barriers, patch_jumps, r_u8, single_op, valid};
use crate::vm_ir::{CompiledDir, FastOp, NO_IP, op};

fn try_fuse_bwd_branch(decoded: &[Instr], at: usize) -> Option<(FastOp, bool)> {
    let n = decoded.len();
    let p = at as u32;
    let src = |d: u32| -> Option<usize> {
        if d == 0 {
            return None;
        }
        let s = p.wrapping_sub(d) as usize;
        (s < n).then_some(s)
    };
    match decoded[at] {
        Instr::Cbra { off } => {
            let d = off.sext();
            let s = src(d)?;
            match decoded[s] {
                Instr::Bra { off: o } if o.sext() == d => {
                    Some((FastOp::new(op::JUMP_DIRECT, 0, 0, 0, s as u32), true))
                }
                Instr::Bnz { s: r, off: o } if sext16(o) == d => {
                    Some((FastOp::new(op::BRA_CBNZ, 0, r_u8(r), 0, s as u32), true))
                }
                Instr::Bgtz { s: r, off: o } if sext16(o) == d => {
                    Some((FastOp::new(op::BRA_CBGTZ, 0, r_u8(r), 0, s as u32), true))
                }
                _ => None,
            }
        }
        Instr::Cbnz { s: c, off } => {
            let d = sext16(off);
            let s = src(d)?;
            match decoded[s] {
                Instr::Bra { off: o } if o.sext() == d => {
                    Some((FastOp::new(op::BNZ_JUMP, r_u8(c), 0, 0, s as u32), true))
                }
                Instr::Bnz { s: r, off: o } if sext16(o) == d => Some((
                    FastOp::new(op::BNZ_CBNZ, r_u8(c), r_u8(r), 0, s as u32),
                    true,
                )),
                _ => None,
            }
        }
        Instr::Cbgtz { s: c, off } => {
            let d = sext16(off);
            let s = src(d)?;
            match decoded[s] {
                Instr::Bra { off: o } if o.sext() == d => {
                    Some((FastOp::new(op::BGTZ_JUMP, r_u8(c), 0, 0, s as u32), true))
                }
                Instr::Bgtz { s: r, off: o } if sext16(o) == d => Some((
                    FastOp::new(op::BGTZ_CBGTZ, r_u8(c), r_u8(r), 0, s as u32),
                    true,
                )),
                _ => None,
            }
        }
        _ => None,
    }
}

fn try_fuse_bwd(
    decoded: &[Instr],
    bar: &[bool],
    swapbr_reg: &[u8],
    at: usize,
) -> Option<(FastOp, usize, bool)> {
    let i0 = decoded[at];
    if let Some((fop, patch)) = try_fuse_bwd_branch(decoded, at) {
        return Some((fop, 1, patch));
    }
    if !valid(i0) {
        return None;
    }
    if at >= 3
        && !bar[at]
        && !bar[at - 1]
        && !bar[at - 2]
        && let (
            Instr::Xori { d: d3, imm: lo },
            Instr::Rotr { d: d2, sh: s2 },
            Instr::Xori { d: d1, imm: hi },
            Instr::Rotl { d: d0, sh: s0 },
        ) = (i0, decoded[at - 1], decoded[at - 2], decoded[at - 3])
        && s0.bits() == 16
        && s2.bits() == 16
        && d0 == d1
        && d0 == d2
        && d0 == d3
    {
        let imm = (u32::from(hi) << 16) | u32::from(lo);
        return Some((FastOp::new(op::XOR32, r_u8(d0), 0, 0, imm), 4, false));
    }
    if at >= 2 && !bar[at] && !bar[at - 1] {
        let (i1, i2) = (decoded[at - 1], decoded[at - 2]);
        if valid(i1) && valid(i2) {
            let f3 = match (i0, i1, i2) {
                (
                    Instr::Rotr { d: d2, sh: s2 },
                    Instr::Xori { d: d1, imm: hi },
                    Instr::Rotl { d: d0, sh: s0 },
                ) if s0.bits() == 16 && s2.bits() == 16 && d0 == d1 && d0 == d2 => {
                    Some(FastOp::new(op::XOR_HI, r_u8(d0), 0, 0, u32::from(hi) << 16))
                }
                (
                    Instr::Xori { d: w2, imm: 1 },
                    Instr::Sltux { d, a, b },
                    Instr::Xori { d: w0, imm: 1 },
                ) if w0 == b && w0 == w2 && a != w0 => {
                    Some(FastOp::new(op::NOT3, r_u8(d), r_u8(a), r_u8(w0), 0))
                }
                (Instr::Neg { d: d2 }, Instr::Mac { d: d1, a, b }, Instr::Neg { d: d0 })
                    if d0 == d1 && d0 == d2 =>
                {
                    Some(FastOp::new(op::ADD_MAC3, r_u8(d0), r_u8(a), r_u8(b), 0))
                }
                (
                    Instr::Rotl { d: d2, sh },
                    Instr::Xor { d: d1, s: a1 },
                    Instr::Add { d: a0, s: b0 },
                ) if d1 == d2 && a0 == a1 => Some(FastOp::new(
                    op::ROTR_XOR_SUB,
                    r_u8(d1),
                    r_u8(a0),
                    r_u8(b0),
                    sh.bits(),
                )),
                _ => None,
            };
            if let Some(fop) = f3 {
                return Some((fop, 3, false));
            }
        }
    }
    if matches!(i0, Instr::Xori { imm: 0, .. }) {
        let mut count = 1usize;
        while count < 4
            && at >= count
            && !bar[at + 1 - count]
            && matches!(decoded[at - count], Instr::Xori { d, imm: 0 } if d != Reg::ZERO)
        {
            count += 1;
        }
        if count >= 2 {
            return Some((FastOp::new(op::NOP, 0, 0, 0, count as u32), count, false));
        }
    }
    if at >= 1 && !bar[at] && valid(decoded[at - 1]) {
        return try_fuse_bwd2(i0, decoded[at - 1], at, swapbr_reg);
    }
    None
}

fn try_fuse_bwd2(
    i0: Instr,
    i1: Instr,
    at: usize,
    swapbr_reg: &[u8],
) -> Option<(FastOp, usize, bool)> {
    let fop = match (i0, i1) {
        (Instr::Addi { d: d0, imm }, Instr::Swapbr { d: d1 })
            if d0 == d1 && imm != 0 && imm != 0x8000 =>
        {
            let site = (at - 1) as u32;
            let target = site.wrapping_add(sext16(imm)) as usize;
            if swapbr_reg.get(target).copied() == Some(r_u8(d0)) {
                let neg = (0i16).wrapping_sub(imm as i16) as u16;
                let [lo, hi] = neg.to_le_bytes();
                return Some((
                    FastOp::new(op::CALL_SWAPBR, r_u8(d0), lo, hi, target as u32),
                    2,
                    true,
                ));
            }
            return None;
        }
        (Instr::Exch { d, a: a0 }, Instr::Xori { d: a1, imm }) if a0 == a1 => {
            FastOp::new(op::EXCH_XORI, r_u8(d), r_u8(a0), 0, zext16(imm))
        }
        (Instr::Exch { d, a: a0 }, Instr::Addi { d: a1, imm }) if a0 == a1 => FastOp::new(
            op::EXCH_ADDI,
            r_u8(d),
            r_u8(a0),
            0,
            0u32.wrapping_sub(sext16(imm)),
        ),
        (Instr::Xori { d: d0, imm: k0 }, Instr::Xori { d: d1, imm: k1 }) => FastOp::new(
            op::XORI2,
            r_u8(d0),
            r_u8(d1),
            0,
            u32::from(k0) | (u32::from(k1) << 16),
        ),
        (Instr::Rotl { d: d1, sh }, Instr::Xor { d: d0, s: a0 }) if d0 == d1 => {
            FastOp::new(op::ROTR_XOR, r_u8(d0), r_u8(a0), 0, sh.bits())
        }
        (Instr::Xor { d: d1, s: a1 }, Instr::Rotr { d: d0, sh }) if d0 == d1 => {
            FastOp::new(op::XOR_ROTL, r_u8(d0), r_u8(a1), 0, sh.bits())
        }
        (Instr::Andx { d, a, b }, Instr::Xori { d: x0, imm }) if x0 == b || x0 == a => {
            let other = if x0 == b { a } else { b };
            FastOp::new(op::ANDX_XORI, r_u8(d), r_u8(other), r_u8(x0), zext16(imm))
        }
        (Instr::Xori { d: x1, imm }, Instr::Andx { d, a, b }) if x1 == b || x1 == a => {
            let other = if x1 == b { a } else { b };
            FastOp::new(op::XORI_ANDX, r_u8(d), r_u8(other), r_u8(x1), zext16(imm))
        }
        _ => return None,
    };
    Some((fop, 2, false))
}

pub(crate) fn compile_bwd(words: &[u32]) -> CompiledDir {
    let n = words.len();
    let decoded: Vec<Instr> = words.iter().map(|&w| decode(w)).collect();
    let (bar, swapbr_reg) = mark_barriers(&decoded, true);
    let mut ops = Vec::with_capacity(n + 1);
    let mut ip_to_pc = Vec::with_capacity(n + 1);
    let mut pc_to_ip = vec![NO_IP; n + 1];
    let mut patches = Vec::new();
    let mut pc = n;
    while pc > 0 {
        let at = pc - 1;
        let ip = ops.len();
        pc_to_ip[pc] = ip as u32;
        ip_to_pc.push(pc as u32);
        if let Some((fop, step, patch)) = try_fuse_bwd(&decoded, &bar, &swapbr_reg, at) {
            if patch {
                patches.push(ip);
            }
            ops.push(fop);
            pc -= step;
        } else {
            ops.push(single_op(decoded[at], true));
            pc -= 1;
        }
    }
    pc_to_ip[0] = ops.len() as u32;
    ip_to_pc.push(0);
    ops.push(FastOp::slow());
    patch_jumps(&mut ops, &pc_to_ip, &patches);
    CompiledDir {
        ops,
        ip_to_pc,
        pc_to_ip,
        swapbr_reg,
    }
}
