use crate::code::static_trap;
use crate::encoding::decode;
use crate::isa::{Instr, Reg, sext16, zext16};
use crate::vm_ir::{CompiledDir, FastOp, NO_IP, op};

#[inline(always)]
pub(crate) fn r_u8(r: Reg) -> u8 {
    r.index() as u8
}

#[inline(always)]
pub(crate) fn valid(i: Instr) -> bool {
    static_trap(i).is_none()
}

pub(crate) fn mark_barriers(decoded: &[Instr], back: bool) -> (Vec<bool>, Vec<u8>) {
    let n = decoded.len();
    let mut bar = vec![false; n + 1];
    let mut swapbr_reg = vec![0u8; n];
    if back {
        bar[n] = true;
    } else {
        bar[0] = true;
    }
    let mark = |bar: &mut [bool], idx: u32| {
        let i = idx as usize;
        if i < n {
            bar[i] = true;
            bar[i + 1] = true;
        }
    };
    for (pc, &ins) in decoded.iter().enumerate() {
        let p = pc as u32;
        match ins {
            Instr::Bnz { off, .. }
            | Instr::Cbnz { off, .. }
            | Instr::Bgtz { off, .. }
            | Instr::Cbgtz { off, .. } => {
                let d = sext16(off);
                if d != 0 {
                    mark(&mut bar, p.wrapping_add(d));
                    mark(&mut bar, p.wrapping_sub(d));
                }
            }
            Instr::Bra { off } | Instr::Cbra { off } => {
                let d = off.sext();
                if d != 0 {
                    mark(&mut bar, p.wrapping_add(d));
                    mark(&mut bar, p.wrapping_sub(d));
                }
            }
            Instr::Swapbr { d } if d != Reg::ZERO => {
                swapbr_reg[pc] = r_u8(d);
                if back {
                    bar[pc] = true;
                } else {
                    bar[pc + 1] = true;
                }
            }
            _ => {}
        }
    }
    (bar, swapbr_reg)
}

pub(crate) fn single_op(ins: Instr, back: bool) -> FastOp {
    if static_trap(ins).is_some() {
        return FastOp::slow();
    }
    match ins {
        Instr::Add { d, s } => {
            FastOp::new(if back { op::SUB } else { op::ADD }, r_u8(d), r_u8(s), 0, 0)
        }
        Instr::Sub { d, s } => {
            FastOp::new(if back { op::ADD } else { op::SUB }, r_u8(d), r_u8(s), 0, 0)
        }
        Instr::Xor { d, s } => FastOp::new(op::XOR, r_u8(d), r_u8(s), 0, 0),
        Instr::Neg { d } => FastOp::new(op::NEG, r_u8(d), 0, 0, 0),
        Instr::Addi { d, imm } => {
            let v = sext16(imm);
            let imm = if back { 0u32.wrapping_sub(v) } else { v };
            FastOp::new(op::ADDI, r_u8(d), 0, 0, imm)
        }
        Instr::Xori { d, imm } => FastOp::new(op::XORI, r_u8(d), 0, 0, zext16(imm)),
        Instr::Andx { d, a, b } => FastOp::new(op::ANDX, r_u8(d), r_u8(a), r_u8(b), 0),
        Instr::Orx { d, a, b } => FastOp::new(op::ORX, r_u8(d), r_u8(a), r_u8(b), 0),
        Instr::Mac { d, a, b } => FastOp::new(
            if back { op::MAC_SUB } else { op::MAC },
            r_u8(d),
            r_u8(a),
            r_u8(b),
            0,
        ),
        Instr::Sllx { d, a, sh } => FastOp::new(op::SLLX, r_u8(d), r_u8(a), 0, sh.bits()),
        Instr::Srlx { d, a, sh } => FastOp::new(op::SRLX, r_u8(d), r_u8(a), 0, sh.bits()),
        Instr::Rotl { d, sh } => FastOp::new(
            if back { op::ROTR } else { op::ROTL },
            r_u8(d),
            0,
            0,
            sh.bits(),
        ),
        Instr::Rotr { d, sh } => FastOp::new(
            if back { op::ROTL } else { op::ROTR },
            r_u8(d),
            0,
            0,
            sh.bits(),
        ),
        Instr::Sltux { d, a, b } => FastOp::new(op::SLTUX, r_u8(d), r_u8(a), r_u8(b), 0),
        Instr::Swap { a, b } => FastOp::new(op::SWAP, r_u8(a), r_u8(b), 0, 0),
        Instr::Cswap { c, a, b } => FastOp::new(op::CSWAP, r_u8(a), r_u8(b), r_u8(c), 0),
        Instr::Exch { d, a } => FastOp::new(op::EXCH, r_u8(d), r_u8(a), 0, 0),
        Instr::Mxor { d, a } => FastOp::new(op::MXOR, r_u8(d), r_u8(a), 0, 0),
        Instr::Swapbr { d } => FastOp::new(
            if back { op::SWAPBR_BWD } else { op::SWAPBR_FWD },
            r_u8(d),
            0,
            0,
            0,
        ),
        _ => FastOp::slow(),
    }
}

