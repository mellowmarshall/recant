//! Recovery from syntax errors, for the parse over tokens. The engine reads
//! the generated productions as before; [`Rules`] names the productions and
//! terminals recovery works with (the grammar cannot state them), and
//! spec/lang/README.md (Diagnostics) states the rules:
//!
//! - An *item* (a statement or a procedure) that does not parse is
//!   reported at the furthest point its parse reached, with what could have
//!   come there, and skipped. A statement is skipped to the next boundary
//!   (`;`, `else`, `fi`, `loop`, `until`) outside the blocks (`if ... fi`,
//!   `from ... until`) the skip is in, counting the blocks the statement
//!   opened before the error; a missing closing terminal that the error
//!   expected is taken as there. A procedure is skipped to the next
//!   `procedure`. Every skip stops at `procedure` and at the end.
//! - Text after a statement of a procedure body that cannot follow it is
//!   reported and skipped to the next `;`, where the body goes on.
//! - An error is not reported when an error was already reported in the
//!   construct it is found in (from the start of the item, or of the
//!   statement before the text, to the error: an error found there whose
//!   skip goes past the start, or one found at the same token), or when
//!   the token found or the one before it has a lexical error: such errors
//!   are cascades.
//! - At [`Rules::max_errors`] errors the parse stops.
//!
//! Every skip ends at or after where the error was found, a repetition
//! goes on only when it read something, and recursion is bounded by
//! [`super::MAX_DEPTH`], so the parse ends.

use super::{Cst, Engine, Expected, Failure, Node, Stream};
use crate::grammar::Rule;
use std::collections::BTreeSet;

/// The productions and terminals recovery works with.
#[derive(Debug)]
pub struct Rules {
    /// The statement production.
    pub item: Rule,
    /// The procedure production.
    pub unit: Rule,
    /// The terminals that can start a procedure; every skip stops at them.
    pub unit_starts: &'static [&'static str],
    /// The terminal between two statements.
    pub separator: &'static str,
    /// The terminals that can follow a statement (other than
    /// `unit_starts` and the end): the skip of a broken statement stops at
    /// them outside blocks.
    pub boundaries: &'static [&'static str],
    /// The blocks: an opening terminal and its closing one.
    pub blocks: &'static [(&'static str, &'static str)],
    /// The most errors reported; the parse stops at that many.
    pub max_errors: usize,
}

impl Rules {
    pub(super) fn is_item(&self, r: Rule) -> bool {
        r == self.item || r == self.unit
    }

    /// Whether `n` is the repetition of a statement list,
    /// `{ separator , statement }`.
    pub(super) fn is_list(&self, n: &Node) -> bool {
        matches!(n, Node::Seq([_, Node::Ref(r)]) if *r == self.item)
    }
}

/// A syntax error the parse recovered from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxError {
    /// The symbol where it was found.
    pub at: usize,
    /// What could have come there.
    pub expected: BTreeSet<Expected>,
    /// The symbol the parse went on at: `at..resume` was skipped.
    pub resume: usize,
}

/// The result of a recovering parse.
#[derive(Debug)]
pub struct Recovered {
    /// The tree, if the parse read the whole input. A broken item is a
    /// node of its production with no children.
    pub tree: Option<Cst>,
    /// The errors reported, in the order found.
    pub errors: Vec<SyntaxError>,
    /// Where the input nested deeper than [`super::MAX_DEPTH`]; the parse
    /// stopped there.
    pub too_deep: Option<usize>,
    /// Whether the parse stopped at [`Rules::max_errors`].
    pub too_many: bool,
}

/// The state of a recovering parse.
pub(super) struct State {
    pub(super) rules: &'static Rules,
    errors: Vec<SyntaxError>,
    /// The statements being read (nested).
    statements: usize,
    pub(super) too_many: bool,
}

/// Parse production `r` over the whole input, recovering from syntax
/// errors by `rules`.
pub fn run_recovering<S: Stream>(input: &S, r: Rule, rules: &'static Rules) -> Recovered {
    let mut e = Engine::new(input, true);
    e.rec = Some(State {
        rules,
        errors: Vec::new(),
        statements: 0,
        too_many: false,
    });
    let mut kids = Vec::new();
    let end = e.node(&Node::Ref(r), 0, &mut kids);
    let tree = match (end, kids.pop()) {
        (Some(end), Some(cst)) if end == input.size() => Some(cst),
        (Some(end), _) if !e.halted() => {
            e.expect(end, Expected::End);
            let f = std::mem::take(&mut e.fail);
            e.report(end, f.at.max(end), f.expected, input.size());
            None
        }
        _ => None,
    };
    let (errors, too_many) = e
        .rec
        .map_or((Vec::new(), false), |s| (s.errors, s.too_many));
    Recovered {
        tree,
        errors,
        too_deep: e.fail.too_deep,
        too_many,
    }
}

