//! The code of one update statement ([`ProcCode::block`]), kept per
//! thread (issue #248): a recount (`crate::size`) emits a changed block
//! again, and every statement of it but the changed one gives the code
//! it gave before.
//!
//! **Why a kept code is exact.** A statement's code (its operations'
//! text, their rule instances and its temporary slots) is a function of
//! the layout, the operator, the target's register and the operand with
//! each value read as its register: the selector reads a value only
//! through its register (`crate::select`), and [`crate::spill::assign`]
//! reads only the operations and the layout. The key is exactly these. A
//! selection that fails is not kept: its error is found again.

use super::ProcCode;
use crate::op::Op;
use crate::regs::Layout;
use crate::select::{Mode, Sel};
use crate::spill::{V, assign};
use crate::zeros::SlotIndex;
use crate::{At, Error};
use recant_mir::ir::{Expr, UpdateOp, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// The most statements kept by a thread; the memo is emptied when it is
/// full (that changes only the speed).
const MOST_KEPT: usize = 1 << 12;

/// What a statement's code is a function of (module docs).
#[derive(PartialEq, Eq, Hash)]
struct Key {
    layout: Layout,
    op: UpdateOp,
    /// The target's register.
    d: usize,
    /// The operand, each value read as its register.
    e: Expr,
}

struct Code {
    ops: Vec<Op>,
    len: u32,
    slots: u32,
}

thread_local! {
    static KEPT_CODE: RefCell<HashMap<Key, Rc<Code>>> = RefCell::new(HashMap::new());
    static KEPT_VOPS: RefCell<HashMap<Key, Rc<Vec<Op<V>>>>> = RefCell::new(HashMap::new());
}

/// `e` with each value read as its register in `slots`, as
/// [`ProcCode`] reads it (register 0 for a value that is not there).
fn by_register(e: &Expr, slots: &SlotIndex) -> Expr {
    let at = |a: &Expr| Box::new(by_register(a, slots));
    match e {
        Expr::Lit(_) => e.clone(),
        Expr::Val(v) => Expr::Val(Value(slots.reg(*v) as u32)),
        Expr::Bin(op, a, b) => Expr::Bin(*op, at(a), at(b)),
        Expr::Not(a) => Expr::Not(at(a)),
        Expr::Shift(op, a, k) => Expr::Shift(*op, at(a), *k),
        Expr::Wide(lane, args) => Expr::Wide(*lane, Box::new(args.each_ref().map(|a| *at(a)))),
    }
}

pub(super) fn count_temps(ops: &[Op<V>]) -> u32 {
    let mut temps = 0u32;
    for o in ops {
        for &v in o.regs_small().iter() {
            if let V::Temp(j) = v {
                temps = temps.max(j + 1);
            }
        }
    }
    temps
}

impl ProcCode<'_> {
    /// The code of the update `dst := src op e` at statement `j` of the
    /// block being emitted.
    pub(super) fn update(
        &mut self,
        j: usize,
        op: UpdateOp,
        (dst, src): (Value, Value),
        e: &Expr,
    ) -> Result<(), Error> {
        let d = self.reg(src);
        let key = Key {
            layout: self.layout.without_slots(),
            op,
            d,
            e: by_register(e, &self.slots),
        };
        let code = match KEPT_CODE.with_borrow(|m| m.get(&key).cloned()) {
            Some(c) => c,
            None => {
                let c = Rc::new(self.selected(op, d, &key.e)?);
                KEPT_CODE.with_borrow_mut(|m| {
                    if m.len() >= MOST_KEPT {
                        m.clear();
                    }
                    m.insert(key, Rc::clone(&c));
                });
                c
            }
        };
        self.temp_slots = self.temp_slots.max(code.slots);
        self.step_with_len(At::Stmt(j), &code.ops, code.len);
        self.slots.set(d, dst);
        Ok(())
    }

    /// The pre-spill operations of `d op= e` for a spilled straight-line
    /// stretch (#632), memoized per thread in `KEPT_VOPS` so `crate::size`
    /// recounts skip re-selecting unchanged statements.
    pub(super) fn update_vops(
        &self,
        op: UpdateOp,
        d: usize,
        e: &Expr,
    ) -> Result<Rc<Vec<Op<V>>>, Error> {
        let key = Key {
            layout: self.layout.without_slots(),
            op,
            d,
            e: by_register(e, &self.slots),
        };
        if let Some(c) = KEPT_VOPS.with_borrow(|m| m.get(&key).cloned()) {
            return Ok(c);
        }
        let reg = |v: Value| V::Var(v.0 as usize);
        let layout = self.layout;
        let ops = self.select_vops(&reg, |s| {
            s.names(layout, Some(V::Var(d)), &key.e);
            s.update(op, V::Var(d), &key.e);
        })?;
        let c = Rc::new(ops);
        KEPT_VOPS.with_borrow_mut(|m| {
            if m.len() >= MOST_KEPT {
                m.clear();
            }
            m.insert(key, Rc::clone(&c));
        });
        Ok(c)
    }

    /// The code of `d op= e`, `e` read by register ([`by_register`]).
    fn selected(&mut self, op: UpdateOp, d: usize, e: &Expr) -> Result<Code, Error> {
        let reg = |v: Value| V::Var(v.0 as usize);
        let before = std::mem::take(&mut self.temp_slots);
        let layout = self.layout;
        let ops = self.select(&reg, |s| {
            s.names(layout, Some(V::Var(d)), e);
            s.update(op, V::Var(d), e)
        });
        let slots = std::mem::replace(&mut self.temp_slots, before);
        let ops = ops?;
        let len = ops.iter().map(|o| o.insn_count()).sum();
        Ok(Code { ops, len, slots })
    }

    pub(super) fn select_vops(
        &self,
        reg: &dyn Fn(Value) -> V,
        sel: impl Fn(&mut Sel),
    ) -> Result<Vec<Op<V>>, Error> {
        let mut s = Sel::new(reg, Mode::Keep);
        sel(&mut s);
        let (peak_depth, with_temp_calls) = (s.peak_depth, s.with_temp_calls);
        let keep = s.finish().expect("Mode::Keep never exceeds a cap");
        let cap = self.layout.temp_regs();
        let keep_temps = count_temps(&keep);
        if with_temp_calls == 0 {
            if peak_depth <= cap || self.layout.is_spilled() || keep_temps <= cap {
                return Ok(keep);
            }
            return Err(Error::TooManyTemporaries {
                vars: self.layout.vars(),
                need: cap + 1,
            });
        }
        let keep_cap = if self.layout.is_spilled() {
            cap.saturating_sub(2)
        } else {
            cap
        };
        let max_uncompute_ops = keep.len().saturating_mul(4).max(64);
        let uncompute = {
            let mut s = Sel::new(reg, Mode::Uncompute { cap }).with_max_ops(max_uncompute_ops);
            sel(&mut s);
            s.finish()
        };
        match uncompute {
            Ok(u) => {
                if keep_temps <= keep_cap && keep.len() < u.len() {
                    Ok(keep)
                } else {
                    Ok(u)
                }
            }
            Err(_) if self.layout.is_spilled() => Ok(keep),
            Err(_) if keep_temps <= cap => Ok(keep),
            Err(need) => Err(Error::TooManyTemporaries {
                vars: self.layout.vars(),
                need,
            }),
        }
    }

    pub(super) fn select(
        &mut self,
        reg: &dyn Fn(Value) -> V,
        sel: impl Fn(&mut Sel),
    ) -> Result<Vec<Op>, Error> {
        let code = self.select_vops(reg, sel)?;
        self.assign(&code)
    }

    pub(super) fn assign(&mut self, code: &[Op<V>]) -> Result<Vec<Op>, Error> {
        let a = assign(code, self.layout)?;
        self.temp_slots = self.temp_slots.max(a.slots);
        Ok(a.ops)
    }
}