pub(crate) fn patch_jumps(ops: &mut [FastOp], pc_to_ip: &[u32], patches: &[usize]) {
    for &ip in patches {
        let target_pc = ops[ip].imm as usize;
        let target_ip = pc_to_ip.get(target_pc).copied().unwrap_or(NO_IP);
        if target_ip != NO_IP {
            ops[ip].imm = target_ip;
        } else {
            ops[ip] = FastOp::slow();
        }
    }
}

fn try_fuse_fwd_branch(decoded: &[Instr], pc: usize) -> Option<(FastOp, bool)> {
    let n = decoded.len();
    let p = pc as u32;
    let target = |d: u32| -> Option<(usize, u32)> {
        if d == 0 {
            return None;
        }
        let t = p.wrapping_add(d) as usize;
        (t < n).then_some((t, (t as u32).wrapping_add(1)))
    };
    match decoded[pc] {
        Instr::Bra { off } => {
            let d = off.sext();
            let (t, next_pc) = target(d)?;
            match decoded[t] {
                Instr::Cbra { off: o } if o.sext() == d => {
                    Some((FastOp::new(op::JUMP_DIRECT, 0, 0, 0, next_pc), true))
                }
                Instr::Cbnz { s: c, off: o } if sext16(o) == d => {
                    Some((FastOp::new(op::BRA_CBNZ, 0, r_u8(c), 0, next_pc), true))
                }
                Instr::Cbgtz { s: c, off: o } if sext16(o) == d => {
                    Some((FastOp::new(op::BRA_CBGTZ, 0, r_u8(c), 0, next_pc), true))
                }
                _ => None,
            }
        }
        Instr::Bnz { s, off } => {
            let d = sext16(off);
            let (t, next_pc) = target(d)?;
            match decoded[t] {
                Instr::Cbra { off: o } if o.sext() == d => {
                    Some((FastOp::new(op::BNZ_JUMP, r_u8(s), 0, 0, next_pc), true))
                }
                Instr::Cbnz { s: c, off: o } if sext16(o) == d => Some((
                    FastOp::new(op::BNZ_CBNZ, r_u8(s), r_u8(c), 0, next_pc),
                    true,
                )),
                _ => None,
            }
        }
        Instr::Bgtz { s, off } => {
            let d = sext16(off);
            let (t, next_pc) = target(d)?;
            match decoded[t] {
                Instr::Cbra { off: o } if o.sext() == d => {
                    Some((FastOp::new(op::BGTZ_JUMP, r_u8(s), 0, 0, next_pc), true))
                }
                Instr::Cbgtz { s: c, off: o } if sext16(o) == d => Some((
                    FastOp::new(op::BGTZ_CBGTZ, r_u8(s), r_u8(c), 0, next_pc),
                    true,
                )),
                _ => None,
            }
        }
        _ => None,
    }
}

