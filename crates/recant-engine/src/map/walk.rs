//! The walk over a checked module (S2, S3, S5, S6; slice 4): `main` and
//! every procedure it reaches, each straight-line code and structured
//! `if`s ([`super::region`]), selected into the operations of one PE.
//!
//! A value keeps the register of the value it consumes: an update's
//! `dst` that of its `src`, a swap's `dst.k` that of `src.k` (`SWAP`
//! exchanges the two words, so `dst.0` holds `src.1`'s word in `src.0`'s
//! register, as R-MIR's swap defines it). `begin` puts store variable `i`
//! in `r(i + 1)`, and every `end`, jump, fork, join and call argument
//! list must have it there again ([`MapError::Order`]); a head defines
//! its values in the same registers. So a callee runs on the caller's
//! registers as they are: a call inlines the callee's code, and an
//! `uncall` its inverse (each operation's [`Op::inverse`], in reverse
//! order). Each callee's forward code is selected once and reused
//! (memoized by table index; a call is never inside a guarded arm, so
//! it is always selected with no temporary live), and the walk refuses as soon
//! as the code passes [`MAX_OPS`] ([`MapError::TooLong`]; the selector
//! refuses within one instruction). The walk traces each instruction as
//! a register-level [`Step`]: `main`'s steps are the clean-ancilla proof
//! of `clean`, and an arm's steps give the registers it writes.
//!
//! **`if`** (slice 4). An `if` maps when its join assertion is its
//! condition `c` on registers and no arm writes a register `c` reads
//! ([`MapError::Assert`] otherwise): then `c` has the same value at the
//! join as at the fork, so the assertion holds on every run, and both
//! arms run as guarded code ([`super::guard`]), the true arm active when
//! `c ≠ 0` and the false one when `c = 0`. Outside every arm, a value
//! condition is its own register and any other condition is computed
//! once into a zero temporary, kept over both arms and cleared after the
//! join. Inside an arm guarded by `g`, the true arm of `if c` gets a
//! fresh temporary `h ^= c` guarded by `g` (so `h ≠ 0` exactly when `g`
//! is active and `c ≠ 0`, with no `&` of two words that are not 0 or 1),
//! cleared after the arm, and then the false arm one with `h ^= !c`. A
//! literal condition runs its live arm with the outer guard and selects
//! the other into code that is dropped. A call inside a guarded arm is
//! refused ([`Unsupported::GuardedCall`]).

use super::MAX_OPS;
use super::clean::{self, Step, on_regs};
use super::error::{MapError, Unsupported};
use super::guard::Guard;
use super::region::{self, Arm, If, Item};
use super::regs::Regs;
use super::select::{Res, Sel};
use crate::op::{NREGS, Op, Reg};
use recant_mir::ir::{Dir, Expr, Instr, Module, Proc, UpdateOp, Value};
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
    let ident = (0..NREGS)
        .map(|i| {
            let r = u8::try_from(i).ok().and_then(Reg::new).unwrap_or(Reg::ZERO);
            (Value(i as u32), r)
        })
        .collect();
    let mut w = Walk {
        m,
        regs: Regs::new(m.vars.len()),
        stack: Vec::new(),
        memo: HashMap::new(),
        steps: Vec::new(),
        ident,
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
/// the call stack (table indices), each callee's forward code, `main`'s
/// steps, and each register as the value of its index (for expressions
/// on registers).
struct Walk<'m> {
    m: &'m Module,
    regs: Regs,
    stack: Vec<usize>,
    memo: HashMap<usize, Vec<Op>>,
    steps: Vec<Step>,
    ident: HashMap<Value, Reg>,
}

