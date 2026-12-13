use super::flows::{CHUNK, FlowInst, flow};
use super::{Rule, rule};
use crate::op::Op;
use recant_emu::isa::Reg;
use recant_mir::ir::FlagOp;

const REG_NAMES: [&str; 32] = [
    "r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7", "r8", "r9", "r10", "r11", "r12", "r13", "r14",
    "r15", "r16", "r17", "r18", "r19", "r20", "r21", "r22", "r23", "r24", "r25", "r26", "r27",
    "r28", "r29", "r30", "r31",
];

#[inline]
pub(crate) fn push_reg(out: &mut String, reg: Reg) {
    out.push_str(REG_NAMES[reg.index()]);
}

#[inline]
pub(crate) fn push_u32(out: &mut String, mut n: u32) {
    let mut buf = [0u8; 10];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    if let Ok(s) = std::str::from_utf8(&buf[i..]) {
        out.push_str(s);
    }
}

#[inline]
pub(crate) fn push_i32(out: &mut String, n: i32) {
    if n < 0 {
        out.push('-');
    }
    push_u32(out, n.unsigned_abs());
}

pub(crate) fn write_rule_text(r: &Rule, regs: &[Reg], k: u32, out: &mut String) -> bool {
    if r.roles.len() != regs.len() {
        return false;
    }
    let pow2_shift = match r.meaning {
        super::Meaning::GuardedPow2(_) => {
            if !super::is_pow2_msize(k) {
                return false;
            }
            Some(k.trailing_zeros())
        }
        _ => None,
    };
    let put = |out: &mut String, name: &str| {
        if name == "k" {
            if let Some(sh) = pow2_shift {
                push_u32(out, sh);
            } else if r.signed() {
                push_i32(out, k as i32);
            } else {
                push_u32(out, k);
            }
            true
        } else if let Some((_, reg)) = r.roles.iter().zip(regs).find(|(role, _)| **role == name) {
            push_reg(out, *reg);
            true
        } else {
            false
        }
    };
    for chunk in r.code {
        for line in chunk.split('\n') {
            out.push_str("    ");
            let mut rest = line;
            while let Some(i) = rest.as_bytes().iter().position(|&b| b == b'{') {
                out.push_str(&rest[..i]);
                rest = &rest[i..];
                let bytes = &rest.as_bytes()[1..];
                let filled = bytes
                    .iter()
                    .position(|&b| b == b'{' || b == b'}')
                    .filter(|&j| bytes[j] == b'}')
                    .filter(|&j| put(out, &rest[1..1 + j]));
                match filled {
                    Some(j) => rest = &rest[j + 2..],
                    None => {
                        out.push('{');
                        rest = &rest[1..];
                    }
                }
            }
            out.push_str(rest);
            out.push('\n');
        }
    }
    true
}

pub(crate) fn write_op_asm(op: Op, out: &mut String) {
    let one = |out: &mut String, mnem: &str, d: Reg| {
        out.push_str(mnem);
        push_reg(out, d);
        out.push('\n');
    };
    let two = |out: &mut String, mnem: &str, d: Reg, a: Reg| {
        out.push_str(mnem);
        push_reg(out, d);
        out.push_str(", ");
        push_reg(out, a);
        out.push('\n');
    };
    let three = |out: &mut String, mnem: &str, d: Reg, a: Reg, b: Reg| {
        out.push_str(mnem);
        push_reg(out, d);
        out.push_str(", ");
        push_reg(out, a);
        out.push_str(", ");
        push_reg(out, b);
        out.push('\n');
    };
    let mem = |out: &mut String, mnem: &str, d: Reg, a: Reg| {
        out.push_str(mnem);
        push_reg(out, d);
        out.push_str(", [");
        push_reg(out, a);
        out.push_str("]\n");
    };
    match op {
        Op::Add(d, a) => two(out, "    ADD ", d, a),
        Op::Sub(d, a) => two(out, "    SUB ", d, a),
        Op::Xor(d, a) => two(out, "    XOR ", d, a),
        Op::Swap(d, a) => two(out, "    SWAP ", d, a),
        Op::Exch(d, a) => mem(out, "    EXCH ", d, a),
        Op::Mxor(d, a) => mem(out, "    MXOR ", d, a),
        Op::Neg(d) => one(out, "    NEG ", d),
        Op::Addi(d, k) => {
            out.push_str("    ADDI ");
            push_reg(out, d);
            out.push_str(", ");
            push_i32(out, i32::from(k));
            out.push('\n');
        }
        Op::Xori(d, k) => {
            out.push_str("    XORI ");
            push_reg(out, d);
            out.push_str(", ");
            push_u32(out, u32::from(k));
            out.push('\n');
        }
        Op::XorHi(d, k) => {
            out.push_str("    ROTL ");
            push_reg(out, d);
            out.push_str(", 16\n    XORI ");
            push_reg(out, d);
            out.push_str(", ");
            push_u32(out, u32::from(k));
            out.push_str("\n    ROTR ");
            push_reg(out, d);
            out.push_str(", 16\n");
        }
        Op::Andx(d, a, b) => three(out, "    ANDX ", d, a, b),
        Op::Orx(d, a, b) => three(out, "    ORX ", d, a, b),
        Op::Mac(d, a, b) => three(out, "    MAC ", d, a, b),
        Op::Sltux(d, a, b) => three(out, "    SLTUX ", d, a, b),
        Op::Cswap(a, b, p) => three(out, "    CSWAP ", p, a, b),
        Op::Shift { d, a, left, sh } => {
            out.push_str(if left { "    SLLX " } else { "    SRLX " });
            push_reg(out, d);
            out.push_str(", ");
            push_reg(out, a);
            out.push_str(", ");
            push_u32(out, sh);
            out.push('\n');
        }
        Op::Rot { d, left, sh } => {
            out.push_str(if left { "    ROTL " } else { "    ROTR " });
            push_reg(out, d);
            out.push_str(", ");
            push_u32(out, sh);
            out.push('\n');
        }
        Op::Not(d, a, w) => {
            out.push_str("    XORI ");
            push_reg(out, w);
            out.push_str(", 1\n");
            three(out, "    SLTUX ", d, a, w);
            out.push_str("    XORI ");
            push_reg(out, w);
            out.push_str(", 1\n");
        }
        Op::AssertZero(a) => {
            out.push_str("    BNZ ");
            push_reg(out, a);
            out.push_str(", 2\n    BRA 1\n    CBRA 1\n");
        }
        Op::Flag(fop, d, w) => match fop {
            FlagOp::Park { z: false } => one(out, "    PARK ", d),
            FlagOp::Park { z: true } => one(out, "    PARKZ ", d),
            FlagOp::Wake { z: false } => one(out, "    WAKE ", d),
            FlagOp::Wake { z: true } => one(out, "    WAKEZ ", d),
            FlagOp::Burn => {
                one(out, "    BURN ", d);
                one(out, "    BURN ", w);
            }
            FlagOp::InExch => one(out, "    IN_EXCH ", d),
            FlagOp::OutCommit => one(out, "    OUT_COMMIT ", d),
            FlagOp::Unburn
            | FlagOp::InEnd
            | FlagOp::UnInExch
            | FlagOp::UnInEnd
            | FlagOp::UnOutCommit => {
                let ok = op.inst().write_text(out);
                assert!(ok, "every operation is an instance of a rule of the table");
            }
        },
        Op::Guarded {
            op: mop,
            d,
            a,
            t,
            m,
            k,
        } => {
            let k = u32::from(k);
            let name = super::guarded_rule_name(mop, k);
            let ok = rule(name).is_some_and(|r| write_rule_text(r, &[d, a, t, m], k, out));
            assert!(ok, "every operation is an instance of a rule of the table");
        }
        Op::RotV { d, a, c, left } => {
            let name = if left { "rotlv" } else { "rotrv" };
            let ok = rule(name).is_some_and(|r| write_rule_text(r, &[d, a, c], 0, out));
            assert!(ok, "every operation is an instance of a rule of the table");
        }
    }
}

