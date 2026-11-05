//! Equality saturation (issue #152): every rule (`crate::rules`) is
//! matched in every class, each match whose conditions hold adds the
//! rule's right side to the class, and the e-graph is rebuilt; until no
//! rule adds anything, or a bound is reached.
//!
//! **Bounds** (the owner's machine has been run out of memory before):
//! at most [`MAX_ITERS`] rounds, and no new match is applied once the
//! e-graph holds [`MAX_NODES`] nodes (the last match applied, and the
//! literals of the classes whose words the rebuild then finds, can add a
//! few more); a round finds at most [`MAX_MATCHES`] matches (no list of
//! matches, not even a partial one inside a pattern, holds more), and
//! saturation stops after a round that reached it. Within a round, the matches are
//! found first and applied after, in the order of the rules and classes,
//! so the result does not depend on hashing.

use crate::egraph::{EGraph, Id, Node};
use crate::pattern::{Cond, Pat, Rule, build, konst};

/// The most rounds of matching.
pub const MAX_ITERS: usize = 8;

/// The nodes after which no new match is applied.
pub const MAX_NODES: usize = 6000;

/// The most matches one round finds.
pub const MAX_MATCHES: usize = 200_000;

/// The bounds of one saturation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    /// The most rounds.
    pub iters: usize,
    /// The nodes after which no new match is applied.
    pub nodes: usize,
    /// The most matches one round finds.
    pub matches: usize,
}

/// The bounds of the pass: [`MAX_ITERS`], [`MAX_NODES`], [`MAX_MATCHES`].
pub const BOUNDS: Bounds = Bounds {
    iters: MAX_ITERS,
    nodes: MAX_NODES,
    matches: MAX_MATCHES,
};

/// Why saturation stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// No rule adds anything: every rewrite the rules allow is in.
    Saturated,
    /// [`MAX_ITERS`] rounds.
    Iterations,
    /// [`MAX_NODES`] nodes.
    Nodes,
    /// [`MAX_MATCHES`] matches in a round.
    Matches,
    /// Two different words in one class (a wrong rule).
    Conflict,
}

/// A match: the classes of the variables, the words of the parameters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Subst {
    /// The class of each variable.
    pub vars: Vec<Option<Id>>,
    /// The word of each parameter.
    pub params: Vec<Option<u32>>,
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

/// The matches of `p` in class `a`, extending `s`, while `out` holds fewer
/// than `cap`.
fn matches(g: &EGraph, p: &Pat, a: Id, s: Subst, out: &mut Vec<Subst>, cap: usize) {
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
        // `Rule::parse` keeps ctz out of a left side
        Pat::Ctz(_) => {}
    }
}

/// Do `r`'s conditions hold for match `s`?
pub fn holds(g: &EGraph, r: &Rule, s: &Subst) -> bool {
    r.conds.iter().all(|c| match c {
        Cond::Holds(p) => konst(p, &s.params).is_some_and(|w| w != 0),
        Cond::Disjoint(i, j) => match (s.vars[*i], s.vars[*j]) {
            (Some(a), Some(b)) => g.disjoint(a, b),
            _ => false,
        },
    })
}

/// The matches of `r` in `g` whose conditions hold, each with its class:
/// all of them, or the first `cap` the classes give (`cap` bounds the
/// matches found, before the conditions are checked).
pub fn search(g: &EGraph, r: &Rule, cap: usize) -> Vec<(Id, Subst)> {
    counted(g, r, cap).1
}

/// [`search`] with `cap`, and how many matches it found before the
/// conditions were checked.
fn counted(g: &EGraph, r: &Rule, cap: usize) -> (usize, Vec<(Id, Subst)>) {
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

/// Saturate `g` with `rules`, within [`BOUNDS`].
pub fn saturate(g: &mut EGraph, rules: &[Rule]) -> Stop {
    saturate_within(g, rules, &BOUNDS)
}

/// Saturate `g` with `rules`, within `b`. The nodes it adds and the
/// matches it finds are charged once (recant-meter, scripts/ship/tiers.md).
pub fn saturate_within(g: &mut EGraph, rules: &[Rule], b: &Bounds) -> Stop {
    let (start, mut found) = (g.size(), 0);
    let stop = rounds(g, rules, b, &mut found);
    let added = g.size().saturating_sub(start);
    recant_meter::charge(recant_meter::Unit::Egraph, (added + found) as u64);
    stop
}

/// The rounds of [`saturate_within`]; `matched` counts the matches found.
fn rounds(g: &mut EGraph, rules: &[Rule], b: &Bounds, matched: &mut usize) -> Stop {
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
