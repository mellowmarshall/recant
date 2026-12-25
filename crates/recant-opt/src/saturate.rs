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

mod matching;

pub use matching::{Subst, holds};

use crate::egraph::{EGraph, Id, OpIndex};
use crate::pattern::{Rule, build};
use matching::{Inline, Slots, each_match};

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

/// The matches of `r` in `g` whose conditions hold, each with its class:
/// all of them, or the first `cap` the classes give (`cap` bounds the
/// matches found, before the conditions are checked).
pub fn search(g: &EGraph, r: &Rule, cap: usize) -> Vec<(Id, Subst)> {
    let mut out = Vec::new();
    each_match::<Subst>(g, r, &g.classes(), cap, |a, s| out.push((a, s)));
    out
}

/// Saturate `g` with `rules`, within [`BOUNDS`].
pub fn saturate(g: &mut EGraph, rules: &[Rule]) -> Stop {
    saturate_within(g, rules, &BOUNDS)
}

/// Saturate `g` with `rules`, within `b`. The nodes it adds and the
/// matches it finds are charged once (recant-meter, scripts/ship/tiers.md).
pub fn saturate_within(g: &mut EGraph, rules: &[Rule], b: &Bounds) -> Stop {
    let (start, mut found) = (g.size(), 0);
    let stop = if rules.iter().all(Inline::fits) {
        rounds::<Inline>(g, rules, b, &mut found)
    } else {
        rounds::<Subst>(g, rules, b, &mut found)
    };
    let added = g.size().saturating_sub(start);
    recant_meter::charge(recant_meter::Unit::Egraph, (added + found) as u64);
    stop
}

/// The rounds of [`saturate_within`]; `matched` counts the matches found.
fn rounds<S: Slots>(g: &mut EGraph, rules: &[Rule], b: &Bounds, matched: &mut usize) -> Stop {
    let (mut index, mut found) = (OpIndex::default(), Vec::new());
    g.rebuild();
    for _ in 0..b.iters {
        if g.conflict {
            return Stop::Conflict;
        }
        index.rebuild_from(g);
        let mut left = b.matches;
        for (k, r) in rules.iter().enumerate() {
            if left == 0 {
                break;
            }
            let classes = index.classes_for(&r.lhs);
            if classes.is_empty() {
                continue;
            }
            let seen = each_match::<S>(g, r, classes, left, |a, s| found.push((k, a, s)));
            left -= seen;
            *matched += seen;
        }
        let (size, mut changed) = (g.size(), false);
        for (k, a, s) in found.drain(..) {
            if g.size() >= b.nodes {
                g.rebuild();
                return if g.conflict {
                    Stop::Conflict
                } else {
                    Stop::Nodes
                };
            }
            if let Some(n) = s.with(|vars, params| build(&rules[k].rhs, vars, params, g)) {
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
