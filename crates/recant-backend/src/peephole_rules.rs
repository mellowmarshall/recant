//! Instruction-level reversible cancellation predicates and constant
//! propagation for [`crate::peephole`].

use crate::peephole::CancelKind;
use recant_emu::isa::{Instr, Reg, sext16, zext16};

/// Check whether `a` followed by `b` is a provably self-canceling reversible
/// pair (assuming neither traps and no intervening hazard separates them).
pub fn cancels_pair(a: Instr, b: Instr) -> Option<CancelKind> {
    match (a, b) {
        (Instr::Exch { d: d1, a: a1 }, Instr::Exch { d: d2, a: a2 }) if d1 == d2 && a1 == a2 => {
            Some(CancelKind::Exch)
        }
        (Instr::Mxor { d: d1, a: a1 }, Instr::Mxor { d: d2, a: a2 }) if d1 == d2 && a1 == a2 => {
            Some(CancelKind::Mxor)
        }
        (Instr::Xor { d: d1, s: s1 }, Instr::Xor { d: d2, s: s2 }) if d1 == d2 && s1 == s2 => {
            Some(CancelKind::Xor)
        }
        (Instr::Xori { d: d1, imm: k1 }, Instr::Xori { d: d2, imm: k2 })
            if d1 == d2 && k1 == k2 =>
        {
            Some(CancelKind::Xori)
        }
        (Instr::Add { d: d1, s: s1 }, Instr::Sub { d: d2, s: s2 })
        | (Instr::Sub { d: d1, s: s1 }, Instr::Add { d: d2, s: s2 })
            if d1 == d2 && s1 == s2 =>
        {
            Some(CancelKind::AddSub)
        }
        (Instr::Addi { d: d1, imm: k1 }, Instr::Addi { d: d2, imm: k2 })
            if d1 == d2 && sext16(k1).wrapping_add(sext16(k2)) == 0 =>
        {
            Some(CancelKind::Addi)
        }
        (Instr::Neg { d: d1 }, Instr::Neg { d: d2 }) if d1 == d2 => Some(CancelKind::Neg),
        (Instr::Rotl { d: d1, sh: s1 }, Instr::Rotr { d: d2, sh: s2 })
        | (Instr::Rotr { d: d1, sh: s1 }, Instr::Rotl { d: d2, sh: s2 })
            if d1 == d2 && s1 == s2 =>
        {
            Some(CancelKind::Rotate)
        }
        (Instr::Rotl { d: d1, sh: s1 }, Instr::Rotl { d: d2, sh: s2 })
        | (Instr::Rotr { d: d1, sh: s1 }, Instr::Rotr { d: d2, sh: s2 })
            if d1 == d2 && (s1.bits() + s2.bits()).is_multiple_of(32) =>
        {
            Some(CancelKind::Rotate)
        }
        (Instr::Swap { a: a1, b: b1 }, Instr::Swap { a: a2, b: b2 })
            if (a1 == a2 && b1 == b2) || (a1 == b2 && b1 == a2) =>
        {
            Some(CancelKind::Swap)
        }
        (
            Instr::Cswap {
                c: c1,
                a: a1,
                b: b1,
            },
            Instr::Cswap {
                c: c2,
                a: a2,
                b: b2,
            },
        ) if c1 == c2 && ((a1 == a2 && b1 == b2) || (a1 == b2 && b1 == a2)) => {
            Some(CancelKind::Cswap)
        }
        (
            Instr::Andx {
                d: d1,
                a: a1,
                b: b1,
            },
            Instr::Andx {
                d: d2,
                a: a2,
                b: b2,
            },
        )
        | (
            Instr::Orx {
                d: d1,
                a: a1,
                b: b1,
            },
            Instr::Orx {
                d: d2,
                a: a2,
                b: b2,
            },
        ) if d1 == d2 && ((a1 == a2 && b1 == b2) || (a1 == b2 && b1 == a2)) => {
            Some(CancelKind::Bitwise)
        }
        (
            Instr::Sllx {
                d: d1,
                a: a1,
                sh: s1,
            },
            Instr::Sllx {
                d: d2,
                a: a2,
                sh: s2,
            },
        )
        | (
            Instr::Srlx {
                d: d1,
                a: a1,
                sh: s1,
            },
            Instr::Srlx {
                d: d2,
                a: a2,
                sh: s2,
            },
        ) if d1 == d2 && a1 == a2 && s1 == s2 => Some(CancelKind::Shift),
        (
            Instr::Sltux {
                d: d1,
                a: a1,
                b: b1,
            },
            Instr::Sltux {
                d: d2,
                a: a2,
                b: b2,
            },
        ) if d1 == d2 && a1 == a2 && b1 == b2 => Some(CancelKind::Compare),
        _ => None,
    }
}

