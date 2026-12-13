use crate::egraph_ref::RefGraph;
use recant_mir::eval::eval;
use recant_mir::ir::Expr;
use recant_opt::egraph::{Id, Node};
use recant_opt::pattern::{Build, Cond, Pat, Rule};
use recant_opt::saturate::{Bounds, Stop, Subst};

fn konst(p: &Pat, params: &[Option<u32>]) -> Option<u32> {
    let none = |_| None;
    Some(match p {
        Pat::Var(_) => return None,
        Pat::Param(i) => params.get(*i).copied().flatten()?,
        Pat::Lit(k) => *k,
        Pat::Bin(op, a, b) => {
            let (a, b) = (konst(a, params)?, konst(b, params)?);
            eval(
                &Expr::Bin(*op, Box::new(Expr::Lit(a)), Box::new(Expr::Lit(b))),
                &none,
            )?
        }
        Pat::Not(a) => eval(&Expr::Not(Box::new(Expr::Lit(konst(a, params)?))), &none)?,
        Pat::Shift(op, a, k) => {
            let (a, k) = (konst(a, params)?, konst(k, params)?);
            eval(&Expr::Shift(*op, Box::new(Expr::Lit(a)), k), &none)?
        }
        Pat::Ctz(a) => konst(a, params)?.trailing_zeros(),
    })
}

fn build<B: Build>(
    p: &Pat,
    vars: &[Option<B::T>],
    params: &[Option<u32>],
    b: &mut B,
) -> Option<B::T> {
    if !p.has_var() {
        return Some(b.lit(konst(p, params)?));
    }
    Some(match p {
        Pat::Var(i) => vars.get(*i).cloned().flatten()?,
        Pat::Bin(op, x, y) => {
            let (x, y) = (build(x, vars, params, b)?, build(y, vars, params, b)?);
            b.bin(*op, x, y)
        }
        Pat::Not(x) => {
            let x = build(x, vars, params, b)?;
            b.not(x)
        }
        Pat::Shift(op, x, k) => {
            let x = build(x, vars, params, b)?;
            b.shift(*op, x, konst(k, params)?)
        }
        Pat::Param(_) | Pat::Lit(_) | Pat::Ctz(_) => return None,
    })
}

fn bind<T: Copy + PartialEq>(
    slot: &mut [Option<T>],
    i: usize,
    v: T,
    eq: impl Fn(T, T) -> bool,
) -> bool {
    match slot[i] {
        Some(w) => eq(w, v),
        None => {
            slot[i] = Some(v);
            true
        }
    }
}

fn matches(g: &RefGraph, p: &Pat, a: Id, s: Subst, out: &mut Vec<Subst>, cap: usize) {
    if out.len() >= cap {
        return;
    }
    let word = g.facts(a).word;
    match p {
        Pat::Var(i) => {
            let mut s = s;
            if bind(&mut s.vars, *i, a, |x, y| g.find(x) == g.find(y)) {
                out.push(s);
            }
        }
        Pat::Param(i) => {
            let mut s = s;
            if let Some(w) = word
                && bind(&mut s.params, *i, w, |x, y| x == y)
            {
                out.push(s);
            }
        }
        Pat::Lit(k) => {
            if word == Some(*k) {
                out.push(s);
            }
        }
        Pat::Bin(op, pa, pb) => {
            for n in g.nodes(a) {
                if let Node::Bin(o, x, y) = n
                    && o == op
                {
                    let mut left = Vec::new();
                    matches(g, pa, *x, s.clone(), &mut left, cap);
                    for t in left {
                        matches(g, pb, *y, t, out, cap);
                    }
                }
            }
        }
        Pat::Not(pa) => {
            for n in g.nodes(a) {
                if let Node::Not(x) = n {
                    matches(g, pa, *x, s.clone(), out, cap);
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
                        Pat::Param(i) => bind(&mut t.params, *i, *k, |x, y| x == y),
                        Pat::Lit(l) => l == k,
                        _ => false,
                    };
                    if ok {
                        matches(g, pa, *x, t, out, cap);
                    }
                }
            }
        }
        Pat::Ctz(_) => {}
    }
}

fn holds(g: &RefGraph, r: &Rule, s: &Subst) -> bool {
    r.conds.iter().all(|c| match c {
        Cond::Holds(p) => konst(p, &s.params).is_some_and(|w| w != 0),
        Cond::Disjoint(i, j) => match (s.vars[*i], s.vars[*j]) {
            (Some(a), Some(b)) => g.disjoint(a, b),
            _ => false,
        },
    })
}

pub fn search(g: &RefGraph, r: &Rule, cap: usize) -> Vec<(Id, Subst)> {
    counted(g, r, cap).1
}

fn counted(g: &RefGraph, r: &Rule, cap: usize) -> (usize, Vec<(Id, Subst)>) {
    let empty = Subst {
        vars: vec![None; r.vars.len()],
        params: vec![None; r.params.len()],
    };
    let (mut out, mut seen) = (Vec::new(), 0);
    for a in g.classes() {
        let mut found = Vec::new();
        matches(g, &r.lhs, a, empty.clone(), &mut found, cap - seen);
        seen += found.len();
        out.extend(found.into_iter().filter(|s| holds(g, r, s)).map(|s| (a, s)));
        if seen == cap {
            break;
        }
    }
    (seen, out)
}

pub fn saturate_within(g: &mut RefGraph, rules: &[Rule], b: &Bounds) -> Stop {
    let (start, mut found) = (g.size(), 0);
    let stop = rounds(g, rules, b, &mut found);
    let added = g.size().saturating_sub(start);
    recant_meter::charge(recant_meter::Unit::Egraph, (added + found) as u64);
    stop
}

fn rounds(g: &mut RefGraph, rules: &[Rule], b: &Bounds, matched: &mut usize) -> Stop {
    g.rebuild();
    for _ in 0..b.iters {
        if g.conflict {
            return Stop::Conflict;
        }
        let mut found: Vec<(usize, Id, Subst)> = Vec::new();
        let mut left = b.matches;
        for (k, r) in rules.iter().enumerate() {
            let (seen, ms) = counted(g, r, left);
            left -= seen;
            *matched += seen;
            found.extend(ms.into_iter().map(|(a, s)| (k, a, s)));
            if left == 0 {
                break;
            }
        }
        let (size, mut changed) = (g.size(), false);
        for (k, a, s) in found {
            if g.size() >= b.nodes {
                g.rebuild();
                return if g.conflict {
                    Stop::Conflict
                } else {
                    Stop::Nodes
                };
            }
            if let Some(n) = build(&rules[k].rhs, &s.vars, &s.params, g) {
                changed |= g.union(a, n);
            }
        }
        g.rebuild();
        if left == 0 {
            return if g.conflict {
                Stop::Conflict
            } else {
                Stop::Matches
            };
        }
        if !changed && g.size() == size {
            return if g.conflict {
                Stop::Conflict
            } else {
                Stop::Saturated
            };
        }
    }
    if g.conflict {
        Stop::Conflict
    } else {
        Stop::Iterations
    }
}
