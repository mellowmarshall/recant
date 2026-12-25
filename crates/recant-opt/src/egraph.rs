//! The e-graph (issue #152): classes of R-MIR expressions proved equal,
//! with what is known of each class's word.
//!
//! A node is an operator on classes (`Node`); equal nodes are one
//! (hash-consing), so a subexpression read twice in one expression is one
//! class. [`EGraph::union`] joins two classes, and [`EGraph::rebuild`]
//! restores congruence: two nodes with the same operator on the same
//! classes are in one class.
//!
//! **What is known** of a class (`Facts`), each a fact about every word
//! the class can hold:
//!
//! - its *word*, when every node of some form gives one: constant folding,
//!   by `recant_mir::eval` (the interpreter's operators); a class with a
//!   word holds that literal too;
//! - its *zero bits*: the bits it never sets (`&` keeps either side's,
//!   `|` and `^` both sides', `+`, `-` the low bits both have, `*` the sum
//!   of the low zero bits, a compare and `!` all but bit 0, a shift moves
//!   them and fills with zeros);
//! - its *guard* `(g, K)`: the word is 0 unless class `g`'s word is in `K`.
//!   `(g == k)` and `(k == g)` give `(g, {k})`, `!g` gives `(g, {0})`; a
//!   product or `&` keeps a factor's guard, a shift its operand's; `^`,
//!   `|`, `+` and `-` of two words guarded by one `g` join the sets.
//!
//! Two classes are *disjoint* (`crate::pattern`'s `disjoint`) when every
//! bit is a zero bit of one of them, or when they are guarded by one class
//! with sets that do not meet (the lifter's `select` chains: at most one
//! term of `(c == 0) * a | (c == 1) * b | ...` is not 0).
//!
//! Facts only grow: on a union the zero bits are joined and the guard sets
//! met. Two different words in one class are a *conflict* (a rule is
//! wrong); the pass then keeps nothing from this e-graph.

mod facts;
mod index;
mod node_hash;

pub use facts::{Facts, Guard};
pub use index::OpIndex;

use crate::pattern::Build;
use node_hash::NodeHash;
use recant_mir::ir::{BinOp, Expr, Lane, ShiftOp, Value};
use std::collections::{HashMap, HashSet};

/// A class.
pub type Id = usize;

/// A node: an operator on classes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Node {
    /// A literal.
    Lit(u32),
    /// A value's word.
    Val(Value),
    /// `(a op b)`.
    Bin(BinOp, Id, Id),
    /// `!a`.
    Not(Id),
    /// A shift by a constant.
    Shift(ShiftOp, Id, u32),
    #[doc = "One lane of a 64-bit operation on two lane pairs."]
    Wide(Lane, [Id; 4]),
}

/// The e-graph.
#[derive(Clone, Debug, Default)]
pub struct EGraph {
    parent: Vec<Id>,
    nodes: Vec<Vec<Node>>,
    facts: Vec<Facts>,
    memo: HashMap<Node, Id, NodeHash>,
    size: usize,
    dirty: bool,
    /// Two different words were found in one class.
    pub conflict: bool,
}

fn find_in(parent: &[Id], mut a: Id) -> Id {
    while parent[a] != a {
        a = parent[a];
    }
    a
}

fn canon(parent: &[Id], n: Node) -> Node {
    match n {
        Node::Lit(_) | Node::Val(_) => n,
        Node::Bin(op, a, b) => Node::Bin(op, find_in(parent, a), find_in(parent, b)),
        Node::Not(a) => Node::Not(find_in(parent, a)),
        Node::Shift(op, a, k) => Node::Shift(op, find_in(parent, a), k),
        Node::Wide(lane, args) => Node::Wide(lane, args.map(|a| find_in(parent, a))),
    }
}

fn dedup(nodes: &mut Vec<Node>, seen: &mut HashSet<Node, NodeHash>) {
    if nodes.len() <= 1 {
        return;
    }
    if nodes.len() <= 8 {
        let mut kept = 0;
        for i in 0..nodes.len() {
            if !nodes[..kept].contains(&nodes[i]) {
                nodes[kept] = nodes[i];
                kept += 1;
            }
        }
        nodes.truncate(kept);
    } else {
        seen.clear();
        nodes.retain(|n| seen.insert(*n));
    }
}

impl EGraph {
    /// An empty e-graph.
    pub fn new() -> EGraph {
        EGraph::default()
    }

    /// The class `a` is in now.
    pub fn find(&self, a: Id) -> Id {
        find_in(&self.parent, a)
    }

    fn find_mut(&mut self, mut a: Id) -> Id {
        let root = self.find(a);
        while self.parent[a] != root {
            a = std::mem::replace(&mut self.parent[a], root);
        }
        root
    }

    /// The nodes of the class of `a`.
    pub fn nodes(&self, a: Id) -> &[Node] {
        &self.nodes[self.find(a)]
    }

    /// What is known of the class of `a`.
    pub fn facts(&self, a: Id) -> &Facts {
        &self.facts[self.find(a)]
    }

    /// The classes, ascending.
    pub fn classes(&self) -> Vec<Id> {
        self.roots().collect()
    }

