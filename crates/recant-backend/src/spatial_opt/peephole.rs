use crate::peephole_rules::{cancels_pair, has_static_trap, is_plain_reg_only};
use recant_emu::isa::{Instr, Reg, sext16};

fn identity(op: Instr) -> bool {
    match op {
        Instr::Addi { imm: 0, .. } | Instr::Xori { imm: 0, .. } => true,
        Instr::Rotl { sh, .. } | Instr::Rotr { sh, .. } => sh == Reg::ZERO,
        _ => false,
    }
}

fn fold(left: Instr, right: Instr) -> Option<Instr> {
    use Instr::*;
    match (left, right) {
        (Addi { d, imm: x }, Addi { d: r, imm: y }) if d == r => {
            let sum = sext16(x).wrapping_add(sext16(y));
            (sext16(sum as u16) == sum).then_some(Addi { d, imm: sum as u16 })
        }
        (Xori { d, imm: x }, Xori { d: r, imm: y }) if d == r => Some(Xori { d, imm: x ^ y }),
        (Rotl { d, sh: x }, Rotl { d: r, sh: y }) if d == r => Some(Rotl {
            d,
            sh: Reg::from_bits(x.bits() + y.bits()),
        }),
        _ => None,
    }
}

/// Reduce one straight-line suffix in place. The spatial emitter supplies
/// only live registers, BR=0 and paired zero guards. Pop observations and
/// commit boundaries start new suffixes. A non-register op is a barrier,
/// including EXCH and MXOR even when the generic rules could cancel them.
/// Each rewrite shortens the stack and rechecks the exposed pair, so the
/// prefix stays at a fixed point in linear time.
pub(crate) fn compact(code: &mut Vec<Instr>, start: usize) {
    let mut end = start;
    let mut floor = start;
    for i in start..code.len() {
        let mut op = code[i];
        if !is_plain_reg_only(op) || has_static_trap(op) {
            code[end] = op;
            end += 1;
            floor = end;
            continue;
        }
        while !identity(op) {
            if end > floor {
                let prev = code[end - 1];
                if cancels_pair(prev, op).is_some() {
                    end -= 1;
                    break;
                }
                if let Some(merged) = fold(prev, op) {
                    end -= 1;
                    op = merged;
                    continue;
                }
            }
            code[end] = op;
            end += 1;
            break;
        }
    }
    code.truncate(end);
}

#[cfg(test)]
mod tests {
    use super::*;
    use Instr::*;

    #[test]
    fn fixed_point_preserves_signed_immediates_and_registers() {
        let d = Reg::from_bits(1);
        let s = Reg::from_bits(2);
        let add = |imm| Addi { d, imm };
        let xor = |imm| Xori { d, imm };
        let rot = |bits| Rotl {
            d,
            sh: Reg::from_bits(bits),
        };
        let pair = Xor { d, s };
        let mut code = vec![
            add(3),
            add(0),
            add(7),
            pair,
            Swap { a: d, b: s },
            xor(1),
            xor(0),
            xor(3),
            xor(2),
            Swap { a: s, b: d },
            pair,
            add(0xfffe),
            xor(0x55aa),
            xor(0xf0ff),
            rot(0),
            rot(31),
            rot(4),
            Rotr { d, sh: Reg::ZERO },
            Addi { d: s, imm: 1 },
            add(0x7fff),
            add(1),
        ];
        compact(&mut code, 0);
        assert_eq!(
            code,
            [
                add(8),
                xor(0xa555),
                rot(3),
                Addi { d: s, imm: 1 },
                add(0x7fff),
                add(1)
            ]
        );
        let stable = code.clone();
        compact(&mut code, 0);
        assert_eq!(code, stable);
        let mut exposed = vec![add(0x7fff), add(1), add(0xfffe)];
        compact(&mut exposed, 0);
        assert_eq!(exposed, [add(0x7ffe)]);
        let mut negative = vec![add(0x8000), add(0xffff)];
        compact(&mut negative, 0);
        assert_eq!(negative, [add(0x8000), add(0xffff)]);
    }

    #[test]
    fn retains_observations_memory_guards_control_and_static_traps() {
        let d = Reg::from_bits(1);
        let a = Reg::from_bits(3);
        let x = Xori { d, imm: 9 };
        let mut separate = vec![x, x];
        compact(&mut separate, 1);
        assert_eq!(separate, [x, x]);
        for barrier in [
            Mxor { d, a },
            Exch { d, a },
            Parkz { d },
            Wakez { d },
            Bnz { s: a, off: 2 },
            Cbnz { s: a, off: 2 },
            Out { s: d },
            Halt,
            Xor { d, s: d },
            Swap { a, b: a },
            Addi {
                d: Reg::ZERO,
                imm: 0,
            },
        ] {
            let mut code = vec![x, barrier, barrier, x];
            compact(&mut code, 0);
            assert_eq!(code, [x, barrier, barrier, x]);
        }
    }
}
