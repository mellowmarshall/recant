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
        Expr::Wide(_, args) => 1 + args.iter().map(size).sum::<usize>(),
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
        Node::Wide(lane, args) => {
            let [a0, a1, b0, b1] = args;
            Expr::Wide(*lane, Box::new([*of(a0)?, *of(a1)?, *of(b0)?, *of(b1)?]))
        }
    })
}

fn term_from_vec(
    g: &EGraph,
    best: &[Option<(u32, usize, Expr)>],
    n: &Node,
) -> Option<(Expr, usize)> {
    Some(match n {
        Node::Lit(k) => (Expr::Lit(*k), 1),
        Node::Val(v) => (Expr::Val(*v), 1),
        Node::Bin(op, a, b) => {
            let ba = best[g.find(*a)].as_ref()?;
            let bb = best[g.find(*b)].as_ref()?;
            match (*op, &bb.2) {
                (BinOp::Shl, Expr::Lit(k)) => (
                    Expr::Shift(ShiftOp::Left, Box::new(ba.2.clone()), *k),
                    1 + ba.1,
                ),
                (BinOp::Shr, Expr::Lit(k)) => (
                    Expr::Shift(ShiftOp::Right, Box::new(ba.2.clone()), *k),
                    1 + ba.1,
                ),
                _ => (
                    Expr::Bin(*op, Box::new(ba.2.clone()), Box::new(bb.2.clone())),
                    1 + ba.1 + bb.1,
                ),
            }
        }
        Node::Not(a) => {
            let ba = best[g.find(*a)].as_ref()?;
            (Expr::Not(Box::new(ba.2.clone())), 1 + ba.1)
        }
        Node::Shift(op, a, k) => {
            let ba = best[g.find(*a)].as_ref()?;
            (Expr::Shift(*op, Box::new(ba.2.clone()), *k), 1 + ba.1)
        }
        Node::Wide(lane, args) => {
            let [a0, a1, b0, b1] = args.map(|a| best[g.find(a)].as_ref());
            let (a0, a1, b0, b1) = (a0?, a1?, b0?, b1?);
            let size = 1 + a0.1 + a1.1 + b0.1 + b1.1;
            let args = [a0, a1, b0, b1].map(|b| b.2.clone());
            (Expr::Wide(*lane, Box::new(args)), size)
        }
    })
}

fn cheapest_vec(g: &EGraph, cap: u32) -> Vec<Option<(u32, usize, Expr)>> {
    let slots = g.class_slots();
    let mut best: Vec<Option<(u32, usize, Expr)>> = vec![None; slots];
    let mut changed_at: Vec<u32> = vec![0; slots];
    let mut prev_visit: Vec<u32> = vec![0; slots];
    let classes = g.classes();
    let mut tick = 1u32;
    let mut pass = 0u32;
    let fresh = |e: &Expr| {
        cost::update_with_cap(cap, UpdateOp::Xor, e).min(cost::update_with_cap(
            cap,
            UpdateOp::Add,
            e,
        ))
    };
    loop {
        let mut changed = false;
        for &a in &classes {
            let start_tick = tick;
            let last_seen = prev_visit[a];
            for n in g.nodes(a) {
                if pass > 0 {
                    let dirty = match n {
                        Node::Lit(_) | Node::Val(_) => false,
                        Node::Bin(_, x, y) => {
                            let (cx, cy) = (g.find(*x), g.find(*y));
                            best[cx].is_some()
                                && best[cy].is_some()
                                && (changed_at[cx] > last_seen || changed_at[cy] > last_seen)
                        }
                        Node::Not(x) | Node::Shift(_, x, _) => {
                            let cx = g.find(*x);
                            best[cx].is_some() && changed_at[cx] > last_seen
                        }
                        Node::Wide(_, args) => {
                            let cs = args.map(|x| g.find(x));
                            cs.iter().all(|c| best[*c].is_some())
                                && cs.iter().any(|c| changed_at[*c] > last_seen)
                        }
                    };
                    if !dirty {
                        continue;
                    }
                }
                let Some((t, sz)) = term_from_vec(g, &best, n) else {
                    continue;
                };
                let k = (fresh(&t), sz);
                if best[a].as_ref().is_none_or(|b| k < (b.0, b.1)) {
                    best[a] = Some((k.0, k.1, t));
                    tick += 1;
                    changed_at[a] = tick;
                    changed = true;
                }
            }
            prev_visit[a] = start_tick;
        }
        if !changed {
            return best;
        }
        pass += 1;
    }
}

/// The cheapest term of every class of `g`, in a module of `vars` store
/// variables.
pub fn cheapest(g: &EGraph, vars: usize) -> Best {
    let cap = cost::update_cap(vars);
    let table = cheapest_vec(g, cap);
    let mut out = Best::new();
    for (id, entry) in table.into_iter().enumerate() {
        if let Some(v) = entry {
            out.insert(id, v);
        }
    }
    out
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
    let cap = cost::update_cap(vars);
    let best = cheapest_vec(g, cap);
    let cost = |e: &Expr, sz: usize| (cost::update_with_cap(cap, op, e), sz);
    let mut top = cost(old, size(old));
    let mut out = None;
    for n in g.nodes(root) {
        if let Some((t, sz)) = term_from_vec(g, &best, n) {
            let k = cost(&t, sz);
            if k.0 < top.0 || (k.0 == top.0 && out.is_some() && k.1 < top.1) {
                top = k;
                out = Some(Choice::Operand(t));
            }
        }
    }
    out
}