    pub(crate) fn roots(&self) -> impl Iterator<Item = Id> + '_ {
        (0..self.parent.len()).filter(|a| self.parent[*a] == *a)
    }

    pub(crate) fn class_slots(&self) -> usize {
        self.parent.len()
    }

    /// The number of nodes added.
    pub fn size(&self) -> usize {
        self.size
    }

    /// The class of node `n` (added if new); a class whose word is known
    /// also holds its literal.
    pub fn add(&mut self, n: Node) -> Id {
        let n = canon(&self.parent, n);
        if let Some(&a) = self.memo.get(&n) {
            return self.find_mut(a);
        }
        let id = self.parent.len();
        let facts = facts::make(&self.parent, &self.facts, &n);
        let word = facts.word;
        self.parent.push(id);
        self.nodes.push(vec![n]);
        self.facts.push(facts);
        self.memo.insert(n, id);
        self.size += 1;
        match word {
            Some(w) if n != Node::Lit(w) => {
                let l = self.add(Node::Lit(w));
                self.union(id, l);
                self.find_mut(id)
            }
            _ => id,
        }
    }

    /// The class of expression `e`.
    pub fn add_expr(&mut self, e: &Expr) -> Id {
        let n = match e {
            Expr::Lit(k) => Node::Lit(*k),
            Expr::Val(v) => Node::Val(*v),
            Expr::Bin(op, a, b) => {
                let (a, b) = (self.add_expr(a), self.add_expr(b));
                Node::Bin(*op, a, b)
            }
            Expr::Not(a) => Node::Not(self.add_expr(a)),
            Expr::Shift(op, a, k) => Node::Shift(*op, self.add_expr(a), *k),
            Expr::Wide(lane, args) => Node::Wide(*lane, args.each_ref().map(|a| self.add_expr(a))),
        };
        self.add(n)
    }

    /// Join the classes of `a` and `b`; `false` if they were one.
    pub fn union(&mut self, a: Id, b: Id) -> bool {
        let (mut a, mut b) = (self.find_mut(a), self.find_mut(b));
        if a == b {
            return false;
        }
        if self.nodes[a].len() < self.nodes[b].len() {
            std::mem::swap(&mut a, &mut b);
        }
        self.parent[b] = a;
        let moved = std::mem::take(&mut self.nodes[b]);
        self.nodes[a].extend(moved);
        let (into, from) = if a < b {
            let (lo, hi) = self.facts.split_at_mut(b);
            (&mut lo[a], &hi[0])
        } else {
            let (lo, hi) = self.facts.split_at_mut(a);
            (&mut hi[0], &lo[b])
        };
        facts::merge(&self.parent, &mut self.conflict, into, from);
        self.dirty = true;
        true
    }

    /// Restore congruence and the facts after unions: repeated until
    /// nothing changes (facts only grow, so it ends).
    pub fn rebuild(&mut self) {
        if !self.dirty {
            return;
        }
        let (mut classes, mut seen, mut work) = (Vec::new(), HashSet::default(), Vec::new());
        loop {
            let mut changed = false;
            for a in 0..self.parent.len() {
                self.find_mut(a);
            }
            classes.clear();
            classes.extend(self.roots());
            self.memo.clear();
            for &a in &classes {
                let nodes = &mut self.nodes[a];
                for n in nodes.iter_mut() {
                    *n = canon(&self.parent, *n);
                }
                dedup(nodes, &mut seen);
            }
            for &a in &classes {
                work.clear();
                work.extend_from_slice(self.nodes(a));
                for &n in &work {
                    let n = canon(&self.parent, n);
                    match self.memo.get(&n) {
                        Some(&b) => changed |= self.union(a, b),
                        None => {
                            self.memo.insert(n, a);
                        }
                    }
                }
            }
            if changed {
                classes.clear();
                classes.extend(self.roots());
            }
            for &a in &classes {
                let mut f = self.facts[a].clone();
                for n in &self.nodes[a] {
                    let m = facts::make(&self.parent, &self.facts, n);
                    facts::merge(&self.parent, &mut self.conflict, &mut f, &m);
                }
                if let Some(g) = &mut f.guard {
                    g.on = self.find(g.on);
                }
                if f != self.facts[a] {
                    self.facts[a] = f;
                    changed = true;
                }
                if let Some(w) = self.facts[a].word
                    && !self.nodes[a].contains(&Node::Lit(w))
                {
                    let l = self.add(Node::Lit(w));
                    changed |= self.union(a, l);
                }
            }
            if !changed {
                self.dirty = false;
                return;
            }
        }
    }

    /// Do the words of `a` and `b` never both set one bit?
    pub fn disjoint(&self, a: Id, b: Id) -> bool {
        facts::disjoint(&self.parent, &self.facts, a, b)
    }
}

impl Build for EGraph {
    type T = Id;
    fn lit(&mut self, k: u32) -> Id {
        self.add(Node::Lit(k))
    }
    fn bin(&mut self, op: BinOp, a: Id, b: Id) -> Id {
        self.add(Node::Bin(op, a, b))
    }
    fn not(&mut self, a: Id) -> Id {
        self.add(Node::Not(a))
    }
    fn shift(&mut self, op: ShiftOp, a: Id, k: u32) -> Id {
        self.add(Node::Shift(op, a, k))
    }
}
