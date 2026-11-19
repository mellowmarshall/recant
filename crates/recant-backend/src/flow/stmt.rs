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
use crate::op::{self, Op};
use crate::regs::Layout;
use crate::rules::Inst;
use crate::spill::V;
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

/// A statement's code.
struct Code {
    /// Its operations' asm lines.
    lines: String,
    /// Their instructions ([`super::out::measure`]).
    len: u32,
    /// Their rule instances.
    insts: Vec<Inst>,
    /// Its temporary slots.
    slots: u32,
}

thread_local! {
    static KEPT_CODE: RefCell<HashMap<Key, Rc<Code>>> = RefCell::new(HashMap::new());
    static KEPT_VOPS: RefCell<HashMap<Key, Rc<Vec<Op<V>>>>> = RefCell::new(HashMap::new());
}

/// `e` with each value read as its register in `slots`, as
/// [`ProcCode`] reads it (register 0 for a value that is not there).
fn by_register(e: &Expr, slots: &[Value]) -> Expr {
    let at = |a: &Expr| Box::new(by_register(a, slots));
    match e {
        Expr::Lit(_) => e.clone(),
        Expr::Val(v) => Expr::Val(Value(slots.iter().position(|w| w == v).unwrap_or(0) as u32)),
        Expr::Bin(op, a, b) => Expr::Bin(*op, at(a), at(b)),
        Expr::Not(a) => Expr::Not(at(a)),
        Expr::Shift(op, a, k) => Expr::Shift(*op, at(a), *k),
    }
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
            layout: self.layout,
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
        self.put(At::Stmt(j), (&code.lines, code.len), &code.insts);
        self.slots[d] = dst;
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
            layout: self.layout,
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
        let insts: Vec<Inst> = ops?.iter().map(|o| o.inst()).collect();
        let lines = op::lines(&insts);
        let (_, len) = super::out::measure(&lines)?;
        Ok(Code {
            lines,
            len,
            insts,
            slots,
        })
    }
}
