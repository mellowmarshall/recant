//! The lifted embedding's phases (`crate::profile`, u): where the copy of
//! the embedding is ([`copy_of`]), and the R-MIR class of a step, which is
//! uncompute under an inverted call or past that copy (`rmir_class`).

use crate::profile::Class;
use recant_ast::ast::Spelled;
use recant_mir::interp::{Ran, Seen};
use recant_mir::invert::Oriented;
use recant_mir::ir::{Dir, FlagOp, Instr, Link, Module, Region, Value};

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
        let Some(mut cur) = b.head.values().get(out).copied() else {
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
                Instr::Call { results, .. } => results.get(out).copied().unwrap_or(cur),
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

/// The R-MIR name and class of a step; `after` is past a lifted copy.
pub(crate) fn rmir_class(s: &Seen<'_>, after: bool) -> (&'static str, Class) {
    let data = match s.uncalled || after {
        true => Class::Uncompute,
        false => Class::Forward,
    };
    match s.ran {
        Ran::Instr(Oriented::Update { op, .. }) => (op.spelling(), data),
        Ran::Instr(Oriented::Swap { .. }) => ("swap", data),
        Ran::Instr(Oriented::Mem { op, .. }) => (op.spelling(), Class::Memory),
        Ran::Instr(Oriented::Flag { op, .. }) => {
            let class = match op {
                FlagOp::Burn | FlagOp::Unburn => Class::Burn,
                FlagOp::InExch
                | FlagOp::InEnd
                | FlagOp::OutCommit
                | FlagOp::UnInExch
                | FlagOp::UnInEnd
                | FlagOp::UnOutCommit => Class::Io,
                FlagOp::Park { .. } | FlagOp::Wake { .. } => Class::Park,
            };
            (recant_mir::print::flag_op(op), class)
        }
        Ran::Instr(Oriented::Call {
            dir: Dir::Forward, ..
        }) => ("call", Class::Control),
        Ran::Instr(Oriented::Call { .. }) => ("uncall", Class::Control),
        Ran::End(Link::Ends(_)) => ("end", Class::Control),
        Ran::End(Link::Jump(..)) => ("jump", Class::Control),
        Ran::End(Link::Fork(f)) if f.region == Region::If => ("if", Class::Control),
        Ran::End(Link::Fork(_)) => ("loop", Class::Control),
    }
}
