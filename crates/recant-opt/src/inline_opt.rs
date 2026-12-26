//! One pass over calls to original single-block leaves. A caller that
//! becomes a leaf during the pass cannot trigger another expansion.

use crate::park_safe::checked_rewrite;
use crate::pebble::rewrite::{subst_instr, subst_link};
use crate::{emit, pass};
use recant_mir::invert;
use recant_mir::ir::{Block, Dir, FlagOp, Instr, Link, Module, Proc, Value, Values};
use std::collections::HashMap;
use std::sync::Arc;

/// Maximum number of instructions in a leaf.
pub const MAX_INLINE_BODY_LEN: usize = 16;
/// Module-wide copy budget. Even an empty call costs one unit.
pub const MAX_INLINE_EXPANSION_INSTRS: usize = 256;

/// Check one call-free stretch without storing a full register map for
/// every call. Only definitions in that stretch can change a slot name.
fn in_place(start: &Values, body: &[Instr], end: &Values) -> bool {
    if body.is_empty() {
        return start == end;
    }
    let mut origins = HashMap::new();
    let mut follow = |src, dst| {
        let slot = origins.remove(&src).unwrap_or(src);
        origins.insert(dst, slot);
    };
    for i in body {
        match *i {
            Instr::Update { src, dst, .. }
            | Instr::Mem { src, dst, .. }
            | Instr::Flag { src, dst, .. } => follow(src, dst),
            Instr::Swap { src, dst } => {
                follow(src.0, dst.0);
                follow(src.1, dst.1);
            }
            Instr::Call { .. } => return false,
        }
    }
    start
        .iter()
        .eq(end.iter().map(|v| origins.get(&v).copied().unwrap_or(v)))
}

fn leaf(p: &Proc) -> Option<&Block> {
    let [b] = p.blocks.as_slice() else {
        return None;
    };
    if b.body.len() > MAX_INLINE_BODY_LEN
        || !matches!((&b.head, &b.tail), (Link::Ends(_), Link::Ends(_)))
        || b.body.iter().any(|i| match i {
            Instr::Call { .. } => true,
            Instr::Flag { op, .. } => op.is_io() || matches!(op, FlagOp::Burn | FlagOp::Unburn),
            _ => false,
        })
    {
        return None;
    }
    in_place(b.head.values(), &b.body, b.tail.values()).then_some(b)
}

/// Construct a single simultaneous substitution. Caller and callee value
/// numbers may coincide, so never chase a replacement through this map.
fn expand(b: &Block, dir: Dir, args: &Values, top: &mut u32) -> Option<Block> {
    let mut copy = match dir {
        Dir::Forward => b.clone(),
        Dir::Backward => invert::block(b),
    };
    let mut map: HashMap<_, _> = copy.head.values().iter().zip(args).collect();
    let mut next = *top;
    let mut fresh = |dst: &mut Value| {
        next = next.checked_add(1)?;
        map.insert(*dst, Value(next));
        *dst = Value(next);
        Some(())
    };
    for i in &mut copy.body {
        match i {
            Instr::Update { dst, .. } | Instr::Mem { dst, .. } | Instr::Flag { dst, .. } => {
                fresh(dst)?;
            }
            Instr::Swap { dst, .. } => {
                fresh(&mut dst.0)?;
                fresh(&mut dst.1)?;
            }
            Instr::Call { .. } => return None,
        }
    }
    *top = next;
    emit::rename_rest(&mut copy, 0, &map);
    Some(copy)
}

fn rewrite(
    block: &mut Arc<Block>,
    leaves: &[Option<&Block>],
    remaining: &mut usize,
    top: &mut u32,
) -> usize {
    if *remaining == 0 || !block.body.iter().any(|i| matches!(i, Instr::Call { .. })) {
        return 0;
    }
    let mut count = 0;
    let mut body = Vec::with_capacity(block.body.len());
    let mut rename = HashMap::new();
    let mut start = block.head.values();
    let mut from = 0;
    for (at, original) in block.body.iter().enumerate() {
        let mut i = original.clone();
        if !rename.is_empty() {
            subst_instr(&mut i, &rename);
        }
        let Instr::Call {
            args: original_args,
            results,
            ..
        } = original
        else {
            body.push(i);
            continue;
        };
        rename.clear();
        if *remaining == 0 || !in_place(start, &block.body[from..at], original_args) {
            body.push(i);
            body.extend_from_slice(&block.body[at + 1..]);
            break;
        }
        start = results;
        from = at + 1;
        if let Instr::Call {
            dir, proc, args, ..
        } = &i
            && let Some(b) = leaves[*proc]
            && b.body.len().max(1) <= *remaining
            && let Some(copy) = expand(b, *dir, args, top)
        {
            *remaining -= b.body.len().max(1);
            rename.extend(results.iter().zip(copy.tail.values()));
            body.extend(copy.body);
            count += 1;
        } else {
            body.push(i);
        }
    }
    if count != 0 {
        let out = Arc::make_mut(block);
        out.body = body;
        subst_link(&mut out.tail, &rename);
    }
    count
}

/// Inline reversible in-place leaves and return the number of expanded
/// sites. Keep the original call for noncanonical store orders so a trap
/// inside the leaf still exposes the same named slots. Memory and flag
/// operations are copied in order and remain barriers to cancellation.
pub fn inline_leaves(m: &Module) -> (Module, usize) {
    checked_rewrite(m, |out| {
        let leaves: Vec<_> = m.procs.iter().map(leaf).collect();
        let mut remaining = MAX_INLINE_EXPANSION_INSTRS;
        let mut count = 0;
        for p in out.procs.iter_mut().chain([&mut out.main]) {
            if remaining == 0 {
                break;
            }
            let mut top = pass::max_value(p);
            for block in &mut p.blocks {
                count += rewrite(block, &leaves, &mut remaining, &mut top);
            }
        }
        count
    })
}
