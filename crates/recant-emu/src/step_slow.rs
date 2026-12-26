use std::collections::VecDeque;

use crate::code::{Entry, PLAIN_BR0, WAKES_BWD, WAKES_FWD, entry as decode_entry};
use crate::isa::{Instr, Reg, sext16, zext16};
use crate::machine::{LIVE, NULL_ZERO, PEAK, Trap};
use crate::step::delta;

pub(crate) struct FastStep<'a> {
    pub(crate) pc: &'a mut u32,
    pub(crate) br: &'a mut u32,
    pub(crate) regs: &'a mut [u32; 32],
    pub(crate) park: &'a mut [u32; 32],
    pub(crate) parked: &'a mut u32,
    pub(crate) mem: &'a mut [u32],
    pub(crate) input: &'a mut VecDeque<u32>,
    pub(crate) output: &'a mut Vec<u32>,
}

#[inline(always)]
fn reg_idx(r: Reg) -> usize {
    r.index() & 31
}

#[inline(always)]
pub(crate) fn parked_mask(park: &[u32]) -> u32 {
    let mut mask = 0u32;
    for (r, &flag) in park.iter().enumerate() {
        if flag != LIVE {
            mask |= 1u32 << r;
        }
    }
    mask
}

#[inline(always)]
fn br_from_br(br: &mut u32, taken: bool, off: u32) -> Result<(), Trap> {
    if *br != 0 {
        return Err(Trap::TCome);
    }
    if taken {
        *br = off;
    }
    Ok(())
}

#[inline(always)]
fn come_from_br(br: &mut u32, taken: bool, off: u32) -> Result<(), Trap> {
    if taken {
        if *br != off {
            return Err(Trap::TCome);
        }
        *br = 0;
        Ok(())
    } else if *br != 0 {
        Err(Trap::TCome)
    } else {
        Ok(())
    }
}

#[inline(always)]
fn park_fast(d: Reg, zero: bool, s: &mut FastStep<'_>) -> Result<(), Trap> {
    let idx = reg_idx(d);
    if zero && s.regs[idx] != 0 {
        return Err(Trap::TNull);
    }
    s.park[idx] = if zero { NULL_ZERO } else { PEAK };
    *s.parked |= 1u32 << idx;
    Ok(())
}

#[inline(always)]
fn wake_fast(d: Reg, zero: bool, s: &mut FastStep<'_>) -> Result<(), Trap> {
    let idx = reg_idx(d);
    let want = if zero { NULL_ZERO } else { PEAK };
    if s.park[idx] != want {
        return Err(Trap::TPark);
    }
    if zero && s.regs[idx] != 0 {
        return Err(Trap::TNull);
    }
    s.park[idx] = LIVE;
    *s.parked &= !(1u32 << idx);
    Ok(())
}

