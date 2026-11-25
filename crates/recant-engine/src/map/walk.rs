//! The walk over a checked module (S2, S3, S5, S6): `main` and every
//! procedure it reaches, each one straight-line block, selected into the
//! operations of one PE.
//!
//! A value keeps the register of the value it consumes: an update's
//! `dst` that of its `src`, a swap's `dst.k` that of `src.k` (`SWAP`
//! exchanges the two words, so `dst.0` holds `src.1`'s word in `src.0`'s
//! register, as R-MIR's swap defines it). `begin` puts store variable `i`
//! in `r(i + 1)`, and every `end` and call argument list must have it
//! there again ([`MapError::Order`]). So a callee runs on the caller's
//! registers as they are: a call inlines the callee's code, and an
//! `uncall` its inverse (each operation's [`Op::inverse`], in reverse
//! order).

use super::error::{MapError, Unsupported};
use super::regs::Regs;
use super::select::Sel;
use crate::op::{Op, Reg};
use recant_mir::ir::{Dir, Instr, Link, Module, Proc, Value};
use recant_mir::wf::Checked;
use std::collections::HashMap;

/// The PE code of a whole program, with its register plan.
pub(super) struct Body {
    /// The operations, unpadded.
    pub(super) ops: Vec<Op>,
    /// The register plan the code uses (checked to fit).
    pub(super) regs: Regs,
}

/// Select `main` of `c` and every procedure it reaches.
pub(super) fn body(c: &Checked) -> Result<Body, MapError> {
    let m = c.module();
    let mut w = Walk {
        m,
        regs: Regs::new(m.vars.len()),
        stack: Vec::new(),
    };
    let ops = w.proc(&m.main, None)?;
    w.regs.check()?;
    Ok(Body { ops, regs: w.regs })
}

/// The walk's state: the module, the register plan and the procedures on
/// the call stack (table indices).
struct Walk<'m> {
    m: &'m Module,
    regs: Regs,
    stack: Vec<usize>,
}

impl Walk<'_> {
    /// The forward code of procedure `p` (table index `key`; `None` for
    /// `main`).
    fn proc(&mut self, p: &Proc, key: Option<usize>) -> Result<Vec<Op>, MapError> {
        if let Some(k) = key {
            if self.stack.contains(&k) {
                return Err(MapError::Unsupported(Unsupported::Recursion));
            }
            self.stack.push(k);
        }
        let control = || MapError::Control {
            proc: p.name.clone(),
        };
        let [block] = p.blocks.as_slice() else {
            return Err(control());
        };
        let (Link::Ends(begin), Link::Ends(end)) = (&block.head, &block.tail) else {
            return Err(control());
        };
        let mut vals: HashMap<Value, Reg> = begin
            .iter()
            .enumerate()
            .map(|(i, &v)| (v, self.regs.var(i)))
            .collect();
        let mut ops = Vec::new();
        for instr in &block.body {
            self.instr(p, instr, &mut vals, &mut ops)?;
        }
        self.in_order(p, end, &mut vals)?;
        if key.is_some() {
            self.stack.pop();
        }
        Ok(ops)
    }

    /// Take `values` out of `vals`, refusing unless value `i` is in the
    /// register of store variable `i`.
    fn in_order(
        &self,
        p: &Proc,
        values: &[Value],
        vals: &mut HashMap<Value, Reg>,
    ) -> Result<(), MapError> {
        for (i, v) in values.iter().enumerate() {
            if vals.remove(v) != Some(self.regs.var(i)) {
                return Err(MapError::Order {
                    proc: p.name.clone(),
                });
            }
        }
        Ok(())
    }

    /// Select one instruction of `p`.
    fn instr(
        &mut self,
        p: &Proc,
        instr: &Instr,
        vals: &mut HashMap<Value, Reg>,
        ops: &mut Vec<Op>,
    ) -> Result<(), MapError> {
        let mut take = |v: &Value| {
            vals.remove(v).ok_or_else(|| MapError::Order {
                proc: p.name.clone(),
            })
        };
        match instr {
            Instr::Update { op, dst, src, e } => {
                let d = take(src)?;
                Sel::new(&mut self.regs, vals, ops).update(*op, d, e)?;
                vals.insert(*dst, d);
            }
            Instr::Swap { dst, src } => {
                let (a, b) = (take(&src.0)?, take(&src.1)?);
                ops.push(Op::Swap { a, b });
                vals.insert(dst.0, a);
                vals.insert(dst.1, b);
            }
            Instr::Call {
                dir,
                proc,
                args,
                results,
            } => {
                self.in_order(p, args, vals)?;
                let callee = &self.m.procs[*proc];
                let code = self.proc(callee, Some(*proc))?;
                match dir {
                    Dir::Forward => ops.extend(code),
                    Dir::Backward => ops.extend(code.iter().rev().map(|op| op.inverse())),
                }
                for (i, &v) in results.iter().enumerate() {
                    vals.insert(v, self.regs.var(i));
                }
            }
            Instr::Mem { .. } => return Err(MapError::Unsupported(Unsupported::Memory)),
            Instr::Flag { .. } => return Err(MapError::Unsupported(Unsupported::Park)),
        }
        Ok(())
    }
}