fn try_fuse_fwd(
    decoded: &[Instr],
    bar: &[bool],
    swapbr_reg: &[u8],
    pc: usize,
) -> Option<(FastOp, usize, bool)> {
    let n = decoded.len();
    let i0 = decoded[pc];
    if let Some((fop, patch)) = try_fuse_fwd_branch(decoded, pc) {
        return Some((fop, 1, patch));
    }
    if !valid(i0) {
        return None;
    }
    if pc + 3 < n
        && !bar[pc + 1]
        && !bar[pc + 2]
        && !bar[pc + 3]
        && let (
            Instr::Rotl { d: d0, sh: s0 },
            Instr::Xori { d: d1, imm: hi },
            Instr::Rotr { d: d2, sh: s2 },
            Instr::Xori { d: d3, imm: lo },
        ) = (i0, decoded[pc + 1], decoded[pc + 2], decoded[pc + 3])
        && s0.bits() == 16
        && s2.bits() == 16
        && d0 == d1
        && d0 == d2
        && d0 == d3
    {
        let imm = (u32::from(hi) << 16) | u32::from(lo);
        return Some((FastOp::new(op::XOR32, r_u8(d0), 0, 0, imm), 4, false));
    }
    if pc + 2 < n && !bar[pc + 1] && !bar[pc + 2] {
        let (i1, i2) = (decoded[pc + 1], decoded[pc + 2]);
        if valid(i1) && valid(i2) {
            let f3 = match (i0, i1, i2) {
                (
                    Instr::Rotl { d: d0, sh: s0 },
                    Instr::Xori { d: d1, imm: hi },
                    Instr::Rotr { d: d2, sh: s2 },
                ) if s0.bits() == 16 && s2.bits() == 16 && d0 == d1 && d0 == d2 => {
                    Some(FastOp::new(op::XOR_HI, r_u8(d0), 0, 0, u32::from(hi) << 16))
                }
                (
                    Instr::Xori { d: w0, imm: 1 },
                    Instr::Sltux { d, a, b },
                    Instr::Xori { d: w2, imm: 1 },
                ) if w0 == b && w0 == w2 && a != w0 => {
                    Some(FastOp::new(op::NOT3, r_u8(d), r_u8(a), r_u8(w0), 0))
                }
                (Instr::Neg { d: d0 }, Instr::Mac { d: d1, a, b }, Instr::Neg { d: d2 })
                    if d0 == d1 && d0 == d2 =>
                {
                    Some(FastOp::new(op::SUB_MAC3, r_u8(d0), r_u8(a), r_u8(b), 0))
                }
                (
                    Instr::Add { d: a0, s: b0 },
                    Instr::Xor { d: d1, s: a1 },
                    Instr::Rotl { d: d2, sh },
                ) if a0 == a1 && d1 == d2 => Some(FastOp::new(
                    op::ADD_XOR_ROTL,
                    r_u8(d1),
                    r_u8(a0),
                    r_u8(b0),
                    sh.bits(),
                )),
                (
                    Instr::Rotr { d: d0, sh },
                    Instr::Xor { d: d1, s: a1 },
                    Instr::Sub { d: a2, s: b2 },
                ) if d0 == d1 && a1 == a2 => Some(FastOp::new(
                    op::ROTR_XOR_SUB,
                    r_u8(d0),
                    r_u8(a1),
                    r_u8(b2),
                    sh.bits(),
                )),
                (Instr::Addi { d: d0, imm }, Instr::Neg { d: d1 }, Instr::Swapbr { d: d2 })
                    if d0 == d1 && d0 == d2 =>
                {
                    Some(FastOp::new(op::RET_SWAPBR, r_u8(d0), 0, 0, sext16(imm)))
                }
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
            && pc + count < n
            && !bar[pc + count]
            && matches!(decoded[pc + count], Instr::Xori { d, imm: 0 } if d != Reg::ZERO)
        {
            count += 1;
        }
        if count >= 2 {
            return Some((FastOp::new(op::NOP, 0, 0, 0, count as u32), count, false));
        }
    }
    if pc + 1 < n && !bar[pc + 1] && valid(decoded[pc + 1]) {
        return try_fuse_fwd2(i0, decoded[pc + 1], pc, swapbr_reg);
    }
    None
}

fn try_fuse_fwd2(
    i0: Instr,
    i1: Instr,
    pc: usize,
    swapbr_reg: &[u8],
) -> Option<(FastOp, usize, bool)> {
    let fop = match (i0, i1) {
        (Instr::Addi { d: d0, imm }, Instr::Swapbr { d: d1 }) if d0 == d1 && imm != 0 => {
            let site = (pc as u32).wrapping_add(1);
            let target = site.wrapping_add(sext16(imm)) as usize;
            if swapbr_reg.get(target).copied() == Some(r_u8(d0)) {
                let [lo, hi] = imm.to_le_bytes();
                let next_pc = (target as u32).wrapping_add(1);
                return Some((
                    FastOp::new(op::CALL_SWAPBR, r_u8(d0), lo, hi, next_pc),
                    2,
                    true,
                ));
            }
            return None;
        }
        (Instr::Xori { d: a0, imm }, Instr::Exch { d, a: a1 }) if a0 == a1 => {
            FastOp::new(op::XORI_EXCH, r_u8(d), r_u8(a0), 0, zext16(imm))
        }
        (Instr::Exch { d, a: a0 }, Instr::Xori { d: a1, imm }) if a0 == a1 => {
            FastOp::new(op::EXCH_XORI, r_u8(d), r_u8(a0), 0, zext16(imm))
        }
        (Instr::Xori { d: a0, imm }, Instr::Mxor { d, a: a1 }) if a0 == a1 => {
            FastOp::new(op::XORI_MXOR, r_u8(d), r_u8(a0), 0, zext16(imm))
        }
        (Instr::Addi { d: a0, imm }, Instr::Exch { d, a: a1 }) if a0 == a1 => {
            FastOp::new(op::ADDI_EXCH, r_u8(d), r_u8(a0), 0, sext16(imm))
        }
        (Instr::Exch { d, a: a0 }, Instr::Addi { d: a1, imm }) if a0 == a1 => {
            FastOp::new(op::EXCH_ADDI, r_u8(d), r_u8(a0), 0, sext16(imm))
        }
        (Instr::Xori { d: d0, imm: k0 }, Instr::Xori { d: d1, imm: k1 }) => FastOp::new(
            op::XORI2,
            r_u8(d0),
            r_u8(d1),
            0,
            u32::from(k0) | (u32::from(k1) << 16),
        ),
        (Instr::Xor { d: d0, s: a0 }, Instr::Rotl { d: d1, sh }) if d0 == d1 => {
            FastOp::new(op::XOR_ROTL, r_u8(d0), r_u8(a0), 0, sh.bits())
        }
        (Instr::Rotr { d: d0, sh }, Instr::Xor { d: d1, s: a1 }) if d0 == d1 => {
            FastOp::new(op::ROTR_XOR, r_u8(d0), r_u8(a1), 0, sh.bits())
        }
        (Instr::Rotl { d: d0, sh }, Instr::Xor { d: d1, s: a1 }) if d0 == d1 => {
            FastOp::new(op::ROTL_XOR, r_u8(d0), r_u8(a1), 0, sh.bits())
        }
        (Instr::Add { d: a0, s: b0 }, Instr::Rotl { d: d1, sh }) => {
            FastOp::new(op::ADD_ROTL, r_u8(d1), r_u8(a0), r_u8(b0), sh.bits())
        }
        (Instr::Add { d: a0, s: b0 }, Instr::Xor { d: d1, s: a1 }) if a0 == a1 => {
            FastOp::new(op::ADD_XOR, r_u8(d1), r_u8(a0), r_u8(b0), 0)
        }
        (Instr::Xor { d: d0, s: a0 }, Instr::Sub { d: a1, s: b1 }) if a0 == a1 => {
            FastOp::new(op::XOR_SUB, r_u8(d0), r_u8(a0), r_u8(b1), 0)
        }
        (Instr::Xori { d: x0, imm }, Instr::Andx { d, a, b }) if x0 == b || x0 == a => {
            let other = if x0 == b { a } else { b };
            FastOp::new(op::XORI_ANDX, r_u8(d), r_u8(other), r_u8(x0), zext16(imm))
        }
        (Instr::Andx { d, a, b }, Instr::Xori { d: x1, imm }) if x1 == b || x1 == a => {
            let other = if x1 == b { a } else { b };
            FastOp::new(op::ANDX_XORI, r_u8(d), r_u8(other), r_u8(x1), zext16(imm))
        }
        _ => return None,
    };
    Some((fop, 2, false))
}

pub(crate) fn compile_fwd(words: &[u32]) -> CompiledDir {
    let n = words.len();
    let decoded: Vec<Instr> = words.iter().map(|&w| decode(w)).collect();
    let (bar, swapbr_reg) = mark_barriers(&decoded, false);
    let mut ops = Vec::with_capacity(n + 1);
    let mut ip_to_pc = Vec::with_capacity(n + 1);
    let mut pc_to_ip = vec![NO_IP; n + 1];
    let mut patches = Vec::new();
    let mut pc = 0usize;
    while pc < n {
        let ip = ops.len();
        pc_to_ip[pc] = ip as u32;
        ip_to_pc.push(pc as u32);
        if let Some((fop, step, patch)) = try_fuse_fwd(&decoded, &bar, &swapbr_reg, pc) {
            if patch {
                patches.push(ip);
            }
            ops.push(fop);
            pc += step;
        } else {
            ops.push(single_op(decoded[pc], false));
            pc += 1;
        }
    }
    pc_to_ip[n] = ops.len() as u32;
    ip_to_pc.push(n as u32);
    ops.push(FastOp::slow());
    patch_jumps(&mut ops, &pc_to_ip, &patches);
    CompiledDir {
        ops,
        ip_to_pc,
        pc_to_ip,
        swapbr_reg,
    }
}