pub(crate) fn has_static_trap(instr: Instr) -> bool {
    match instr {
        Instr::Add { d, s } | Instr::Sub { d, s } | Instr::Xor { d, s } => d == Reg::ZERO || d == s,
        Instr::Neg { d }
        | Instr::Addi { d, .. }
        | Instr::Xori { d, .. }
        | Instr::Rotl { d, .. }
        | Instr::Rotr { d, .. }
        | Instr::Swapbr { d }
        | Instr::Park { d }
        | Instr::Wake { d }
        | Instr::Parkz { d }
        | Instr::Wakez { d }
        | Instr::Burn { d }
        | Instr::In { d } => d == Reg::ZERO,
        Instr::Andx { d, a, b }
        | Instr::Orx { d, a, b }
        | Instr::Mac { d, a, b }
        | Instr::Sltux { d, a, b } => d == Reg::ZERO || d == a || d == b,
        Instr::Sllx { d, a, .. }
        | Instr::Srlx { d, a, .. }
        | Instr::Exch { d, a }
        | Instr::Mxor { d, a } => d == Reg::ZERO || d == a,
        Instr::Swap { a, b } => a == Reg::ZERO || b == Reg::ZERO || a == b,
        Instr::Cswap { c, a, b } => a == Reg::ZERO || b == Reg::ZERO || a == b || c == a || c == b,
        Instr::Halt
        | Instr::Illegal
        | Instr::Bnz { .. }
        | Instr::Cbnz { .. }
        | Instr::Bgtz { .. }
        | Instr::Cbgtz { .. }
        | Instr::Bra { .. }
        | Instr::Cbra { .. }
        | Instr::Out { .. } => false,
    }
}

pub(crate) fn instr_regs_mask(instr: Instr) -> u32 {
    let mut mask = 0u32;
    for r in instr.operands() {
        mask |= 1u32 << r.index();
    }
    mask
}

pub(crate) fn regs_exist(instr: Instr, max_reg_count: usize) -> bool {
    instr.operands().iter().all(|r| r.index() < max_reg_count)
}

pub(crate) fn is_plain_reg_only(instr: Instr) -> bool {
    matches!(
        instr,
        Instr::Add { .. }
            | Instr::Sub { .. }
            | Instr::Xor { .. }
            | Instr::Neg { .. }
            | Instr::Addi { .. }
            | Instr::Xori { .. }
            | Instr::Andx { .. }
            | Instr::Orx { .. }
            | Instr::Mac { .. }
            | Instr::Sllx { .. }
            | Instr::Srlx { .. }
            | Instr::Rotl { .. }
            | Instr::Rotr { .. }
            | Instr::Sltux { .. }
            | Instr::Swap { .. }
            | Instr::Cswap { .. }
    )
}

pub(crate) fn is_cancelable_kind(instr: Instr) -> bool {
    matches!(
        instr,
        Instr::Add { .. }
            | Instr::Sub { .. }
            | Instr::Xor { .. }
            | Instr::Neg { .. }
            | Instr::Addi { .. }
            | Instr::Xori { .. }
            | Instr::Andx { .. }
            | Instr::Orx { .. }
            | Instr::Sllx { .. }
            | Instr::Srlx { .. }
            | Instr::Rotl { .. }
            | Instr::Rotr { .. }
            | Instr::Sltux { .. }
            | Instr::Swap { .. }
            | Instr::Cswap { .. }
            | Instr::Exch { .. }
            | Instr::Mxor { .. }
    )
}