#[inline(always)]
pub(crate) fn step_decoded<const BACK: bool>(
    at: u32,
    entry: Entry,
    s: &mut FastStep<'_>,
) -> Result<(), Trap> {
    let wake = if BACK { WAKES_BWD } else { WAKES_FWD };
    if (entry.flags & wake) == 0 && (*s.parked & entry.op_mask) != 0 {
        return Err(Trap::TPark);
    }
    if (entry.flags & PLAIN_BR0) != 0 && *s.br != 0 {
        return Err(Trap::TCome);
    }
    if let Some(t) = entry.static_trap {
        return Err(t);
    }
    match entry.instr {
        Instr::Add { d, s: src } => {
            let v = s.regs[reg_idx(src)];
            let x = &mut s.regs[reg_idx(d)];
            *x = if BACK {
                x.wrapping_sub(v)
            } else {
                x.wrapping_add(v)
            };
        }
        Instr::Sub { d, s: src } => {
            let v = s.regs[reg_idx(src)];
            let x = &mut s.regs[reg_idx(d)];
            *x = if BACK {
                x.wrapping_add(v)
            } else {
                x.wrapping_sub(v)
            };
        }
        Instr::Xor { d, s: src } => s.regs[reg_idx(d)] ^= s.regs[reg_idx(src)],
        Instr::Neg { d } => {
            let x = &mut s.regs[reg_idx(d)];
            *x = 0u32.wrapping_sub(*x);
        }
        Instr::Addi { d, imm } => {
            let v = sext16(imm);
            let x = &mut s.regs[reg_idx(d)];
            *x = if BACK {
                x.wrapping_sub(v)
            } else {
                x.wrapping_add(v)
            };
        }
        Instr::Xori { d, imm } => s.regs[reg_idx(d)] ^= zext16(imm),
        Instr::Andx { d, a, b } => s.regs[reg_idx(d)] ^= s.regs[reg_idx(a)] & s.regs[reg_idx(b)],
        Instr::Orx { d, a, b } => s.regs[reg_idx(d)] ^= s.regs[reg_idx(a)] | s.regs[reg_idx(b)],
        Instr::Mac { d, a, b } => {
            let v = s.regs[reg_idx(a)].wrapping_mul(s.regs[reg_idx(b)]);
            let x = &mut s.regs[reg_idx(d)];
            *x = if BACK {
                x.wrapping_sub(v)
            } else {
                x.wrapping_add(v)
            };
        }
        Instr::Sllx { d, a, sh } => s.regs[reg_idx(d)] ^= s.regs[reg_idx(a)] << sh.bits(),
        Instr::Srlx { d, a, sh } => s.regs[reg_idx(d)] ^= s.regs[reg_idx(a)] >> sh.bits(),
        Instr::Rotl { d, sh } => {
            let x = &mut s.regs[reg_idx(d)];
            *x = if BACK {
                x.rotate_right(sh.bits())
            } else {
                x.rotate_left(sh.bits())
            };
        }
        Instr::Rotr { d, sh } => {
            let x = &mut s.regs[reg_idx(d)];
            *x = if BACK {
                x.rotate_left(sh.bits())
            } else {
                x.rotate_right(sh.bits())
            };
        }
        Instr::Sltux { d, a, b } => {
            s.regs[reg_idx(d)] ^= u32::from(s.regs[reg_idx(a)] < s.regs[reg_idx(b)]);
        }
        Instr::Swap { a, b } => s.regs.swap(reg_idx(a), reg_idx(b)),
        Instr::Cswap { c, a, b } => {
            if s.regs[reg_idx(c)] != 0 {
                s.regs.swap(reg_idx(a), reg_idx(b));
            }
        }
        Instr::Exch { d, a } => {
            let slot = s
                .mem
                .get_mut(s.regs[reg_idx(a)] as usize)
                .ok_or(Trap::TMem)?;
            std::mem::swap(&mut s.regs[reg_idx(d)], slot);
        }
        Instr::Mxor { d, a } => {
            let v = *s.mem.get(s.regs[reg_idx(a)] as usize).ok_or(Trap::TMem)?;
            s.regs[reg_idx(d)] ^= v;
        }
        Instr::Bnz { s: src, off } => {
            let (taken, off) = (s.regs[reg_idx(src)] != 0, sext16(off));
            if BACK {
                come_from_br(s.br, taken, off)?;
            } else {
                br_from_br(s.br, taken, off)?;
            }
        }
        Instr::Cbnz { s: src, off } => {
            let (taken, off) = (s.regs[reg_idx(src)] != 0, sext16(off));
            if BACK {
                br_from_br(s.br, taken, off)?;
            } else {
                come_from_br(s.br, taken, off)?;
            }
        }
        Instr::Bgtz { s: src, off } => {
            let (taken, off) = ((s.regs[reg_idx(src)] as i32) > 0, sext16(off));
            if BACK {
                come_from_br(s.br, taken, off)?;
            } else {
                br_from_br(s.br, taken, off)?;
            }
        }
        Instr::Cbgtz { s: src, off } => {
            let (taken, off) = ((s.regs[reg_idx(src)] as i32) > 0, sext16(off));
            if BACK {
                br_from_br(s.br, taken, off)?;
            } else {
                come_from_br(s.br, taken, off)?;
            }
        }
        Instr::Bra { off } => {
            let off = off.sext();
            if BACK {
                come_from_br(s.br, true, off)?;
            } else {
                br_from_br(s.br, true, off)?;
            }
        }
        Instr::Cbra { off } => {
            let off = off.sext();
            if BACK {
                br_from_br(s.br, true, off)?;
            } else {
                come_from_br(s.br, true, off)?;
            }
        }
        Instr::Swapbr { d } => std::mem::swap(&mut s.regs[reg_idx(d)], s.br),
        Instr::Park { d } => {
            if BACK {
                wake_fast(d, false, s)?;
            } else {
                park_fast(d, false, s)?;
            }
        }
        Instr::Wake { d } => {
            if BACK {
                park_fast(d, false, s)?;
            } else {
                wake_fast(d, false, s)?;
            }
        }
        Instr::Parkz { d } => {
            if BACK {
                wake_fast(d, true, s)?;
            } else {
                park_fast(d, true, s)?;
            }
        }
        Instr::Wakez { d } => {
            if BACK {
                park_fast(d, true, s)?;
            } else {
                wake_fast(d, true, s)?;
            }
        }
        Instr::Burn { d } => {
            if BACK {
                return Err(Trap::THorizon);
            }
            if *s.br != 0 {
                return Err(Trap::TCome);
            }
            if d == Reg::ZERO {
                return Err(Trap::TZero);
            }
            s.regs[reg_idx(d)] = 0;
        }
        Instr::In { d } => {
            if BACK {
                return Err(Trap::THorizon);
            }
            if *s.br != 0 {
                return Err(Trap::TCome);
            }
            if d == Reg::ZERO {
                return Err(Trap::TZero);
            }
            let idx = reg_idx(d);
            if s.regs[idx] != 0 {
                return Err(Trap::TNull);
            }
            s.regs[idx] = s.input.pop_front().ok_or(Trap::TIn)?;
        }
        Instr::Out { s: src } => {
            if BACK {
                return Err(Trap::THorizon);
            }
            if *s.br != 0 {
                return Err(Trap::TCome);
            }
            s.output.push(s.regs[reg_idx(src)]);
        }
        Instr::Halt => return Err(Trap::THalt),
        Instr::Illegal => return Err(Trap::TDecode),
    }
    *s.pc = if BACK {
        at
    } else {
        at.wrapping_add(delta(*s.br))
    };
    Ok(())
}

#[inline(always)]
pub(crate) fn step_entry<const BACK: bool>(
    entries: &[Entry],
    s: &mut FastStep<'_>,
) -> Result<(), Trap> {
    let at = if BACK {
        s.pc.wrapping_sub(delta(*s.br))
    } else {
        *s.pc
    };
    let entry = *entries.get(at as usize).ok_or(Trap::TPc)?;
    step_decoded::<BACK>(at, entry, s)
}

#[inline(always)]
pub(crate) fn step_word<const BACK: bool>(words: &[u32], s: &mut FastStep<'_>) -> Result<(), Trap> {
    let at = if BACK {
        s.pc.wrapping_sub(delta(*s.br))
    } else {
        *s.pc
    };
    let word = *words.get(at as usize).ok_or(Trap::TPc)?;
    step_decoded::<BACK>(at, decode_entry(word), s)
}