impl<S: Stream> Engine<'_, S> {
    /// Item `r` at `i`: parsed, or reported and skipped. An `optional`
    /// item (the body of a repetition) that fails where it starts is not
    /// there, and is not reported.
    pub(super) fn item(
        &mut self,
        r: Rule,
        i: usize,
        kids: &mut Vec<Cst>,
        optional: bool,
    ) -> Option<usize> {
        let Some(rules) = self.rec.as_ref().map(|s| s.rules) else {
            return self.rule(r, i, kids);
        };
        let statement = r == rules.item;
        self.nest(statement, true);
        let saved = std::mem::take(&mut self.fail);
        let mark = kids.len();
        let got = self.rule(r, i, kids);
        let tried = std::mem::replace(&mut self.fail, saved);
        self.nest(statement, false);
        self.fail.too_deep = self.fail.too_deep.or(tried.too_deep);
        let at = tried.at.max(i);
        if got.is_some() || self.halted() || (optional && at == i) {
            self.merge(tried);
            return got;
        }
        let mut expected = tried.expected;
        if self.fail.at == at {
            expected.extend(self.fail.expected.iter().copied());
        }
        let resume = match statement {
            true => self.skip_statement(rules, i, at, &expected),
            false => self.skip_to(rules, at, &[]),
        };
        self.report(i, at, expected, resume);
        self.fail = Failure::default();
        kids.truncate(mark);
        kids.push(Cst {
            rule: r,
            start: i,
            end: resume,
            kids: Vec::new(),
        });
        (!self.halted()).then_some(resume)
    }

    /// The repetition of a statement list at `i`. In a procedure body,
    /// text after a statement that cannot follow it is reported and
    /// skipped to the next separator, and the list goes on there; in a
    /// block, the statement holding the block reports it.
    pub(super) fn list(&mut self, a: &Node, i: usize, kids: &mut Vec<Cst>) -> Option<usize> {
        let rules = self.rec.as_ref().map(|s| s.rules)?;
        let mut at = i;
        loop {
            at = self.repeat(a, at, kids);
            let nested = self.rec.as_ref().is_some_and(|s| s.statements > 0);
            if self.halted() {
                return None;
            }
            if nested || at >= self.input.size() || self.is_unit_start(rules, at) {
                return Some(at);
            }
            let from = kids
                .iter()
                .rev()
                .find(|k| k.rule == rules.item)
                .map_or(at, |k| k.start);
            // where the parse of the last statement got furthest, as the
            // error of a statement that does not parse
            let found = self.fail.at.max(at);
            let mut expected = match self.fail.at == found {
                true => std::mem::take(&mut self.fail.expected),
                false => BTreeSet::new(),
            };
            if found == at {
                for &t in rules.unit_starts {
                    expected.insert(Expected::Term(t));
                }
                expected.insert(Expected::End);
            }
            let resume = self.skip_to(rules, found, &[rules.separator]);
            self.report(from, found, expected, resume);
            self.fail = Failure::default();
            if self.halted() {
                return None;
            }
            if !self.is(resume, rules.separator) {
                return Some(resume);
            }
            at = resume;
        }
    }

    fn nest(&mut self, statement: bool, enter: bool) {
        if let Some(s) = self.rec.as_mut().filter(|_| statement) {
            s.statements = match enter {
                true => s.statements + 1,
                false => s.statements.saturating_sub(1),
            };
        }
    }

    /// Keep the furthest failure of `f` and the current one.
    fn merge(&mut self, f: Failure) {
        if f.at > self.fail.at {
            self.fail.at = f.at;
            self.fail.expected = f.expected;
        } else if f.at == self.fail.at {
            self.fail.expected.extend(f.expected);
        }
    }

    fn is(&self, k: usize, t: &str) -> bool {
        self.input.terminal(k, t).is_some()
    }

    fn is_unit_start(&self, rules: &Rules, k: usize) -> bool {
        rules.unit_starts.iter().any(|t| self.is(k, t))
    }

    /// Follow the blocks at token `k`: an opening terminal opens one, the
    /// closing terminal of the innermost open block closes it.
    fn block(&self, rules: &Rules, k: usize, open: &mut Vec<&'static str>) {
        if let Some(&(_, close)) = rules.blocks.iter().find(|(o, _)| self.is(k, o)) {
            open.push(close);
        } else if open.last().is_some_and(|c| self.is(k, c)) {
            open.pop();
        }
    }

    /// The end of the skip of a statement that starts at `i` and broke at
    /// `at`.
    fn skip_statement(
        &self,
        rules: &Rules,
        i: usize,
        at: usize,
        expected: &BTreeSet<Expected>,
    ) -> usize {
        let mut open = Vec::new();
        for k in i..at {
            self.block(rules, k, &mut open);
        }
        // the closing terminal the error expected is missing: take it as
        // there
        if open
            .last()
            .is_some_and(|c| expected.contains(&Expected::Term(c)))
        {
            open.pop();
        }
        self.skip_from(rules, at, open, rules.boundaries)
    }

    /// The end of a skip from `at`, outside any block: at one of `stops`,
    /// at the start of a procedure, or at the end.
    fn skip_to(&self, rules: &Rules, at: usize, stops: &[&str]) -> usize {
        self.skip_from(rules, at, Vec::new(), stops)
    }

    fn skip_from(
        &self,
        rules: &Rules,
        at: usize,
        mut open: Vec<&'static str>,
        stops: &[&str],
    ) -> usize {
        let mut k = at;
        while k < self.input.size() && !self.is_unit_start(rules, k) {
            if open.is_empty() && stops.iter().any(|t| self.is(k, t)) {
                break;
            }
            self.block(rules, k, &mut open);
            k += 1;
        }
        k
    }

    /// Report the error found at `at` in the construct that starts at
    /// `from`, unless it is a cascade.
    fn report(&mut self, from: usize, at: usize, expected: BTreeSet<Expected>, resume: usize) {
        // the token found, or the one before it, has a lexical error
        let lexical = [Some(at), at.checked_sub(1)]
            .into_iter()
            .flatten()
            .any(|k| k >= from && self.input.is_error(k));
        let Some(s) = self.rec.as_mut() else {
            return;
        };
        // an error found here before, or one whose skip reaches into the
        // construct
        let inside = s
            .errors
            .iter()
            .any(|e| e.at <= at && (e.resume > from || e.at == at));
        if lexical || inside {
            return;
        }
        if s.errors.len() >= s.rules.max_errors {
            s.too_many = true;
            return;
        }
        s.errors.push(SyntaxError {
            at,
            expected,
            resume,
        });
    }
}
