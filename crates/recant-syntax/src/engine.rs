//! The grammar engine: runs the productions of `grammar.rs` (generated from
//! spec/lang/grammar.ebnf) over characters or tokens, with the PEG reading
//! the grammar's header defines (ordered alternatives, greedy options and
//! repetitions), and builds a concrete syntax tree.
//!
//! A failed parse reports the furthest position any terminal or token class
//! failed at, with every terminal and class expected there. Over tokens it
//! can also recover from syntax errors ([`run_recovering`], `recover.rs`).

use crate::grammar::Rule;
use std::collections::BTreeSet;
use std::rc::Rc;

mod memo;
mod recover;
#[cfg(test)]
mod tests;
pub use recover::{Recovered, Rules, SyntaxError, run_recovering};

/// One EBNF expression of a production body.
#[derive(Debug)]
pub enum Node {
    /// `a , b , ...`
    Seq(&'static [Node]),
    /// `a | b | ...`, tried in order
    Alt(&'static [Node]),
    /// `[ a ]`
    Opt(&'static Node),
    /// `{ a }`
    Rep(&'static Node),
    /// `"text"`
    Term(&'static str),
    /// a production name
    Ref(Rule),
    /// `a - b`
    Except(&'static Node, &'static Node),
    /// `? ... ?`
    Special(Special),
}

/// The special sequences the grammar may use (its header lists them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Special {
    /// `? tab ?`
    Tab,
    /// `? line feed ?`
    LineFeed,
    /// `? carriage return ?`
    CarriageReturn,
    /// `? any character except a line end ?` (no line feed, no carriage
    /// return)
    AnyExceptLineEnd,
    /// `? keyword ?`: any terminal of the syntactic productions
    Keyword,
    #[doc = "A line break before the next token, or the end of the input."]
    LineBoundary,
    #[doc = "The token stream declares edition 2027 or later."]
    ModernEdition,
    /// The token stream declares edition 2028.
    SpatialEdition,
}

/// A concrete syntax tree node: one application of a production, over the
/// symbols `start..end` of the input (characters or tokens).
#[derive(Debug, Clone)]
pub struct Cst {
    /// The production.
    pub rule: Rule,
    /// First symbol.
    pub start: usize,
    /// One past the last symbol.
    pub end: usize,
    /// The productions applied inside it, in order (terminals are not kept).
    pub kids: Vec<Cst>,
}

/// A tree while the engine runs. Its nodes are shared, so a kept result
/// (`memo.rs`) is used again without a copy; a parse gives a [`Cst`].
#[derive(Debug)]
pub(super) struct Tree {
    rule: Rule,
    start: usize,
    end: usize,
    kids: Vec<Rc<Tree>>,
}

impl Tree {
    fn leaf(rule: Rule, start: usize, end: usize) -> Rc<Self> {
        Rc::new(Tree {
            rule,
            start,
            end,
            kids: Vec::new(),
        })
    }

    /// The concrete tree. A node that nothing else holds moves into it; a
    /// node that is still shared is copied.
    fn into_cst(self: Rc<Self>) -> Cst {
        let tree = Rc::try_unwrap(self).unwrap_or_else(|shared| Tree {
            kids: shared.kids.clone(),
            ..*shared
        });
        Cst {
            rule: tree.rule,
            start: tree.start,
            end: tree.end,
            kids: tree.kids.into_iter().map(Tree::into_cst).collect(),
        }
    }
}

/// What the engine reads: characters (the lexical level) or tokens (the
/// syntactic level).
pub trait Stream {
    /// The number of symbols.
    fn size(&self) -> usize;
    /// The end of terminal `t` matched at `i`, if it matches.
    fn terminal(&self, i: usize, t: &str) -> Option<usize>;
    /// `None` if `r` is not a token class of this stream; otherwise whether
    /// the symbol at `i` is a token of class `r`.
    fn class(&self, i: usize, r: Rule) -> Option<bool>;
    /// The end of special sequence `s` matched at `i`, if it matches.
    fn special(&self, i: usize, s: Special) -> Option<usize>;
    /// Whether the symbols `i..j` spell a terminal of the syntactic
    /// productions (for `? keyword ?`).
    fn is_keyword(&self, i: usize, j: usize) -> bool;
    /// Whether symbol `i` already has an error (a token with a lexical
    /// error): recovery reports no syntax error found there.
    fn is_error(&self, _i: usize) -> bool {
        false
    }
}

/// The deepest nesting of productions the engine follows. A deeper input
/// is refused (`Failure::too_deep`) instead of overflowing the stack; the
/// trees the engine builds are then at most this deep, so the passes that
/// walk them recursively are bounded too.
pub const MAX_DEPTH: usize = 1000;

/// A failed parse: the furthest position reached, and what could have come
/// there (terminals quoted, token classes by production name).
#[derive(Debug, Default)]
pub struct Failure {
    /// The symbol index.
    pub at: usize,
    /// The expected terminals and classes.
    pub expected: BTreeSet<Expected>,
    /// Where the input nested deeper than [`MAX_DEPTH`], if it did; the
    /// parse stopped there.
    pub too_deep: Option<usize>,
}

/// One thing a failed parse could have read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Expected {
    /// A terminal.
    Term(&'static str),
    /// A token of a class (a lexical production).
    Class(Rule),
    /// The end of the input.
    End,
}

struct Engine<'a, S: Stream> {
    input: &'a S,
    fail: Failure,
    depth: usize,
    /// Record what was expected (the lexer does not need it).
    track: bool,
    tree: bool,
    /// The recovery state, when the parse recovers from errors.
    rec: Option<recover::State>,
    /// The deepest nesting reached (for the kept results).
    peak: usize,
    /// The kept results (`memo.rs`).
    memo: memo::Table,
}

impl<'a, S: Stream> Engine<'a, S> {
    fn new(input: &'a S, track: bool) -> Self {
        Engine {
            input,
            fail: Failure::default(),
            depth: 0,
            track,
            tree: true,
            rec: None,
            peak: 0,
            memo: memo::Table::new(),
        }
    }

    /// Whether the parse stopped: too deep, or too many errors.
    fn halted(&self) -> bool {
        self.fail.too_deep.is_some() || self.rec.as_ref().is_some_and(|r| r.too_many || r.aborted)
    }
}

/// Parse production `r` at symbol `i`. On success, the tree (which may end
/// before the end of the input); otherwise the furthest failure.
/// It does not record what was expected.
pub fn run<S: Stream>(input: &S, r: Rule, i: usize) -> Result<Cst, Failure> {
    let mut e = Engine::new(input, false);
    let mut kids = Vec::new();
    let end = e.node(&Node::Ref(r), i, &mut kids);
    e.memo.clear();
    match end {
        Some(_) => kids.pop().map(Tree::into_cst).ok_or(e.fail),
        None => Err(e.fail),
    }
}

pub(crate) fn run_end<S: Stream>(input: &S, r: Rule, i: usize) -> Result<usize, Failure> {
    let mut e = Engine::new(input, false);
    e.tree = false;
    e.node(&Node::Ref(r), i, &mut Vec::new()).ok_or(e.fail)
}

fn run_complete_pass<S: Stream>(input: &S, r: Rule, track: bool) -> Result<Cst, Failure> {
    let mut e = Engine::new(input, track);
    let mut kids = Vec::new();
    let end = e.node(&Node::Ref(r), 0, &mut kids);
    e.memo.clear();
    match end {
        Some(end) if end == input.size() && !e.halted() => {
            kids.pop().map(Tree::into_cst).ok_or(e.fail)
        }
        Some(end) => {
            e.expect(end, Expected::End);
            Err(e.fail)
        }
        None => Err(e.fail),
    }
}

pub(crate) fn run_complete<S: Stream>(input: &S, r: Rule) -> Result<Cst, Failure> {
    match run_complete_pass(input, r, false) {
        Ok(tree) => Ok(tree),
        Err(_) => run_complete_pass(input, r, true),
    }
}

impl<S: Stream> Engine<'_, S> {
    fn expect(&mut self, at: usize, what: Expected) {
        if !self.track {
            if at > self.fail.at {
                self.fail.at = at;
            }
            return;
        }
        if at > self.fail.at {
            self.fail.at = at;
            self.fail.expected.clear();
        }
        if at == self.fail.at {
            self.fail.expected.insert(what);
        }
    }

    /// Match `n` at `i`, appending the trees of the productions it applies
    /// to `kids`; on failure `kids` is left as it was.
    fn node(&mut self, n: &Node, i: usize, kids: &mut Vec<Rc<Tree>>) -> Option<usize> {
        if self.halted() {
            return None;
        }
        let mark = kids.len();
        let end = self.node_inner(n, i, kids);
        if end.is_none() {
            kids.truncate(mark);
        }
        end
    }

    fn node_inner(&mut self, n: &Node, i: usize, kids: &mut Vec<Rc<Tree>>) -> Option<usize> {
        match n {
            Node::Seq(parts) => parts.iter().try_fold(i, |at, p| self.node(p, at, kids)),
            Node::Alt(alts) => alts.iter().find_map(|a| self.node(a, i, kids)),
            Node::Opt(a) => Some(self.node(a, i, kids).unwrap_or(i)),
            Node::Rep(a) => match self.rec.as_ref().map(|r| r.rules) {
                Some(rules) if rules.is_list(a) => self.list(a, i, kids),
                _ => Some(self.repeat(a, i, kids)),
            },
            Node::Term(t) => {
                let end = self.input.terminal(i, t);
                if end.is_none() {
                    self.expect(i, Expected::Term(t));
                }
                end
            }
            Node::Ref(r) => match self.rec.as_ref().map(|s| s.rules) {
                Some(rules) if rules.is_item(*r) => self.item(*r, i, kids, false),
                _ => self.rule(*r, i, kids),
            },
            Node::Except(a, b) => {
                let end = self.node(a, i, kids)?;
                (!self.spans(b, i, end)).then_some(end)
            }
            Node::Special(s) => self.input.special(i, *s),
        }
    }

    /// `{ a }` at `i`: the end of the repetition.
    fn repeat(&mut self, a: &Node, i: usize, kids: &mut Vec<Rc<Tree>>) -> usize {
        let mut at = i;
        loop {
            let mark = kids.len();
            let step = match (a, self.rec.as_ref().map(|s| s.rules)) {
                (Node::Ref(r), Some(rules)) if rules.is_item(*r) => self.item(*r, at, kids, true),
                _ => self.node(a, at, kids),
            };
            match step {
                Some(next) if next > at => at = next,
                // a match that reads nothing ends the repetition and is
                // not kept
                _ => {
                    kids.truncate(mark);
                    return at;
                }
            }
        }
    }

    fn rule(&mut self, r: Rule, i: usize, kids: &mut Vec<Rc<Tree>>) -> Option<usize> {
        if let Some(is) = self.input.class(i, r) {
            if !is {
                self.expect(i, Expected::Class(r));
                return None;
            }
            if self.tree {
                kids.push(Tree::leaf(r, i, i + 1));
            }
            return Some(i + 1);
        }
        if self.kept(r) {
            return self.rule_kept(r, i, kids);
        }
        self.rule_body(r, i, kids)
    }

    fn rule_body(&mut self, r: Rule, i: usize, kids: &mut Vec<Rc<Tree>>) -> Option<usize> {
        if self.depth >= MAX_DEPTH {
            self.fail.too_deep = Some(i);
            return None;
        }
        let mut inner = Vec::new();
        let cost = usize::from(!matches!(r, Rule::Cast | Rule::ConstCast));
        self.depth += cost;
        self.peak = self.peak.max(self.depth);
        let end = self.node(r.body(), i, &mut inner);
        self.depth -= cost;
        let end = end?;
        if self.tree {
            kids.push(Rc::new(Tree {
                rule: r,
                start: i,
                end,
                kids: inner,
            }));
        }
        Some(end)
    }

    /// Does `b` match exactly the symbols `i..end`?
    fn spans(&mut self, b: &Node, i: usize, end: usize) -> bool {
        if let Node::Special(Special::Keyword) = b {
            return self.input.is_keyword(i, end);
        }
        let saved = std::mem::take(&mut self.fail);
        let track = std::mem::replace(&mut self.track, false);
        let got = self.node(b, i, &mut Vec::new());
        self.track = track;
        let deep = self.fail.too_deep;
        self.fail = saved;
        self.fail.too_deep = self.fail.too_deep.or(deep);
        got == Some(end)
    }
}
