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

use crate::pattern::Build;
use recant_mir::eval::eval;
use recant_mir::ir::{BinOp, Expr, ShiftOp, Value};
use std::collections::{HashMap, HashSet};

/// A class.
pub type Id = usize;

/// A node: an operator on classes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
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
}

/// The class `g` a word is 0 unless `g`'s word is in `keys`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guard {
    /// The class.
    pub on: Id,
    /// The words, ascending.
    pub keys: Vec<u32>,
}

/// What is known of a class's word.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// The word, when it is known.
    pub word: Option<u32>,
    /// The bits it never sets.
    pub zeros: u32,
    /// Its guard.
    pub guard: Option<Guard>,
}

/// The e-graph.
#[derive(Clone, Debug, Default)]
pub struct EGraph {
    parent: Vec<Id>,
    nodes: Vec<Vec<Node>>,
    facts: Vec<Facts>,
    memo: HashMap<Node, Id>,
    size: usize,
    /// Two different words were found in one class.
    pub conflict: bool,
}

/// `n` low bits set.
fn low(n: u32) -> u32 {
    match n {
        0 => 0,
        n => u32::MAX >> (32 - n.min(32)),
    }
}

/// The word of `op` on two words (`recant_mir::eval`).
fn bin_word(op: BinOp, a: u32, b: u32) -> Option<u32> {
    let e = Expr::Bin(op, Box::new(Expr::Lit(a)), Box::new(Expr::Lit(b)));
    eval(&e, &|_| None)
}

/// The smaller of two guards (either is true).
fn tighter(a: Option<Guard>, b: Option<Guard>) -> Option<Guard> {
    match (a, b) {
        (Some(x), Some(y)) => Some(if y.keys.len() < x.keys.len() { y } else { x }),
        (x, y) => x.or(y),
    }
}

impl EGraph {
    /// An empty e-graph.
    pub fn new() -> EGraph {
        EGraph::default()
    }

    /// The class `a` is in now.
    pub fn find(&self, mut a: Id) -> Id {
        while self.parent[a] != a {
            a = self.parent[a];
        }
        a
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
        (0..self.parent.len())
            .filter(|a| self.parent[*a] == *a)
            .collect()
    }

    pub(crate) fn class_slots(&self) -> usize {
        self.parent.len()
    }

    /// The number of nodes added.
    pub fn size(&self) -> usize {
        self.size
    }

    fn canon(&self, n: &Node) -> Node {
        match n {
            Node::Lit(_) | Node::Val(_) => n.clone(),
            Node::Bin(op, a, b) => Node::Bin(*op, self.find(*a), self.find(*b)),
            Node::Not(a) => Node::Not(self.find(*a)),
            Node::Shift(op, a, k) => Node::Shift(*op, self.find(*a), *k),
        }
    }

    /// The facts node `n` gives, from its operands' facts.
    fn make(&self, n: &Node) -> Facts {
        let f = |a: &Id| self.facts(*a).clone();
        let mut out = match n {
            Node::Lit(k) => Facts {
                word: Some(*k),
                ..Facts::default()
            },
            Node::Val(_) => Facts::default(),
            Node::Bin(op, a, b) => {
                let (fa, fb) = (f(a), f(b));
                let both = |g: &Option<Guard>, h: &Option<Guard>| match (g, h) {
                    (Some(x), Some(y)) if self.find(x.on) == self.find(y.on) => {
                        let mut keys = [x.keys.clone(), y.keys.clone()].concat();
                        keys.sort_unstable();
                        keys.dedup();
                        Some(Guard { on: x.on, keys })
                    }
                    _ => None,
                };
                let ones = |z: u32| z.trailing_ones();
                let (zeros, guard) = match op {
                    BinOp::And => (fa.zeros | fb.zeros, tighter(fa.guard, fb.guard)),
                    BinOp::Mul => (
                        low(ones(fa.zeros) + ones(fb.zeros)),
                        tighter(fa.guard, fb.guard),
                    ),
                    BinOp::Or | BinOp::Xor => (fa.zeros & fb.zeros, both(&fa.guard, &fb.guard)),
                    BinOp::Add | BinOp::Sub => {
                        (low(ones(fa.zeros & fb.zeros)), both(&fa.guard, &fb.guard))
                    }
                    BinOp::Eq => {
                        let on = |g: &Id, k: u32| Guard {
                            on: self.find(*g),
                            keys: vec![k],
                        };
                        let g = match (fa.word, fb.word) {
                            (_, Some(k)) => Some(on(a, k)),
                            (Some(k), None) => Some(on(b, k)),
                            (None, None) => None,
                        };
                        (!1, g)
                    }
                    BinOp::Lt => (!1, None),
                    _ => (0, None),
                };
                Facts {
                    word: fa.word.zip(fb.word).and_then(|(x, y)| bin_word(*op, x, y)),
                    zeros,
                    guard,
                }
            }
            Node::Not(a) => Facts {
                word: f(a).word.map(|w| u32::from(w == 0)),
                zeros: !1,
                guard: Some(Guard {
                    on: self.find(*a),
                    keys: vec![0],
                }),
            },
            Node::Shift(op, a, k) => {
                let fa = f(a);
                let e = |w: u32| Expr::Shift(*op, Box::new(Expr::Lit(w)), *k);
                let zeros = match (op, *k >= 32) {
                    (_, true) => u32::MAX,
                    (ShiftOp::Left, false) => (fa.zeros << k) | low(*k),
                    (ShiftOp::Right, false) => (fa.zeros >> k) | !(u32::MAX >> k),
                };
                Facts {
                    word: fa.word.and_then(|w| eval(&e(w), &|_| None)),
                    zeros,
                    guard: fa.guard,
                }
            }
        };
        if let Some(w) = out.word {
            out.zeros = !w;
            out.guard = None;
        }
        out
    }

