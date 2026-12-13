use crate::egraph::{EGraph, Id, Node};
use crate::pattern::{Cond, Pat, Rule, konst};

/// A match: the classes of the variables, the words of the parameters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Subst {
    /// The class of each variable.
    pub vars: Vec<Option<Id>>,
    /// The word of each parameter.
    pub params: Vec<Option<u32>>,
}

pub(super) trait Slots: Clone {
    fn empty(r: &Rule) -> Self;
    fn var(&self, i: usize) -> Option<Id>;
    fn param(&self, i: usize) -> Option<u32>;
    fn set_var(&mut self, i: usize, a: Id);
    fn set_param(&mut self, i: usize, w: u32);
    fn with<R>(&self, f: impl FnOnce(&[Option<Id>], &[Option<u32>]) -> R) -> R;
}

impl Slots for Subst {
    fn empty(r: &Rule) -> Subst {
        Subst {
            vars: vec![None; r.vars.len()],
            params: vec![None; r.params.len()],
        }
    }
    fn var(&self, i: usize) -> Option<Id> {
        self.vars[i]
    }
    fn param(&self, i: usize) -> Option<u32> {
        self.params[i]
    }
    fn set_var(&mut self, i: usize, a: Id) {
        self.vars[i] = Some(a);
    }
    fn set_param(&mut self, i: usize, w: u32) {
        self.params[i] = Some(w);
    }
    fn with<R>(&self, f: impl FnOnce(&[Option<Id>], &[Option<u32>]) -> R) -> R {
        f(&self.vars, &self.params)
    }
}

const SLOTS: usize = 4;

#[derive(Clone, Copy)]
pub(super) struct Inline {
    vars: [Id; SLOTS],
    params: [u32; SLOTS],
    bound: u8,
}

impl Inline {
    pub(super) fn fits(r: &Rule) -> bool {
        r.vars.len() <= SLOTS && r.params.len() <= SLOTS
    }
}

impl Slots for Inline {
    fn empty(_: &Rule) -> Inline {
        Inline {
            vars: [0; SLOTS],
            params: [0; SLOTS],
            bound: 0,
        }
    }
    fn var(&self, i: usize) -> Option<Id> {
        (self.bound & (1 << i) != 0).then_some(self.vars[i])
    }
    fn param(&self, i: usize) -> Option<u32> {
        (self.bound & (1 << (SLOTS + i)) != 0).then_some(self.params[i])
    }
    fn set_var(&mut self, i: usize, a: Id) {
        self.vars[i] = a;
        self.bound |= 1 << i;
    }
    fn set_param(&mut self, i: usize, w: u32) {
        self.params[i] = w;
        self.bound |= 1 << (SLOTS + i);
    }
    fn with<R>(&self, f: impl FnOnce(&[Option<Id>], &[Option<u32>]) -> R) -> R {
        let vars: [Option<Id>; SLOTS] = std::array::from_fn(|i| self.var(i));
        let params: [Option<u32>; SLOTS] = std::array::from_fn(|i| self.param(i));
        f(&vars, &params)
    }
}

fn bind_var<S: Slots>(s: &mut S, i: usize, a: Id, g: &EGraph) -> bool {
    match s.var(i) {
        Some(b) => g.find(b) == g.find(a),
        None => {
            s.set_var(i, a);
            true
        }
    }
}

fn bind_param<S: Slots>(s: &mut S, i: usize, w: u32) -> bool {
    match s.param(i) {
        Some(v) => v == w,
        None => {
            s.set_param(i, w);
            true
        }
    }
}

fn matches<S: Slots>(
    g: &EGraph,
    p: &Pat,
    a: Id,
    s: &S,
    out: &mut Vec<S>,
    cap: usize,
    pool: &mut Vec<Vec<S>>,
) {
    if out.len() >= cap {
        return;
    }
    match p {
        Pat::Var(i) => {
            let mut s = s.clone();
            if bind_var(&mut s, *i, a, g) {
                out.push(s);
            }
        }
        Pat::Param(i) => {
            if let Some(w) = g.facts(a).word {
                let mut s = s.clone();
                if bind_param(&mut s, *i, w) {
                    out.push(s);
                }
            }
        }
        Pat::Lit(k) => {
            if g.facts(a).word == Some(*k) {
                out.push(s.clone());
            }
        }
        Pat::Bin(op, pa, pb) => {
            for n in g.nodes(a) {
                if let Node::Bin(o, x, y) = n
                    && o == op
                    && out.len() < cap
                {
                    let mut left = pool.pop().unwrap_or_default();
                    matches(g, pa, *x, s, &mut left, cap, pool);
                    for t in left.drain(..) {
                        matches(g, pb, *y, &t, out, cap, pool);
                    }
                    pool.push(left);
                }
            }
        }
        Pat::Not(pa) => {
            for n in g.nodes(a) {
                if let Node::Not(x) = n {
                    matches(g, pa, *x, s, out, cap, pool);
                }
            }
        }
        Pat::Shift(op, pa, pk) => {
            for n in g.nodes(a) {
                if let Node::Shift(o, x, k) = n
                    && o == op
                {
                    let mut t = s.clone();
                    let ok = match &**pk {
                        Pat::Param(i) => bind_param(&mut t, *i, *k),
                        Pat::Lit(l) => l == k,
                        _ => false,
                    };
                    if ok {
                        matches(g, pa, *x, &t, out, cap, pool);
                    }
                }
            }
        }
        Pat::Ctz(_) => {}
    }
}

fn conds_hold(g: &EGraph, r: &Rule, vars: &[Option<Id>], params: &[Option<u32>]) -> bool {
    r.conds.iter().all(|c| match c {
        Cond::Holds(p) => konst(p, params).is_some_and(|w| w != 0),
        Cond::Disjoint(i, j) => match (vars[*i], vars[*j]) {
            (Some(a), Some(b)) => g.disjoint(a, b),
            _ => false,
        },
    })
}

/// Do `r`'s conditions hold for match `s`?
pub fn holds(g: &EGraph, r: &Rule, s: &Subst) -> bool {
    conds_hold(g, r, &s.vars, &s.params)
}

pub(super) fn each_match<S: Slots>(
    g: &EGraph,
    r: &Rule,
    classes: &[Id],
    cap: usize,
    mut keep: impl FnMut(Id, S),
) -> usize {
    let (empty, mut found, mut pool) = (S::empty(r), Vec::new(), Vec::new());
    let mut seen = 0;
    for &a in classes {
        if seen == cap {
            break;
        }
        matches(g, &r.lhs, a, &empty, &mut found, cap - seen, &mut pool);
        seen += found.len();
        for s in found.drain(..) {
            if r.conds.is_empty() || s.with(|vars, params| conds_hold(g, r, vars, params)) {
                keep(a, s);
            }
        }
    }
    seen
}
