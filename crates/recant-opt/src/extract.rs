//! Extraction (issue #152): the cheapest expression of a saturated
//! e-graph's root class, as the operand of an update, by the backend's
//! own selection (`crate::cost::update`), so no instruction count is
//! written here.
//!
//! Each class gets the cheapest term of its nodes, each node built from
//! its operands' cheapest terms; a term's cost is what the backend selects
//! to compute it into a register that holds 0 (the cheaper of `^=` and
//! `+=`). This is repeated until no class gets cheaper (costs only fall,
//! so it ends). The root is chosen the same way, by the cost of the update
//! itself. The selection's cost is not a sum over nodes (a temporary is
//! uncomputed, so nesting costs more), so the choice is not always the
//! cheapest term in the class; the module's real cost decides what is
//! kept (`crate::updates`). Ties go to the smaller term.

use crate::cost;
use crate::egraph::{EGraph, Id, Node};
use recant_mir::eval::apply;
use recant_mir::ir::{BinOp, Expr, ShiftOp, UpdateOp};
use std::collections::HashMap;

/// What extraction gives for an update `x op= e`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    /// A cheaper operand.
    Operand(Expr),
    /// The operand's word is one that leaves `x` as it is: the update can
    /// go.
    Drop,
}

/// The number of nodes of `e`.
pub fn size(e: &Expr) -> usize {
    match e {
        Expr::Lit(_) | Expr::Val(_) => 1,
        Expr::Bin(_, a, b) => 1 + size(a) + size(b),
        Expr::Not(a) | Expr::Shift(_, a, _) => 1 + size(a),
    }
}

/// The cheapest terms found: per class, its cost, size and term.
pub type Best = HashMap<Id, (u32, usize, Expr)>;

/// The term of node `n` from its operands' cheapest terms in `best`.
pub fn term(g: &EGraph, best: &Best, n: &Node) -> Option<Expr> {
    let of = |a: &Id| best.get(&g.find(*a)).map(|b| Box::new(b.2.clone()));
    Some(match n {
        Node::Lit(k) => Expr::Lit(*k),
        Node::Val(v) => Expr::Val(*v),
        Node::Bin(op, a, b) => {
            let (a, b) = (of(a)?, of(b)?);
            match (*op, b.as_ref()) {
                (BinOp::Shl, Expr::Lit(k)) => Expr::Shift(ShiftOp::Left, a, *k),
                (BinOp::Shr, Expr::Lit(k)) => Expr::Shift(ShiftOp::Right, a, *k),
                _ => Expr::Bin(*op, a, b),
            }
        }
        Node::Not(a) => Expr::Not(of(a)?),
        Node::Shift(op, a, k) => Expr::Shift(*op, of(a)?, *k),
    })
}

/// The cheapest term of every class of `g`, in a module of `vars` store
/// variables.
pub fn cheapest(g: &EGraph, vars: usize) -> Best {
    let mut best = Best::new();
    let fresh =
        |e: &Expr| cost::update(vars, UpdateOp::Xor, e).min(cost::update(vars, UpdateOp::Add, e));
    loop {
        let mut changed = false;
        for a in g.classes() {
            for n in g.nodes(a) {
                let Some(t) = term(g, &best, n) else {
                    continue;
                };
                let k = (fresh(&t), size(&t));
                if best.get(&a).is_none_or(|b| k < (b.0, b.1)) {
                    best.insert(a, (k.0, k.1, t));
                    changed = true;
                }
            }
        }
        if !changed {
            return best;
        }
    }
}

/// The best operand for the update `x op= old` from the class `root` of
/// `g` (which holds `old`), in a module of `vars` store variables: `Drop`
/// when the class's word leaves `x` as it is (`op` with it maps 1 to 1,
/// which for `+= -= ^=` is 0 and for the rotations a multiple of 32);
/// else the cheapest operand when it costs less than `old`; else `None`.
pub fn best(g: &EGraph, root: Id, vars: usize, op: UpdateOp, old: &Expr) -> Option<Choice> {
    if let Some(w) = g.facts(root).word
        && apply(op, 1, w) == 1
    {
        return Some(Choice::Drop);
    }
    let best = cheapest(g, vars);
    let cost = |e: &Expr| (cost::update(vars, op, e), size(e));
    let mut top = cost(old);
    let mut out = None;
    for n in g.nodes(root) {
        if let Some(t) = term(g, &best, n) {
            let k = cost(&t);
            if k.0 < top.0 || (k.0 == top.0 && out.is_some() && k.1 < top.1) {
                top = k;
                out = Some(Choice::Operand(t));
            }
        }
    }
    out
}