/// The live values and their registers.
type Vals = HashMap<Value, Reg>;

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
        let tree = region::tree(p).ok_or_else(|| MapError::Control {
            proc: p.name.clone(),
        })?;
        let mut vals = Vals::new();
        self.define(tree.begin, &mut vals);
        let (mut ops, mut steps) = (Vec::new(), Vec::new());
        self.items(p, &tree.items, &mut vals, None, &mut ops, &mut steps)?;
        self.in_order(p, tree.end, &mut vals)?;
        match key {
            Some(_) => drop(self.stack.pop()),
            None => self.steps = steps,
        }
        Ok(ops)
    }

    /// Define `values`, value `i` in the register of store variable `i`.
    fn define(&self, values: &[Value], vals: &mut Vals) {
        vals.extend(
            values
                .iter()
                .enumerate()
                .map(|(i, &v)| (v, self.regs.var(i))),
        );
    }

    /// Take `values` out of `vals`, refusing unless value `i` is in the
    /// register of store variable `i`.
    fn in_order(&self, p: &Proc, values: &[Value], vals: &mut Vals) -> Result<(), MapError> {
        for (i, v) in values.iter().enumerate() {
            if vals.remove(v) != Some(self.regs.var(i)) {
                return Err(order(p));
            }
        }
        Ok(())
    }

    /// `e`, over the values of a link, on registers (value `i` of the
    /// link in the register of store variable `i`).
    fn on_link(&self, p: &Proc, e: &Expr, values: &[Value]) -> Result<Expr, MapError> {
        let mut at = HashMap::new();
        for (i, &v) in values.iter().enumerate() {
            at.insert(v, self.regs.var(i));
        }
        let mut live = true;
        e.each_value(&mut |v| live &= at.contains_key(&v));
        if !live {
            return Err(order(p));
        }
        Ok(on_regs(e, &|v| at.get(&v).map_or(0, |r| r.index())))
    }

    /// Select a sequence of `p` under `guard`, tracing it into `steps`.
    fn items(
        &mut self,
        p: &Proc,
        items: &[Item],
        vals: &mut Vals,
        guard: Option<Guard>,
        ops: &mut Vec<Op>,
        steps: &mut Vec<Step>,
    ) -> Result<(), MapError> {
        for item in items {
            match item {
                Item::Instr(i) => {
                    steps.push(step(i, vals));
                    self.instr(p, i, vals, guard, ops)?;
                }
                Item::Link { out, into } => {
                    self.in_order(p, out, vals)?;
                    self.define(into, vals);
                }
                Item::If(x) => self.branch(p, x, vals, guard, ops, steps)?,
            }
            if ops.len() > MAX_OPS {
                return Err(MapError::TooLong { ops: ops.len() });
            }
        }
        Ok(())
    }

    /// Select one arm of `p` under `guard`.
    fn arm(
        &mut self,
        p: &Proc,
        arm: &Arm,
        vals: &mut Vals,
        guard: Option<Guard>,
        ops: &mut Vec<Op>,
        steps: &mut Vec<Step>,
    ) -> Result<(), MapError> {
        self.define(arm.head, vals);
        self.items(p, &arm.items, vals, guard, ops, steps)?;
        self.in_order(p, arm.tail, vals)
    }

    /// Run `body` with a zero temporary `h` that `fill` computes, then
    /// clear `h` with the inverses of `fill`'s code in reverse order.
    fn with_guard(
        &mut self,
        ops: &mut Vec<Op>,
        fill: impl FnOnce(&mut Sel, Reg) -> Res,
        body: impl FnOnce(&mut Self, Reg, &mut Vec<Op>) -> Result<(), MapError>,
    ) -> Result<(), MapError> {
        let h = self.regs.push_temp();
        let start = ops.len();
        fill(&mut Sel::new(&mut self.regs, &self.ident, ops), h)?;
        let undo: Vec<Op> = ops[start..].iter().rev().map(|op| op.inverse()).collect();
        body(self, h, ops)?;
        Sel::new(&mut self.regs, &self.ident, ops).extend(undo)?;
        self.regs.pop_temp();
        Ok(())
    }

    /// Select the structured `if` `x` of `p` under `guard`.
    fn branch(
        &mut self,
        p: &Proc,
        x: &If,
        vals: &mut Vals,
        guard: Option<Guard>,
        ops: &mut Vec<Op>,
        steps: &mut Vec<Step>,
    ) -> Result<(), MapError> {
        let c = self.on_link(p, x.cond, x.out)?;
        if self.on_link(p, x.assert, x.join)? != c {
            return Err(assert(p));
        }
        self.in_order(p, x.out, vals)?;
        let [t, f] = &x.arms;
        let (mut ts, mut fs) = (Vec::new(), Vec::new());
        let on = |reg, on| Some(Guard { reg, on });
        match (&c, guard) {
            (Expr::Lit(k), _) => {
                let mut dead = Vec::new();
                let (to_t, to_f) = match *k {
                    0 => (&mut dead, &mut *ops),
                    _ => (&mut *ops, &mut dead),
                };
                self.arm(p, t, vals, guard, to_t, &mut ts)?;
                self.arm(p, f, vals, guard, to_f, &mut fs)?;
            }
            (Expr::Val(v), None) => {
                let g = self.ident[v];
                self.arm(p, t, vals, on(g, true), ops, &mut ts)?;
                self.arm(p, f, vals, on(g, false), ops, &mut fs)?;
            }
            (_, None) => self.with_guard(
                ops,
                |s, h| s.xor_into(h, &c),
                |w, h, ops| {
                    w.arm(p, t, vals, on(h, true), ops, &mut ts)?;
                    w.arm(p, f, vals, on(h, false), ops, &mut fs)
                },
            )?,
            (_, Some(g)) => {
                let not = Expr::Not(Box::new(c.clone()));
                for (arm, e, trace) in [(t, &c, &mut ts), (f, &not, &mut fs)] {
                    self.with_guard(
                        ops,
                        |s, h| s.guarded(g, UpdateOp::Xor, h, e),
                        |w, h, ops| w.arm(p, arm, vals, on(h, true), ops, trace),
                    )?;
                }
            }
        }
        let (wt, wf) = (clean::writes(&ts, NREGS), clean::writes(&fs, NREGS));
        let mut clobbered = false;
        c.each_value(&mut |v| clobbered |= wt[v.0 as usize] || wf[v.0 as usize]);
        if clobbered {
            return Err(assert(p));
        }
        self.define(x.join, vals);
        steps.push(Step::If { c, t: ts, f: fs });
        Ok(())
    }

    /// Select one instruction of `p` under `guard`.
    fn instr(
        &mut self,
        p: &Proc,
        instr: &Instr,
        vals: &mut Vals,
        guard: Option<Guard>,
        ops: &mut Vec<Op>,
    ) -> Result<(), MapError> {
        let mut take = |v: &Value| vals.remove(v).ok_or_else(|| order(p));
        match instr {
            Instr::Update { op, dst, src, e } => {
                let d = take(src)?;
                let mut sel = Sel::new(&mut self.regs, vals, ops);
                match guard {
                    None => sel.update(*op, d, e)?,
                    Some(g) => sel.guarded(g, *op, d, e)?,
                }
                vals.insert(*dst, d);
            }
            Instr::Swap { dst, src } => {
                let (a, b) = (take(&src.0)?, take(&src.1)?);
                let mut sel = Sel::new(&mut self.regs, vals, ops);
                match guard {
                    None => sel.push(Op::Swap { a, b })?,
                    Some(g) => sel.guarded_swap(g, a, b)?,
                }
                vals.insert(dst.0, a);
                vals.insert(dst.1, b);
            }
            Instr::Call { .. } if guard.is_some() => {
                return Err(MapError::Unsupported(Unsupported::GuardedCall));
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
                self.define(results, vals);
            }
            Instr::Mem { .. } => return Err(MapError::Unsupported(Unsupported::Memory)),
            Instr::Flag { .. } => return Err(MapError::Unsupported(Unsupported::Park)),
        }
        Ok(())
    }
}

/// A value not live, or out of store order, in `p`.
fn order(p: &Proc) -> MapError {
    MapError::Order {
        proc: p.name.clone(),
    }
}

/// An `if` of `p` whose assertion is not proved.
fn assert(p: &Proc) -> MapError {
    MapError::Assert {
        proc: p.name.clone(),
    }
}

/// The register-level step of `instr`, with `vals` as before it.
fn step(instr: &Instr, vals: &Vals) -> Step {
    let reg = |v: Value| vals.get(&v).map_or(0, |r| r.index());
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
