//! An update operand's shape (issue #254): the operand with its values
//! renamed `Value(0)`, `Value(1)`, ... in the order it first reads them.
//! The e-graph pass (`crate::updates`) saturates and extracts each shape
//! once per run, and renames the choice back for each operand of that
//! shape (the unrolled programs repeat a few shapes thousands of times).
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

use crate::emit;
use crate::extract::Choice;
use recant_mir::ir::{Expr, Value};
use std::collections::HashMap;

/// An operand's shape, and the values its names stand for.
pub struct Shape {
    /// The operand, renamed.
    pub expr: Expr,
    /// The value that `Value(i)` stands for, at `i`.
    names: Vec<Value>,
}

impl Shape {
    /// The shape of `e`.
    pub fn of(e: &Expr) -> Shape {
        let mut names: Vec<Value> = Vec::new();
        e.each_value(&mut |v| {
            if !names.contains(&v) {
                names.push(v);
            }
        });
        let to: HashMap<Value, Value> = (0u32..)
            .zip(&names)
            .map(|(i, v)| (*v, Value(i)))
            .collect();
        let mut expr = e.clone();
        emit::rename_expr(&to, &mut expr);
        Shape { expr, names }
    }

    /// `c`, a choice for this shape, with its values renamed back.
    pub fn back(&self, c: &Choice) -> Choice {
        match c {
            Choice::Drop => Choice::Drop,
            Choice::Operand(t) => {
                let from: HashMap<Value, Value> = (0u32..)
                    .zip(&self.names)
                    .map(|(i, v)| (Value(i), *v))
                    .collect();
                let mut t = t.clone();
                emit::rename_expr(&from, &mut t);
                Choice::Operand(t)
            }
        }
    }
}
