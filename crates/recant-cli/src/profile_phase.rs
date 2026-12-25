//! The lifted embedding's phases (`crate::profile`, u): where the copy of
//! the embedding is ([`copy_of`]), and the R-MIR class of a step, which is
//! uncompute under an inverted call or past that copy (`rmir_class`).

use crate::profile::Class;
use recant_mir::interp::{Ran, Seen};
use recant_mir::invert::Oriented;
use recant_mir::ir::{Dir, FlagOp, Instr, Link, MemOp, Module, Region, UpdateOp, Value};

/// The lifted embedding's copy: the one copy statement (update, swap,
/// flag, or shadow `MXOR`, excluding wrapper `EXCH` store moves and calls)
/// of the output variable `out` in `main`, as its block, its statement and
/// the value it consumes. Each block's head passes one value per variable,
/// and an update passes its variable from the value it consumes to the one
/// it defines; a lifted program writes the output only in the copy, so any
/// other count is not a lifted embedding.
pub fn copy_of(m: &Module, out: usize) -> Result<(usize, usize, Value), String> {
    copy_of_nth(m, out, 1)
}

/// Like [`copy_of`], expecting exactly `expected` non-`Exch` copy writes to
/// `out` (1 for a dedicated output variable, `stored_count` for a `#685`
/// store-through scratch variable). For `expected == 1` returns that copy
/// statement; for store-through (`expected > 1`) returns the final `EXCH`
/// store move immediately after the last copy so both R-MIR and PISA-T switch
/// from forward to uncompute at the start of `inv(C)`.
pub(crate) fn copy_of_nth(
    m: &Module,
    out: usize,
    expected: usize,
) -> Result<(usize, usize, Value), String> {
    let mut found = Vec::new();
    for (k, b) in m.main.blocks.iter().enumerate() {
        let Some(mut cur) = b.head.values().get(out) else {
            continue;
        };
        for (j, i) in b.body.iter().enumerate() {
            if !consumes(Oriented::of(i, Dir::Forward), cur) {
                continue;
            }
            let next = match i {
                Instr::Update { dst, .. } | Instr::Mem { dst, .. } | Instr::Flag { dst, .. } => {
                    *dst
                }
                Instr::Swap { dst, src } => [dst.0, dst.1][usize::from(src.1 == cur)],
                Instr::Call { results, .. } => results.get(out).unwrap_or(cur),
            };
            if !matches!(
                i,
                Instr::Call { .. }
                    | Instr::Mem {
                        op: recant_mir::ir::MemOp::Exch,
                        ..
                    }
            ) {
                found.push((k, j, cur, next));
            }
            cur = next;
        }
    }
    debug_assert!(expected > 0);
    if found.len() == expected
        && let Some(&(k, j, cur, next)) = found.last()
    {
        if expected == 1 {
            return Ok((k, j, cur));
        }
        return match m.main.blocks[k].body.get(j + 1) {
            Some(Instr::Mem {
                op: recant_mir::ir::MemOp::Exch,
                src,
                ..
            }) if *src == next => Ok((k, j + 1, *src)),
            _ => Err(
                "the final store-through copy is not followed by its EXCH store move".to_string(),
            ),
        };
    }
    if expected == 1 {
        Err(format!(
            "{} statements write the output variable; a lifted program has one, the copy",
            found.len()
        ))
    } else {
        Err(format!(
            "{} statements write the store-through scratch variable; expected {expected}",
            found.len()
        ))
    }
}

/// Does `i` consume the value `v`?
pub(crate) fn consumes(i: Oriented<'_>, v: Value) -> bool {
    match i {
        Oriented::Update { src, .. } | Oriented::Mem { src, .. } | Oriented::Flag { src, .. } => {
            src == v
        }
        Oriented::Swap { src, .. } => src.0 == v || src.1 == v,
        Oriented::Call { args, .. } => args.contains(&v),
    }
}

pub(crate) const RMIR_OP_COUNT: usize = 25;

pub(crate) const RMIR_OPS: [&str; RMIR_OP_COUNT] = [
    "+=",
    "-=",
    "^=",
    "rotl=",
    "rotr=",
    "swap",
    "<=>",
    "park",
    "parkz",
    "wake",
    "wakez",
    "burn",
    "unburn",
    "in_exch",
    "in_end",
    "out_commit",
    "un_in_exch",
    "un_in_end",
    "un_out_commit",
    "call",
    "uncall",
    "end",
    "jump",
    "if",
    "loop",
];

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum RmirOp {
    Add,
    Sub,
    Xor,
    Rotl,
    Rotr,
    Swap,
    Exch,
    Park,
    Parkz,
    Wake,
    Wakez,
    Burn,
    Unburn,
    InExch,
    InEnd,
    OutCommit,
    UnInExch,
    UnInEnd,
    UnOutCommit,
    Call,
    Uncall,
    End,
    Jump,
    If,
    Loop,
}