pub(crate) fn update_known_const(known: &mut [Option<u32>; 32], instr: Instr) {
    known[0] = Some(0);
    let get = |k: &[Option<u32>; 32], r: Reg| {
        if r == Reg::ZERO {
            Some(0)
        } else {
            k[r.index()]
        }
    };
    match instr {
        Instr::Xori { d, imm } if d != Reg::ZERO => {
            known[d.index()] = known[d.index()].map(|v| v ^ zext16(imm));
        }
        Instr::Addi { d, imm } if d != Reg::ZERO => {
            known[d.index()] = known[d.index()].map(|v| v.wrapping_add(sext16(imm)));
        }
        Instr::Neg { d } if d != Reg::ZERO => {
            known[d.index()] = known[d.index()].map(|v| 0u32.wrapping_sub(v));
        }
        Instr::Rotl { d, sh } if d != Reg::ZERO => {
            known[d.index()] = known[d.index()].map(|v| v.rotate_left(sh.bits()));
        }
        Instr::Rotr { d, sh } if d != Reg::ZERO => {
            known[d.index()] = known[d.index()].map(|v| v.rotate_right(sh.bits()));
        }
        Instr::Burn { d } if d != Reg::ZERO => {
            known[d.index()] = Some(0);
        }
        Instr::Add { d, s } if d != Reg::ZERO => {
            known[d.index()] = get(known, d)
                .zip(get(known, s))
                .map(|(x, y)| x.wrapping_add(y));
        }
        Instr::Sub { d, s } if d != Reg::ZERO => {
            known[d.index()] = get(known, d)
                .zip(get(known, s))
                .map(|(x, y)| x.wrapping_sub(y));
        }
        Instr::Xor { d, s } if d != Reg::ZERO => {
            known[d.index()] = get(known, d).zip(get(known, s)).map(|(x, y)| x ^ y);
        }
        Instr::Swap { a, b } => {
            if a != Reg::ZERO && b != Reg::ZERO {
                known.swap(a.index(), b.index());
            }
        }
        Instr::Cswap { c, a, b } => match get(known, c) {
            Some(0) => {}
            Some(_) => {
                if a != Reg::ZERO && b != Reg::ZERO {
                    known.swap(a.index(), b.index());
                }
            }
            None => {
                if a != Reg::ZERO {
                    known[a.index()] = None;
                }
                if b != Reg::ZERO {
                    known[b.index()] = None;
                }
            }
        },
        Instr::Andx { d, a, b } if d != Reg::ZERO => {
            known[d.index()] = get(known, d)
                .zip(get(known, a))
                .zip(get(known, b))
                .map(|((x, va), vb)| x ^ (va & vb));
        }
        Instr::Orx { d, a, b } if d != Reg::ZERO => {
            known[d.index()] = get(known, d)
                .zip(get(known, a))
                .zip(get(known, b))
                .map(|((x, va), vb)| x ^ (va | vb));
        }
        Instr::Mac { d, a, b } if d != Reg::ZERO => {
            known[d.index()] = get(known, d)
                .zip(get(known, a))
                .zip(get(known, b))
                .map(|((x, va), vb)| x.wrapping_add(va.wrapping_mul(vb)));
        }
        Instr::Sllx { d, a, sh } if d != Reg::ZERO => {
            known[d.index()] = get(known, d)
                .zip(get(known, a))
                .map(|(x, va)| x ^ (va << sh.bits()));
        }
        Instr::Srlx { d, a, sh } if d != Reg::ZERO => {
            known[d.index()] = get(known, d)
                .zip(get(known, a))
                .map(|(x, va)| x ^ (va >> sh.bits()));
        }
        Instr::Sltux { d, a, b } if d != Reg::ZERO => {
            known[d.index()] = get(known, d)
                .zip(get(known, a))
                .zip(get(known, b))
                .map(|((x, va), vb)| x ^ u32::from(va < vb));
        }
        Instr::Exch { d, .. } | Instr::Mxor { d, .. } | Instr::In { d } | Instr::Swapbr { d }
            if d != Reg::ZERO =>
        {
            known[d.index()] = None;
        }
        _ => {}
    }
    known[0] = Some(0);
}
