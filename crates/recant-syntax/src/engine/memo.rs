//! The kept results of some productions. In edition 2027 a `(` can start a
//! tuple literal or a parenthesized expression, and the engine reads the
//! tuple first; a `[` starts an array literal that a `const array value`
//! reads before it reads the same literal again as an expression. So
//! without kept results every `(` or `[` reads what follows it more than
//! once, and nesting takes exponential time.
//!
//! A kept result is the end, the tree and the failure the production gave
//! at a symbol. Its tree is shared, not copied. The table is cleared
//! before the tree of a parse becomes a [`super::Cst`], so every node then
//! moves into it. Using a kept result again gives the same end and tree,
//! and merges the same failure (the furthest position and its expected set
//! merge the same way in any order). It is used again only where the
//! deepest nesting it reached stays below [`MAX_DEPTH`], so a result that
//! was not too deep stays so. A result that stopped too deep is not kept,
//! and nothing is kept during recovery, which changes its state as it
//! reads.

use super::{Engine, Failure, MAX_DEPTH, Node, Stream, Tree};
use crate::grammar::Rule;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

/// The productions whose results are kept.
const KEPT: &[Rule] = &[
    Rule::Expression,
    Rule::ConstTupleLiteral,
    Rule::ConstArrayValue,
    Rule::ConstArrayLiteral,
];

/// The kept results, by production, symbol and whether the parse records
/// what was expected.
pub(super) type Table = HashMap<(Rule, usize, bool), Entry>;

/// One kept result.
pub(super) struct Entry {
    end: Option<usize>,
    tree: Option<Rc<Tree>>,
    fail: Failure,
    /// How much deeper than its start the production nested.
    height: usize,
}

fn collect_refs(node: &'static Node, seen: &mut HashSet<Rule>, stack: &mut Vec<Rule>) {
    match node {
        Node::Seq(xs) | Node::Alt(xs) => {
            for x in *xs {
                collect_refs(x, seen, stack);
            }
        }
        Node::Opt(a) | Node::Rep(a) => collect_refs(a, seen, stack),
        Node::Except(a, b) => {
            collect_refs(a, seen, stack);
            collect_refs(b, seen, stack);
        }
        Node::Ref(r) => {
            if seen.insert(*r) {
                stack.push(*r);
            }
        }
        Node::Term(_) | Node::Special(_) => {}
    }
}

pub(super) fn kept_reaches(target: Rule) -> bool {
    static REACHABLE: recant_meter::Once<HashSet<Rule>> = recant_meter::Once::new();
    let set = REACHABLE.get_or_init(|| {
        let mut seen = HashSet::new();
        let mut stack = Vec::new();
        for &r in KEPT {
            if seen.insert(r) {
                stack.push(r);
            }
        }
        while let Some(r) = stack.pop() {
            collect_refs(r.body(), &mut seen, &mut stack);
        }
        seen
    });
    set.contains(&target)
}

impl<S: Stream> Engine<'_, S> {
    /// Whether the result of `r` is kept.
    pub(super) fn kept(&self, r: Rule) -> bool {
        self.rec.as_ref().is_none_or(|s| s.memo_safe) && KEPT.contains(&r)
    }

    /// Production `r` at `i`, from its kept result when there is one.
    pub(super) fn rule_kept(
        &mut self,
        r: Rule,
        i: usize,
        kids: &mut Vec<Rc<Tree>>,
    ) -> Option<usize> {
        let key = (r, i, self.track);
        let depth = self.depth;
        if let Some(entry) = self.memo.get(&key).filter(|e| depth + e.height < MAX_DEPTH) {
            let end = entry.end;
            let peak = depth + entry.height;
            let fail_at = entry.fail.at;
            let expected = self.track.then(|| entry.fail.expected.clone());
            kids.extend(entry.tree.clone());
            self.peak = self.peak.max(peak);
            if let Some(expected) = expected {
                self.merge(Failure {
                    at: fail_at,
                    expected,
                    too_deep: None,
                });
            } else if fail_at > self.fail.at {
                self.fail.at = fail_at;
            }
            return end;
        }
        let outer_peak = std::mem::replace(&mut self.peak, depth);
        let saved = std::mem::take(&mut self.fail);
        let mark = kids.len();
        let end = self.rule_body(r, i, kids);
        let height = self.peak - depth;
        self.peak = self.peak.max(outer_peak);
        let local = std::mem::replace(&mut self.fail, saved);
        if local.too_deep.is_none() && !self.halted() {
            let entry = Entry {
                end,
                tree: end.and_then(|_| kids.get(mark).cloned()),
                fail: Failure {
                    at: local.at,
                    expected: if self.track {
                        local.expected.clone()
                    } else {
                        BTreeSet::new()
                    },
                    too_deep: None,
                },
                height,
            };
            self.memo.insert(key, entry);
        }
        self.fail.too_deep = self.fail.too_deep.or(local.too_deep);
        self.merge(local);
        end
    }
}
