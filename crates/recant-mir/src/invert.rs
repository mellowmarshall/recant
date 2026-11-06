//! Inversion at the R-MIR level (core.bend `inv`, rule R-INV). It is local:
//! an instruction's inverse swaps the values it defines and consumes (and
//! inverts the operator or the call direction), a block's inverse swaps its
//! head and tail and runs the inverted instructions in reverse order. The
//! backward interpreter runs these same inverses ([`oriented`],
//! [`instr`]), so the inverse program and the backward run have one
//! definition.

use crate::ir::{Block, Dir, Instr, Link, Module, Proc, UpdateOp};
use std::sync::Arc;

/// The operator that undoes `op` (core.bend `op_inv`).
pub fn op(op: UpdateOp) -> UpdateOp {
    match op {
        UpdateOp::Add => UpdateOp::Sub,
        UpdateOp::Sub => UpdateOp::Add,
        UpdateOp::Xor => UpdateOp::Xor,
        UpdateOp::Rotl => UpdateOp::Rotr,
        UpdateOp::Rotr => UpdateOp::Rotl,
    }
}

/// The inverse of an instruction.
pub fn instr(i: &Instr) -> Instr {
    match i {
        Instr::Update { op: o, dst, src, e } => Instr::Update {
            op: op(*o),
            dst: *src,
            src: *dst,
            e: e.clone(),
        },
        Instr::Swap { dst, src } => Instr::Swap {
            dst: *src,
            src: *dst,
        },
        Instr::Call {
            dir,
            proc,
            args,
            results,
        } => Instr::Call {
            dir: dir.flip(),
            proc: *proc,
            args: results.clone(),
            results: args.clone(),
        },
    }
}

/// A block's head and tail as a run in direction `dir` meets them: forward,
/// the head then the tail; backward, the tail is the head.
pub fn oriented(b: &Block, dir: Dir) -> (&Link, &Link) {
    match dir {
        Dir::Forward => (&b.head, &b.tail),
        Dir::Backward => (&b.tail, &b.head),
    }
}

/// The inverse of a block.
pub fn block(b: &Block) -> Block {
    let (head, tail) = oriented(b, Dir::Backward);
    Block {
        head: head.clone(),
        body: b.body.iter().rev().map(instr).collect(),
        tail: tail.clone(),
    }
}

/// The inverse of a procedure: every block inverted, in reverse layout
/// order (so a lowered procedure's inverse starts with its `begin` block).
pub fn proc(p: &Proc) -> Proc {
    Proc {
        name: p.name.clone(),
        blocks: p.blocks.iter().rev().map(|b| Arc::new(block(b))).collect(),
    }
}

/// The inverse program: `main` inverted, the same procedure table (as
/// core.bend's `inv(c)` runs with the same `ps`: an inverted `call p`
/// becomes `uncall p`, which runs `p` backward).
pub fn module(m: &Module) -> Module {
    Module {
        vars: m.vars.clone(),
        procs: m.procs.clone(),
        main: proc(&m.main),
    }
}
