use recant_mir::eval::eval;
use recant_mir::ir::{BinOp, Expr, ShiftOp};
use recant_opt::egraph::{Facts, Guard, Id, Node};
use recant_opt::pattern::Build;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, Default)]
pub struct RefGraph {
    parent: Vec<Id>,
    nodes: Vec<Vec<Node>>,
    facts: Vec<Facts>,
    memo: HashMap<Node, Id>,
    size: usize,
    pub conflict: bool,
}

fn low(n: u32) -> u32 {
    match n {
        0 => 0,
        n => u32::MAX >> (32 - n.min(32)),
    }
}

fn bin_word(op: BinOp, a: u32, b: u32) -> Option<u32> {
    let e = Expr::Bin(op, Box::new(Expr::Lit(a)), Box::new(Expr::Lit(b)));
    eval(&e, &|_| None)
}

fn tighter(a: Option<Guard>, b: Option<Guard>) -> Option<Guard> {
    match (a, b) {
        (Some(x), Some(y)) => Some(if y.keys.len() < x.keys.len() { y } else { x }),
        (x, y) => x.or(y),
    }
}

impl RefGraph {
    pub fn find(&self, mut a: Id) -> Id {
        while self.parent[a] != a {
            a = self.parent[a];
        }
        a
    }

    pub fn nodes(&self, a: Id) -> &[Node] {
        &self.nodes[self.find(a)]
    }

    pub fn facts(&self, a: Id) -> &Facts {
        &self.facts[self.find(a)]
    }

    pub fn classes(&self) -> Vec<Id> {
        (0..self.parent.len())
            .filter(|a| self.parent[*a] == *a)
            .collect()
    }

    pub fn size(&self) -> usize {
        self.size
    }

    fn canon(&self, n: &Node) -> Node {
        match n {
            Node::Lit(_) | Node::Val(_) => *n,
            Node::Bin(op, a, b) => Node::Bin(*op, self.find(*a), self.find(*b)),
            Node::Not(a) => Node::Not(self.find(*a)),
            Node::Shift(op, a, k) => Node::Shift(*op, self.find(*a), *k),
            Node::Wide(lane, args) => Node::Wide(*lane, args.map(|a| self.find(a))),
        }
    }

    fn make(&self, n: &Node) -> Facts {
        let f = |a: &Id| self.facts(*a).clone();
        let mut out = match n {
            Node::Lit(k) => Facts {
                word: Some(*k),
                ..Facts::default()
            },
            Node::Val(_) => Facts::default(),
            Node::Wide(lane, args) => {
                let e = |a: &Id| {
                    f(a).word
                        .map_or(Expr::Val(recant_mir::ir::Value(0)), Expr::Lit)
                };
                let e = Expr::Wide(*lane, Box::new(args.each_ref().map(e)));
                Facts {
                    word: eval(&e, &|_| None),
                    ..Facts::default()
                }
            }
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

    pub fn add(&mut self, n: Node) -> Id {
        let n = self.canon(&n);
        if let Some(a) = self.memo.get(&n) {
            return self.find(*a);
        }
        let id = self.parent.len();
        let facts = self.make(&n);
        self.parent.push(id);
        self.nodes.push(vec![n]);
        self.facts.push(facts.clone());
        self.memo.insert(n, id);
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

    pub fn rebuild(&mut self) {
        loop {
            let mut changed = false;
            self.memo.clear();
            for a in self.classes() {
                let mut seen = HashSet::new();
                let ns: Vec<Node> = self.nodes[a].iter().map(|n| self.canon(n)).collect();
                self.nodes[a] = ns.into_iter().filter(|n| seen.insert(*n)).collect();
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

impl Build for RefGraph {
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
