//! An update operand's shape (issue #254): the operand with its values
//! renamed `Value(0)`, `Value(1)`, ... in the order it first reads them.
//! The e-graph pass (`crate::updates`) saturates and extracts each shape
//! once per run, and renames the choice back for each operand of that
//! shape (the unrolled programs repeat a few shapes thousands of times).
//! It also runs a candidate's sampled check (`crate::sample`) once per
//! check renamed ([`Shape::check`]): the operand's names, then the
//! update's source and target.
//!
//! **Why this is exact.** Saturation and extraction never read a value's
//! number, only whether two values are one:
//!
//! - the e-graph (`crate::egraph`) adds a value as the node `Val(v)`,
//!   hash-consed by equality only, with no facts; its classes are numbered
//!   in the order they are added, which a renaming does not change;
//! - the rules (`crate::pattern`, `crate::saturate`) bind classes and
//!   literal words, never values, and match classes in ascending order;
//! - extraction (`crate::extract`) costs a term by the backend's selection
//!   on the register `Var(v)` of each value (`crate::cost::update`), which
//!   reads a value only through its register and compares no registers
//!   (`recant_backend::select`), so the count does not depend on the
//!   number; its ties go to the first node of a class, in the class's
//!   order.
//!
//! So a renamed operand's e-graph is the same graph with the values
//! renamed, its stop reason and size are the same, and its choice is the
//! renamed choice. A choice reads only values of the operand (it is built
//! from the operand's classes), so the renaming back is total.
//!
//! The sampled check reads no value's number either: its slots are the
//! values in the order the update reads them (a renaming keeps it), its
//! start words come from the slots' count and the old operand's literals,
//! the well-formedness check reads a number only for its error text, and
//! the interpreter keeps the values' words in a map. So a check renamed
//! one to one gives the same answer.

use crate::emit;
use crate::extract::Choice;
use recant_mir::ir::{Expr, Instr, Value};
use std::collections::HashMap;

/// A candidate's sampled check, renamed ([`Shape::check`]): the update,
/// the candidate's code, and the value the target ends with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    /// The update.
    pub old: Instr,
    /// The candidate's code.
    pub code: Vec<Instr>,
    /// The target's value after it.
    pub end: Value,
}

/// An operand's shape, and the values its names stand for.
pub struct Shape {
    /// The operand, renamed.
    pub expr: Expr,
    /// The value that `Value(i)` stands for, at `i`.
    names: Vec<Value>,
}

fn intern_value(names: &mut Vec<Value>, v: Value) -> Value {
    if let Some(pos) = names.iter().position(|&seen| seen == v) {
        Value(pos as u32)
    } else {
        let id = names.len() as u32;
        names.push(v);
        Value(id)
    }
}

fn canon_expr(e: &Expr, names: &mut Vec<Value>) -> Expr {
    match e {
        Expr::Lit(k) => Expr::Lit(*k),
        Expr::Val(v) => Expr::Val(intern_value(names, *v)),
        Expr::Bin(op, a, b) => Expr::Bin(
            *op,
            Box::new(canon_expr(a, names)),
            Box::new(canon_expr(b, names)),
        ),
        Expr::Not(a) => Expr::Not(Box::new(canon_expr(a, names))),
        Expr::Shift(op, a, k) => Expr::Shift(*op, Box::new(canon_expr(a, names)), *k),
        Expr::Wide(lane, args) => Expr::Wide(
            *lane,
            Box::new(args.each_ref().map(|a| canon_expr(a, names))),
        ),
    }
}

fn instantiate_expr(names: &[Value], e: &Expr) -> Expr {
    match e {
        Expr::Lit(k) => Expr::Lit(*k),
        Expr::Val(v) => {
            let idx = v.0 as usize;
            debug_assert!(idx < names.len(), "{v:?} unmapped");
            Expr::Val(names.get(idx).copied().unwrap_or(*v))
        }
        Expr::Bin(op, a, b) => Expr::Bin(
            *op,
            Box::new(instantiate_expr(names, a)),
            Box::new(instantiate_expr(names, b)),
        ),
        Expr::Not(a) => Expr::Not(Box::new(instantiate_expr(names, a))),
        Expr::Shift(op, a, k) => Expr::Shift(*op, Box::new(instantiate_expr(names, a)), *k),
        Expr::Wide(lane, args) => Expr::Wide(
            *lane,
            Box::new(args.each_ref().map(|a| instantiate_expr(names, a))),
        ),
    }
}

impl Shape {
    /// The shape of `e`.
    pub fn of(e: &Expr) -> Shape {
        let mut names: Vec<Value> = Vec::new();
        let expr = canon_expr(e, &mut names);
        Shape { expr, names }
    }

    /// The renaming: each value of the operand to its name.
    fn to(&self) -> HashMap<Value, Value> {
        (0u32..)
            .zip(&self.names)
            .map(|(i, v)| (*v, Value(i)))
            .collect()
    }

    /// The sampled check of the update `old`, whose operand has this
    /// shape, against `code` ending with `end`, renamed: this shape's
    /// names, then `Value(n)` for the update's source and `Value(n + 1)`
    /// for its target. `None` where that is not one to one (the operand
    /// reads either, or they are one) or an instruction is not an update.
    pub fn check(&self, old: &Instr, code: &[Instr], end: Value) -> Option<Check> {
        let &Instr::Update { dst, src, .. } = old else {
            return None;
        };
        if src == dst || self.names.contains(&src) || self.names.contains(&dst) {
            return None;
        }
        let n = self.names.len() as u32;
        let mut to = self.to();
        to.insert(src, Value(n));
        to.insert(dst, Value(n + 1));
        let named = |v: Value| to.get(&v).copied();
        let update = |i: &Instr| match i {
            Instr::Update { op, dst, src, e } => {
                let mut whole = true;
                e.each_value(&mut |v| whole &= to.contains_key(&v));
                if !whole {
                    return None;
                }
                let mut e = e.clone();
                emit::rename_expr(&to, &mut e);
                Some(Instr::Update {
                    op: *op,
                    dst: named(*dst)?,
                    src: named(*src)?,
                    e,
                })
            }
            _ => None,
        };
        Some(Check {
            old: update(old)?,
            code: code.iter().map(update).collect::<Option<_>>()?,
            end: named(end)?,
        })
    }

    /// `c`, a choice for this shape, with its values renamed back.
    pub fn back(&self, c: &Choice) -> Choice {
        match c {
            Choice::Drop => Choice::Drop,
            Choice::Operand(t) => Choice::Operand(instantiate_expr(&self.names, t)),
        }
    }
}