pub(crate) fn count_flow_piece(
    inst: &mut FlowInst,
    i: usize,
    base: u32,
    labels_out: &mut Vec<(String, u32)>,
    consume_labels: bool,
) -> Option<u32> {
    let f = flow(&inst.flow)?;
    if f.roles.len() != inst.regs.len() || f.labels.len() != inst.labels.len() {
        return None;
    }
    let lines = *f.pieces.get(i)?;
    let mut count = 0u32;
    for &line in lines {
        if line.starts_with("{k}* ") {
            if !inst.k.is_multiple_of(CHUNK) {
                return None;
            }
            count += inst.k / CHUNK;
        } else {
            if let Some((d, _)) = line.split_once(": ") {
                let role = d.strip_prefix('{')?.strip_suffix('}')?;
                let at = f.labels.iter().position(|&r| r == role)?;
                let name = if consume_labels {
                    std::mem::take(&mut inst.labels[at])
                } else {
                    inst.labels[at].clone()
                };
                labels_out.push((name, base + count));
            }
            count += 1;
        }
    }
    Some(count)
}

pub(crate) fn write_flow_piece(
    inst: &FlowInst,
    i: usize,
    out: &mut String,
    base: u32,
    mut labels_out: Option<&mut Vec<(String, u32)>>,
) -> Option<u32> {
    let f = flow(&inst.flow)?;
    if f.roles.len() != inst.regs.len() || f.labels.len() != inst.labels.len() {
        return None;
    }
    let lines = *f.pieces.get(i)?;
    let mut count = 0u32;
    for &raw in lines {
        let (reps, line) = match raw.strip_prefix("{k}* ") {
            Some(ins) => {
                if !inst.k.is_multiple_of(CHUNK) {
                    return None;
                }
                (inst.k / CHUNK, ins)
            }
            None => (1, raw),
        };
        for _ in 0..reps {
            let ins = match line.split_once(": ") {
                Some((d, ins)) => {
                    let role = d.strip_prefix('{')?.strip_suffix('}')?;
                    let at = f.labels.iter().position(|&r| r == role)?;
                    let name = &inst.labels[at];
                    if let Some(lo) = labels_out.as_deref_mut() {
                        lo.push((name.clone(), base + count));
                    }
                    out.push_str(name);
                    out.push_str(": ");
                    ins
                }
                None => {
                    out.push_str("    ");
                    line
                }
            };
            let mut rest = ins;
            while let Some(pos) = rest.as_bytes().iter().position(|&b| b == b'{') {
                out.push_str(&rest[..pos]);
                rest = &rest[pos + 1..];
                let Some(end) = rest.as_bytes().iter().position(|&b| b == b'}') else {
                    out.push('{');
                    break;
                };
                let tok = &rest[..end];
                if tok == "k" {
                    push_u32(out, inst.k);
                } else if tok == "chunk" {
                    push_u32(out, CHUNK);
                } else if let Some(ri) = f.roles.iter().position(|&r| r == tok) {
                    push_reg(out, inst.regs[ri]);
                } else if let Some(li) = f.labels.iter().position(|&r| r == tok) {
                    out.push_str(&inst.labels[li]);
                } else {
                    out.push('{');
                    out.push_str(tok);
                    out.push('}');
                }
                rest = &rest[end + 1..];
            }
            out.push_str(rest);
            out.push('\n');
            count += 1;
        }
    }
    Some(count)
}
