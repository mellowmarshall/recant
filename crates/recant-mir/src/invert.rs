//! Inversion at the R-MIR level (core.bend `inv`, rule R-INV). It is local:
//! an instruction's inverse swaps the values it defines and consumes (and
//! inverts the operator or the call direction), a block's inverse swaps its
//! head and tail and runs the inverted instructions in reverse order. The
//! backward interpreter runs these same inverses ([`oriented`],
//! [`instr`]), so the inverse program and the backward run have one
//! definition.

use crate::ir::{
    Block, Dir, Expr, FlagOp, Instr, Link, MemOp, Module, Proc, UpdateOp, Value, Values,
};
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

/// The flag instruction that undoes `op` (core.bend `inv`: `park` and
/// `wake` undo each other in the same mode; the inverse of `burn` is
/// `unburn`, which stops with `SHorizon`, and the reverse).
pub fn flag(op: FlagOp) -> FlagOp {
    match op {
        FlagOp::Park { z } => FlagOp::Wake { z },
        FlagOp::Wake { z } => FlagOp::Park { z },
        FlagOp::Burn => FlagOp::Unburn,
        FlagOp::Unburn => FlagOp::Burn,
        FlagOp::InExch => FlagOp::UnInExch,
        FlagOp::InEnd => FlagOp::UnInEnd,
        FlagOp::OutCommit => FlagOp::UnOutCommit,
        FlagOp::UnInExch => FlagOp::InExch,
        FlagOp::UnInEnd => FlagOp::InEnd,
        FlagOp::UnOutCommit => FlagOp::OutCommit,
    }
}

/// An instruction as a run in one direction meets it, borrowed from the
/// instruction as written: forward the instruction, backward its inverse.
/// [`instr`] is the owned inverse, so the backward interpreter and the
/// inverse program share this one definition, and a backward step copies
/// no expression (#282).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Oriented<'a> {
    /// `dst := src op e` ([`Instr::Update`]).
    Update {
        /// The operator, as it runs.
        op: UpdateOp,
        /// The value it defines, as it runs.
        dst: Value,
        /// The value it consumes, as it runs.
        src: Value,
        /// The operand.
        e: &'a Expr,
    },
    /// `dst := swap(src)` ([`Instr::Swap`]).
    Swap {
        /// The values it defines, as it runs.
        dst: (Value, Value),
        /// The values it consumes, as it runs.
        src: (Value, Value),
    },
    /// `results := call proc(args)`, or `uncall` ([`Instr::Call`]).
    Call {
        /// `call` or `uncall`, as it runs.
        dir: Dir,
        /// The procedure's index in the table.
        proc: usize,
        /// The values it consumes, as it runs.
        args: &'a Values,
        /// The values it defines, as it runs.
        results: &'a Values,
    },
    /// `dst := src <=> m[addr]` or `^=` ([`Instr::Mem`]; its own inverse,
    /// with the values swapped).
    Mem {
        /// `EXCH` or `MXOR`.
        op: MemOp,
        /// The value it defines, as it runs.
        dst: Value,
        /// The value it consumes, as it runs.
        src: Value,
        /// The address.
        addr: &'a Expr,
    },
    /// `dst := park src` and the others ([`Instr::Flag`]).
    Flag {
        /// What it does, as it runs.
        op: FlagOp,
        /// The value it defines, as it runs.
        dst: Value,
        /// The value it consumes, as it runs.
        src: Value,
    },
}

impl<'a> Oriented<'a> {
    /// `i` as a run in direction `dir` meets it: backward, the values it
    /// defines and consumes swapped, the operator or the call direction
    /// inverted.
    pub fn of(i: &'a Instr, dir: Dir) -> Oriented<'a> {
        let back = dir == Dir::Backward;
        match i {
            Instr::Update { op: o, dst, src, e } => match back {
                false => Oriented::Update {
                    op: *o,
                    dst: *dst,
                    src: *src,
                    e,
                },
                true => Oriented::Update {
                    op: op(*o),
                    dst: *src,
                    src: *dst,
                    e,
                },
            },
            Instr::Swap { dst, src } => match back {
                false => Oriented::Swap {
                    dst: *dst,
                    src: *src,
                },
                true => Oriented::Swap {
                    dst: *src,
                    src: *dst,
                },
            },
            Instr::Call {
                dir: d,
                proc,
                args,
                results,
            } => match back {
                false => Oriented::Call {
                    dir: *d,
                    proc: *proc,
                    args,
                    results,
                },
                true => Oriented::Call {
                    dir: d.flip(),
                    proc: *proc,
                    args: results,
                    results: args,
                },
            },
            Instr::Mem { op, dst, src, addr } => match back {
                false => Oriented::Mem {
                    op: *op,
                    dst: *dst,
                    src: *src,
                    addr,
                },
                true => Oriented::Mem {
                    op: *op,
                    dst: *src,
                    src: *dst,
                    addr,
                },
            },
            Instr::Flag { op, dst, src } => match back {
                false => Oriented::Flag {
                    op: *op,
                    dst: *dst,
                    src: *src,
                },
                true => Oriented::Flag {
                    op: flag(*op),
                    dst: *src,
                    src: *dst,
                },
            },
        }
    }

    /// The instruction it is, owned.
    pub fn to_instr(self) -> Instr {
        match self {
            Oriented::Update { op, dst, src, e } => Instr::Update {
                op,
                dst,
                src,
                e: e.clone(),
            },
            Oriented::Swap { dst, src } => Instr::Swap { dst, src },
            Oriented::Call {
                dir,
                proc,
                args,
                results,
            } => Instr::Call {
                dir,
                proc,
                args: args.clone(),
                results: results.clone(),
            },
            Oriented::Mem { op, dst, src, addr } => Instr::Mem {
                op,
                dst,
                src,
                addr: addr.clone(),
            },
            Oriented::Flag { op, dst, src } => Instr::Flag { op, dst, src },
        }
    }
}

/// The inverse of an instruction.
pub fn instr(i: &Instr) -> Instr {
    Oriented::of(i, Dir::Backward).to_instr()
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
        borrowed: p.borrowed.clone(),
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