    /// `a` joined with `b` (both true of one class); notes a conflict.
    fn merge(&mut self, a: &Facts, b: &Facts) -> Facts {
        if let (Some(x), Some(y)) = (a.word, b.word)
            && x != y
        {
            self.conflict = true;
        }
        let guard = match (&a.guard, &b.guard) {
            (Some(x), Some(y)) if self.find(x.on) == self.find(y.on) => {
                let keys: Vec<u32> = x
                    .keys
                    .iter()
                    .filter(|k| y.keys.contains(k))
                    .copied()
                    .collect();
                Some(Guard {
                    on: self.find(x.on),
                    keys,
                })
            }
            (x, y) => tighter(x.clone(), y.clone()),
        };
        Facts {
            word: a.word.or(b.word),
            zeros: a.zeros | b.zeros,
            guard,
        }
    }

    /// The class of node `n` (added if new); a class whose word is known
    /// also holds its literal.
    pub fn add(&mut self, n: Node) -> Id {
        let n = self.canon(&n);
        if let Some(a) = self.memo.get(&n) {
            return self.find(*a);
        }
        let id = self.parent.len();
        let facts = self.make(&n);
        self.parent.push(id);
        self.nodes.push(vec![n.clone()]);
        self.facts.push(facts.clone());
        self.memo.insert(n.clone(), id);
        self.size += 1;
        match (facts.word, &n) {
            (Some(w), n) if *n != Node::Lit(w) => {
                let l = self.add(Node::Lit(w));
                self.union(id, l);
                self.find(id)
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
        };
        self.add(n)
    }

    /// Join the classes of `a` and `b`; `false` if they were one.
    pub fn union(&mut self, a: Id, b: Id) -> bool {
        let (mut a, mut b) = (self.find(a), self.find(b));
        if a == b {
            return false;
        }
        if self.nodes[a].len() < self.nodes[b].len() {
            std::mem::swap(&mut a, &mut b);
        }
        self.parent[b] = a;
        let moved = std::mem::take(&mut self.nodes[b]);
        self.nodes[a].extend(moved);
        let (fa, fb) = (self.facts[a].clone(), self.facts[b].clone());
        self.facts[a] = self.merge(&fa, &fb);
        true
    }

    /// Restore congruence and the facts after unions: repeated until
    /// nothing changes (facts only grow, so it ends).
    pub fn rebuild(&mut self) {
        loop {
            let mut changed = false;
            self.memo.clear();
            for a in self.classes() {
                let mut seen = HashSet::new();
                let ns: Vec<Node> = self.nodes[a].iter().map(|n| self.canon(n)).collect();
                self.nodes[a] = ns.into_iter().filter(|n| seen.insert(n.clone())).collect();
            }
            for a in self.classes() {
                for n in self.nodes[self.find(a)].clone() {
                    let n = self.canon(&n);
                    match self.memo.get(&n).copied() {
                        Some(b) => changed |= self.union(a, b),
                        None => {
                            self.memo.insert(n, a);
                        }
                    }
                }
            }
            for a in self.classes() {
                let mut f = self.facts[a].clone();
                for n in self.nodes[a].clone() {
                    let m = self.make(&n);
                    f = self.merge(&f, &m);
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
                return;
            }
        }
    }

    /// Do the words of `a` and `b` never both set one bit?
    pub fn disjoint(&self, a: Id, b: Id) -> bool {
        let (fa, fb) = (self.facts(a), self.facts(b));
        if fa.zeros | fb.zeros == u32::MAX {
            return true;
        }
        match (&fa.guard, &fb.guard) {
            (Some(x), Some(y)) => {
                self.find(x.on) == self.find(y.on) && !x.keys.iter().any(|k| y.keys.contains(k))
            }
            _ => false,
        }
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
