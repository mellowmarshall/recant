//! Inverse pairs and XOR swaps in proven-live, total straight-line code.
//! A write changes the SSA name. Indexing the new name and every operand
//! read lets us pop a rewrite only when no intervening access survives on
//! any of those names. Removing an inner pair exposes the outer pair again.

use crate::park_safe::{barrier, checked_rewrite};
use crate::pebble::rewrite::{subst_instr, subst_link};
use recant_mir::invert;
use recant_mir::ir::{Block, Expr, Instr, Module, UpdateOp, Value};
use std::collections::HashMap;
use std::sync::Arc;

fn rotation(op: UpdateOp, e: &Expr) -> Option<u32> {
    let Expr::Lit(k) = e else { return None };
    match op {
        UpdateOp::Rotl => Some(*k),
        UpdateOp::Rotr => Some(k.wrapping_neg()),
        _ => None,
    }
}

fn inverse(a: UpdateOp, x: &Expr, b: UpdateOp, y: &Expr) -> bool {
    (invert::op(a) == b && x == y)
        || rotation(a, x)
            .zip(rotation(b, y))
            .is_some_and(|(l, r)| l.wrapping_add(r) % 32 == 0)
}

/// Record a write by its result. Its input's history remains intact for
/// the case where cancellation makes that input live again.
fn touched(i: &Instr, mut visit: impl FnMut(Value)) {
    match i {
        Instr::Update { dst, e, .. } => {
            visit(*dst);
            e.each_value(&mut visit);
        }
        Instr::Swap { dst, .. } => {
            visit(dst.0);
            visit(dst.1);
        }
        _ => unreachable!(),
    }
}

fn xor(i: &Instr) -> Option<(Value, Value, Value)> {
    match i {
        Instr::Update {
            op: UpdateOp::Xor,
            src,
            dst,
            e: Expr::Val(v),
        } => Some((*src, *v, *dst)),
        _ => None,
    }
}

#[derive(Default)]
struct Sweep {
    body: Vec<Option<Instr>>,
    history: HashMap<Value, Vec<usize>>,
    rename: HashMap<Value, Value>,
    edits: usize,
}

impl Sweep {
    fn last(&self, v: Value) -> Option<usize> {
        self.history.get(&v)?.last().copied()
    }

    fn remove(&mut self, index: usize) {
        let removed = self.body[index].take().expect("live instruction");
        touched(&removed, |v| {
            let last = self.history.get_mut(&v).unwrap().pop();
            debug_assert_eq!(last, Some(index));
        });
    }

    fn cancel(&mut self, next: &Instr) -> Option<()> {
        let index = self.last(match next {
            Instr::Update { src, .. } => *src,
            Instr::Swap { src, .. } => src.0,
            _ => return None,
        })?;
        let prior = self.body[index].as_ref()?;
        match (prior, next) {
            (
                Instr::Update {
                    src,
                    dst,
                    op: a,
                    e: x,
                },
                Instr::Update {
                    src: input,
                    dst: output,
                    op: b,
                    e: y,
                },
            ) if dst == input && inverse(*a, x, *b, y) => {
                let mut clear = true;
                x.each_value(&mut |v| clear &= self.last(v) == Some(index));
                if !clear {
                    return None;
                }
                self.rename.insert(*output, *src);
            }
            (
                Instr::Swap { src, dst },
                Instr::Swap {
                    src: input,
                    dst: output,
                },
            ) if self.last(input.1) == Some(index) => {
                let (x, y) = if input == dst {
                    *src
                } else if *input == (dst.1, dst.0) {
                    (src.1, src.0)
                } else {
                    return None;
                };
                self.rename.insert(output.0, x);
                self.rename.insert(output.1, y);
            }
            _ => return None,
        }
        self.remove(index);
        self.edits += 1;
        Some(())
    }

    /// x1 = x0 ^ y0, y1 = y0 ^ x1, x2 = x1 ^ y1.
    /// The last two accesses to x1 must be its definition and the middle
    /// read. The two new definitions keep the original final names.
    fn crossing(&mut self, next: &Instr) -> Option<Instr> {
        let (x1, y1, x2) = xor(next)?;
        let [.., first, middle] = *self.history.get(&x1)?.as_slice() else {
            return None;
        };
        let (y0, read_x, written_y) = xor(self.body[middle].as_ref()?)?;
        let (x0, read_y, written_x) = xor(self.body[first].as_ref()?)?;
        if (read_x, written_y) != (x1, y1)
            || (read_y, written_x) != (y0, x1)
            || self.last(y0) != Some(first)
            || self.last(y1) != Some(middle)
            || x0 == y0
        {
            return None;
        }
        self.remove(middle);
        self.remove(first);
        self.edits += 1;
        Some(Instr::Swap {
            src: (x0, y0),
            dst: (x2, y1),
        })
    }

    fn push(&mut self, mut i: Instr) {
        if !self.rename.is_empty() {
            subst_instr(&mut i, &self.rename);
        }
        if barrier(&i) {
            self.history = HashMap::new();
            if matches!(i, Instr::Call { .. }) {
                self.rename = HashMap::new();
            }
        } else {
            if let Some(swap) = self.crossing(&i) {
                i = swap;
            }
            if self.cancel(&i).is_some() {
                return;
            }
            touched(&i, |v| {
                self.history.entry(v).or_default().push(self.body.len())
            });
        }
        self.body.push(Some(i));
    }

    fn block(b: &mut Arc<Block>) -> usize {
        let mut sweep = Self::default();
        for i in &b.body {
            sweep.push(i.clone());
        }
        if sweep.edits != 0 {
            let out = Arc::make_mut(b);
            out.body = sweep.body.into_iter().flatten().collect();
            subst_link(&mut out.tail, &sweep.rename);
        }
        sweep.edits
    }
}

/// Cancel independent inverses and replace three XORs with a swap. Return
/// the original module and zero edits on a failed SSA or live-slot proof.
pub fn swap_cancel(m: &Module) -> (Module, usize) {
    checked_rewrite(m, |out| {
        out.procs
            .iter_mut()
            .chain([&mut out.main])
            .flat_map(|p| &mut p.blocks)
            .map(Sweep::block)
            .sum()
    })
}
