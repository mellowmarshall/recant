use crate::isa::sext16;
use crate::machine::Trap;
use crate::vm_ir::{CompiledDir, MAX_FUSED_STEPS, NO_IP, op};

pub(crate) enum FastExit {
    Done(u32, u64),
    Slow(u32, u64),
    Trap(Trap, u32, u64),
}

#[inline(always)]
fn u8_reg(r: u8) -> usize {
    usize::from(r & 31)
}

pub(crate) fn run_unparked(
    compiled: &CompiledDir,
    mut ip: usize,
    regs: &mut [u32; 32],
    mem: &mut [u32],
    mut rem: u64,
) -> FastExit {
    let ops = &compiled.ops;
    while rem >= MAX_FUSED_STEPS {
        let Some(&fop) = ops.get(ip) else {
            return FastExit::Slow(compiled.ip_to_pc[ops.len() - 1], rem);
        };
        let d = u8_reg(fop.d);
        let a = u8_reg(fop.a);
        let b = u8_reg(fop.b);
        match fop.op {
            op::ADD => {
                regs[d] = regs[d].wrapping_add(regs[a]);
                rem -= 1;
                ip += 1;
            }
            op::SUB => {
                regs[d] = regs[d].wrapping_sub(regs[a]);
                rem -= 1;
                ip += 1;
            }
            op::XOR => {
                regs[d] ^= regs[a];
                rem -= 1;
                ip += 1;
            }
            op::NEG => {
                regs[d] = 0u32.wrapping_sub(regs[d]);
                rem -= 1;
                ip += 1;
            }
            op::ADDI => {
                regs[d] = regs[d].wrapping_add(fop.imm);
                rem -= 1;
                ip += 1;
            }
            op::XORI => {
                regs[d] ^= fop.imm;
                rem -= 1;
                ip += 1;
            }
            op::ANDX => {
                regs[d] ^= regs[a] & regs[b];
                rem -= 1;
                ip += 1;
            }
            op::ORX => {
                regs[d] ^= regs[a] | regs[b];
                rem -= 1;
                ip += 1;
            }
            op::MAC => {
                regs[d] = regs[d].wrapping_add(regs[a].wrapping_mul(regs[b]));
                rem -= 1;
                ip += 1;
            }
            op::MAC_SUB => {
                regs[d] = regs[d].wrapping_sub(regs[a].wrapping_mul(regs[b]));
                rem -= 1;
                ip += 1;
            }
            op::SLLX => {
                regs[d] ^= regs[a] << fop.imm;
                rem -= 1;
                ip += 1;
            }
            op::SRLX => {
                regs[d] ^= regs[a] >> fop.imm;
                rem -= 1;
                ip += 1;
            }
            op::ROTL => {
                regs[d] = regs[d].rotate_left(fop.imm);
                rem -= 1;
                ip += 1;
            }
            op::ROTR => {
                regs[d] = regs[d].rotate_right(fop.imm);
                rem -= 1;
                ip += 1;
            }
            op::SLTUX => {
                regs[d] ^= u32::from(regs[a] < regs[b]);
                rem -= 1;
                ip += 1;
            }
            op::SWAP => {
                regs.swap(d, a);
                rem -= 1;
                ip += 1;
            }
            op::CSWAP => {
                if regs[b] != 0 {
                    regs.swap(d, a);
                }
                rem -= 1;
                ip += 1;
            }
            op::EXCH => {
                let Some(slot) = mem.get_mut(regs[a] as usize) else {
                    return FastExit::Trap(Trap::TMem, compiled.ip_to_pc[ip], rem);
                };
                std::mem::swap(&mut regs[d], slot);
                rem -= 1;
                ip += 1;
            }
            op::MXOR => {
                let Some(&v) = mem.get(regs[a] as usize) else {
                    return FastExit::Trap(Trap::TMem, compiled.ip_to_pc[ip], rem);
                };
                regs[d] ^= v;
                rem -= 1;
                ip += 1;
            }
            op::XOR32 => {
                regs[d] ^= fop.imm;
                rem -= 4;
                ip += 1;
            }
            op::XOR_HI => {
                regs[d] ^= fop.imm;
                rem -= 3;
                ip += 1;
            }
            op::NOT3 => {
                regs[d] ^= u32::from(regs[a] < (regs[b] ^ 1));
                rem -= 3;
                ip += 1;
            }
            op::SUB_MAC3 => {
                regs[d] = regs[d].wrapping_sub(regs[a].wrapping_mul(regs[b]));
                rem -= 3;
                ip += 1;
            }
            op::ADD_MAC3 => {
                regs[d] = regs[d].wrapping_add(regs[a].wrapping_mul(regs[b]));
                rem -= 3;
                ip += 1;
            }
            op::XORI_EXCH => {
                let addr = regs[a] ^ fop.imm;
                let Some(slot) = mem.get_mut(addr as usize) else {
                    regs[a] = addr;
                    return FastExit::Trap(
                        Trap::TMem,
                        compiled.ip_to_pc[ip].wrapping_add(1),
                        rem - 1,
                    );
                };
                regs[a] = addr;
                std::mem::swap(&mut regs[d], slot);
                rem -= 2;
                ip += 1;
            }
            op::EXCH_XORI => {
                let Some(slot) = mem.get_mut(regs[a] as usize) else {
                    return FastExit::Trap(Trap::TMem, compiled.ip_to_pc[ip], rem);
                };
                std::mem::swap(&mut regs[d], slot);
                regs[a] ^= fop.imm;
                rem -= 2;
                ip += 1;
            }
            op::XORI_MXOR => {
                let addr = regs[a] ^ fop.imm;
                let Some(&v) = mem.get(addr as usize) else {
                    regs[a] = addr;
                    return FastExit::Trap(
                        Trap::TMem,
                        compiled.ip_to_pc[ip].wrapping_add(1),
                        rem - 1,
                    );
                };
                regs[a] = addr;
                regs[d] ^= v;
                rem -= 2;
                ip += 1;
            }
            op::ADDI_EXCH => {
                let addr = regs[a].wrapping_add(fop.imm);
                let Some(slot) = mem.get_mut(addr as usize) else {
                    regs[a] = addr;
                    return FastExit::Trap(
                        Trap::TMem,
                        compiled.ip_to_pc[ip].wrapping_add(1),
                        rem - 1,
                    );
                };
                regs[a] = addr;
                std::mem::swap(&mut regs[d], slot);
                rem -= 2;
                ip += 1;
            }
            op::EXCH_ADDI => {
                let Some(slot) = mem.get_mut(regs[a] as usize) else {
                    return FastExit::Trap(Trap::TMem, compiled.ip_to_pc[ip], rem);
                };
                std::mem::swap(&mut regs[d], slot);
                regs[a] = regs[a].wrapping_add(fop.imm);
                rem -= 2;
                ip += 1;
            }
            op::XORI2 => {
                regs[d] ^= fop.imm & 0xffff;
                regs[a] ^= fop.imm >> 16;
                rem -= 2;
                ip += 1;
            }
            op::NOP => {
                rem -= u64::from(fop.imm);
                ip += 1;
            }
            op::ADD_XOR_ROTL => {
                let va = regs[a].wrapping_add(regs[b]);
                regs[a] = va;
                regs[d] = (regs[d] ^ va).rotate_left(fop.imm);
                rem -= 3;
                ip += 1;
            }
            op::ROTR_XOR_SUB => {
                regs[d] = regs[d].rotate_right(fop.imm) ^ regs[a];
                regs[a] = regs[a].wrapping_sub(regs[b]);
                rem -= 3;
                ip += 1;
            }
            op::XOR_ROTL => {
                regs[d] = (regs[d] ^ regs[a]).rotate_left(fop.imm);
                rem -= 2;
                ip += 1;
            }
            op::ROTR_XOR => {
                regs[d] = regs[d].rotate_right(fop.imm) ^ regs[a];
                rem -= 2;
                ip += 1;
            }
            op::ROTL_XOR => {
                regs[d] = regs[d].rotate_left(fop.imm) ^ regs[a];
                rem -= 2;
                ip += 1;
            }
            op::ADD_ROTL => {
                regs[a] = regs[a].wrapping_add(regs[b]);
                regs[d] = regs[d].rotate_left(fop.imm);
                rem -= 2;
                ip += 1;
            }
            op::ADD_XOR => {
                let va = regs[a].wrapping_add(regs[b]);
                regs[a] = va;
                regs[d] ^= va;
                rem -= 2;
                ip += 1;
            }
            op::XOR_SUB => {
                regs[d] ^= regs[a];
                regs[a] = regs[a].wrapping_sub(regs[b]);
                rem -= 2;
                ip += 1;
            }
            op::XORI_ANDX => {
                let vb = regs[b] ^ fop.imm;
                regs[b] = vb;
                regs[d] ^= regs[a] & vb;
                rem -= 2;
                ip += 1;
            }
            op::ANDX_XORI => {
                regs[d] ^= regs[a] & regs[b];
                regs[b] ^= fop.imm;
                rem -= 2;
                ip += 1;
            }
            op::JUMP_DIRECT => {
                ip = fop.imm as usize;
                rem -= 2;
            }
            op::BNZ_JUMP => {
                if regs[d] != 0 {
                    ip = fop.imm as usize;
                    rem -= 2;
                } else {
                    ip += 1;
                    rem -= 1;
                }
            }
            op::BGTZ_JUMP => {
                if (regs[d] as i32) > 0 {
                    ip = fop.imm as usize;
                    rem -= 2;
                } else {
                    ip += 1;
                    rem -= 1;
                }
            }
            op::BNZ_CBNZ => {
                if regs[d] != 0 {
                    if regs[a] != 0 {
                        ip = fop.imm as usize;
                        rem -= 2;
                    } else {
                        return FastExit::Slow(compiled.ip_to_pc[ip], rem);
                    }
                } else {
                    ip += 1;
                    rem -= 1;
                }
            }
            op::BRA_CBNZ => {
                if regs[a] != 0 {
                    ip = fop.imm as usize;
                    rem -= 2;
                } else {
                    return FastExit::Slow(compiled.ip_to_pc[ip], rem);
                }
            }
            op::BGTZ_CBGTZ => {
                if (regs[d] as i32) > 0 {
                    if (regs[a] as i32) > 0 {
                        ip = fop.imm as usize;
                        rem -= 2;
                    } else {
                        return FastExit::Slow(compiled.ip_to_pc[ip], rem);
                    }
                } else {
                    ip += 1;
                    rem -= 1;
                }
            }
            op::BRA_CBGTZ => {
                if (regs[a] as i32) > 0 {
                    ip = fop.imm as usize;
                    rem -= 2;
                } else {
                    return FastExit::Slow(compiled.ip_to_pc[ip], rem);
                }
            }
            op::CALL_SWAPBR => {
                if regs[d] == 0 {
                    regs[d] = sext16(u16::from_le_bytes([fop.a, fop.b]));
                    ip = fop.imm as usize;
                    rem -= 3;
                } else {
                    return FastExit::Slow(compiled.ip_to_pc[ip], rem);
                }
            }
            op::RET_SWAPBR => {
                let off = 0u32.wrapping_sub(regs[d].wrapping_add(fop.imm));
                if off != 0 {
                    let target = compiled.ip_to_pc[ip].wrapping_add(2).wrapping_add(off) as usize;
                    if compiled.swapbr_reg.get(target).copied() == Some(fop.d) {
                        let next_ip = compiled.pc_to_ip[target + 1];
                        if next_ip != NO_IP {
                            regs[d] = off;
                            ip = next_ip as usize;
                            rem -= 4;
                            continue;
                        }
                    }
                }
                return FastExit::Slow(compiled.ip_to_pc[ip], rem);
            }
            op::SWAPBR_FWD => {
                let off = regs[d];
                if off == 0 {
                    ip += 1;
                    rem -= 1;
                } else {
                    let target = compiled.ip_to_pc[ip].wrapping_add(off) as usize;
                    if compiled.swapbr_reg.get(target).copied() == Some(fop.d) {
                        let next_ip = compiled.pc_to_ip[target + 1];
                        if next_ip != NO_IP {
                            ip = next_ip as usize;
                            rem -= 2;
                            continue;
                        }
                    }
                    return FastExit::Slow(compiled.ip_to_pc[ip], rem);
                }
            }
            op::SWAPBR_BWD => {
                let off = regs[d];
                if off == 0 {
                    ip += 1;
                    rem -= 1;
                } else {
                    let at = compiled.ip_to_pc[ip].wrapping_sub(1);
                    let target = at.wrapping_sub(off) as usize;
                    if compiled.swapbr_reg.get(target).copied() == Some(fop.d) {
                        let next_ip = compiled.pc_to_ip[target];
                        if next_ip != NO_IP {
                            ip = next_ip as usize;
                            rem -= 2;
                            continue;
                        }
                    }
                    return FastExit::Slow(compiled.ip_to_pc[ip], rem);
                }
            }
            _ => return FastExit::Slow(compiled.ip_to_pc[ip], rem),
        }
    }
    FastExit::Done(compiled.ip_to_pc[ip], rem)
}