/// The R-MIR name and class of a step; `after` is past a lifted copy.
pub(crate) fn rmir_class(s: &Seen<'_>, after: bool) -> (RmirOp, Class) {
    let data = match s.uncalled || after {
        true => Class::Uncompute,
        false => Class::Forward,
    };
    match s.ran {
        Ran::Instr(Oriented::Update { op, .. }) => {
            let id = match op {
                UpdateOp::Add => RmirOp::Add,
                UpdateOp::Sub => RmirOp::Sub,
                UpdateOp::Xor => RmirOp::Xor,
                UpdateOp::Rotl => RmirOp::Rotl,
                UpdateOp::Rotr => RmirOp::Rotr,
            };
            (id, data)
        }
        Ran::Instr(Oriented::Swap { .. }) => (RmirOp::Swap, data),
        Ran::Instr(Oriented::Mem { op, .. }) => {
            let id = match op {
                MemOp::Exch => RmirOp::Exch,
                MemOp::Xor => RmirOp::Xor,
            };
            (id, Class::Memory)
        }
        Ran::Instr(Oriented::Flag { op, .. }) => match op {
            FlagOp::Park { z: false } => (RmirOp::Park, Class::Park),
            FlagOp::Park { z: true } => (RmirOp::Parkz, Class::Park),
            FlagOp::Wake { z: false } => (RmirOp::Wake, Class::Park),
            FlagOp::Wake { z: true } => (RmirOp::Wakez, Class::Park),
            FlagOp::Burn => (RmirOp::Burn, Class::Burn),
            FlagOp::Unburn => (RmirOp::Unburn, Class::Burn),
            FlagOp::InExch => (RmirOp::InExch, Class::Io),
            FlagOp::InEnd => (RmirOp::InEnd, Class::Io),
            FlagOp::OutCommit => (RmirOp::OutCommit, Class::Io),
            FlagOp::UnInExch => (RmirOp::UnInExch, Class::Io),
            FlagOp::UnInEnd => (RmirOp::UnInEnd, Class::Io),
            FlagOp::UnOutCommit => (RmirOp::UnOutCommit, Class::Io),
        },
        Ran::Instr(Oriented::Call {
            dir: Dir::Forward, ..
        }) => (RmirOp::Call, Class::Control),
        Ran::Instr(Oriented::Call {
            dir: Dir::Backward, ..
        }) => (RmirOp::Uncall, Class::Control),
        Ran::End(Link::Ends(_)) => (RmirOp::End, Class::Control),
        Ran::End(Link::Jump(..)) => (RmirOp::Jump, Class::Control),
        Ran::End(Link::Fork(f)) => match f.region {
            Region::If => (RmirOp::If, Class::Control),
            Region::Loop => (RmirOp::Loop, Class::Control),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use recant_ast::ast::Spelled;

    #[test]
    fn rmir_ops_table_matches_canonical_spellings() {
        assert_eq!(RMIR_OPS[RmirOp::Add as usize], UpdateOp::Add.spelling());
        assert_eq!(RMIR_OPS[RmirOp::Sub as usize], UpdateOp::Sub.spelling());
        assert_eq!(RMIR_OPS[RmirOp::Xor as usize], UpdateOp::Xor.spelling());
        assert_eq!(RMIR_OPS[RmirOp::Xor as usize], MemOp::Xor.spelling());
        assert_eq!(RMIR_OPS[RmirOp::Rotl as usize], UpdateOp::Rotl.spelling());
        assert_eq!(RMIR_OPS[RmirOp::Rotr as usize], UpdateOp::Rotr.spelling());
        assert_eq!(RMIR_OPS[RmirOp::Swap as usize], "swap");
        assert_eq!(RMIR_OPS[RmirOp::Exch as usize], MemOp::Exch.spelling());
        for (op, flag) in [
            (RmirOp::Park, FlagOp::Park { z: false }),
            (RmirOp::Parkz, FlagOp::Park { z: true }),
            (RmirOp::Wake, FlagOp::Wake { z: false }),
            (RmirOp::Wakez, FlagOp::Wake { z: true }),
            (RmirOp::Burn, FlagOp::Burn),
            (RmirOp::Unburn, FlagOp::Unburn),
            (RmirOp::InExch, FlagOp::InExch),
            (RmirOp::InEnd, FlagOp::InEnd),
            (RmirOp::OutCommit, FlagOp::OutCommit),
            (RmirOp::UnInExch, FlagOp::UnInExch),
            (RmirOp::UnInEnd, FlagOp::UnInEnd),
            (RmirOp::UnOutCommit, FlagOp::UnOutCommit),
        ] {
            assert_eq!(RMIR_OPS[op as usize], recant_mir::print::flag_op(flag));
        }
        assert_eq!(RMIR_OPS[RmirOp::Call as usize], "call");
        assert_eq!(RMIR_OPS[RmirOp::Uncall as usize], "uncall");
        assert_eq!(RMIR_OPS[RmirOp::End as usize], "end");
        assert_eq!(RMIR_OPS[RmirOp::Jump as usize], "jump");
        assert_eq!(RMIR_OPS[RmirOp::If as usize], "if");
        assert_eq!(RMIR_OPS[RmirOp::Loop as usize], "loop");
    }
}
