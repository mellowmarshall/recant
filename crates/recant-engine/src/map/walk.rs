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
//! order). Each callee's forward code is selected once and reused
//! (memoized by table index), and the walk refuses as soon as the code
//! passes [`MAX_OPS`] ([`MapError::TooLong`]; the selector refuses
//! within one instruction). While it walks `main` it
//! traces each instruction as a register-level [`Step`] for the
//! clean-ancilla proof of `clean`.

use super::MAX_OPS;
use super::clean::{Step, on_regs};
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
    /// `main`'s instructions, one step each.
    pub(super) steps: Vec<Step>,
}

/// Select `main` of `c` and every procedure it reaches.
pub(super) fn body(c: &Checked) -> Result<Body, MapError> {
    let m = c.module();
    let mut w = Walk {
        m,
        regs: Regs::new(m.vars.len()),
        stack: Vec::new(),
        memo: HashMap::new(),
        steps: Vec::new(),
    };
    let ops = w.proc(&m.main, None)?;
    w.regs.check()?;
    Ok(Body {
        ops,
        regs: w.regs,
        steps: w.steps,
    })
}

/// The walk's state: the module, the register plan and the procedures on
/// the call stack (table indices), each callee's forward code, and
/// `main`'s steps.
struct Walk<'m> {
    m: &'m Module,
    regs: Regs,
    stack: Vec<usize>,
    memo: HashMap<usize, Vec<Op>>,
    steps: Vec<Step>,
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
            if key.is_none() {
                self.steps.push(step(instr, &vals));
            }
            self.instr(p, instr, &mut vals, &mut ops)?;
            if ops.len() > MAX_OPS {
                return Err(MapError::TooLong { ops: ops.len() });
            }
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
                let code = match self.memo.get(proc) {
                    Some(code) => code.clone(),
                    None => {
                        let code = self.proc(&self.m.procs[*proc], Some(*proc))?;
                        self.memo.insert(*proc, code.clone());
                        code
                    }
                };
                let total = ops.len().saturating_add(code.len());
                if total > MAX_OPS {
                    return Err(MapError::TooLong { ops: total });
                }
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

/// The register-level step of `instr`, with `vals` as before it.
fn step(instr: &Instr, vals: &HashMap<Value, Reg>) -> Step {
    let reg = |v: Value| vals.get(&v).copied().unwrap_or(Reg::ZERO);
    match instr {
        Instr::Update { op, src, e, .. } => Step::Update {
            op: *op,
            d: reg(*src),
            e: on_regs(e, &reg),
        },
        Instr::Swap { src, .. } => Step::Swap {
            a: reg(src.0),
            b: reg(src.1),
        },
        _ => Step::Opaque,
    }
}
