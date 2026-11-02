//! The grammar engine: runs the productions of `grammar.rs` (generated from
//! spec/lang/grammar.ebnf) over characters or tokens, with the PEG reading
//! the grammar's header defines (ordered alternatives, greedy options and
//! repetitions), and builds a concrete syntax tree.
//!
//! A failed parse reports the furthest position any terminal or token class
//! failed at, with every terminal and class expected there.

use crate::grammar::Rule;
use std::collections::BTreeSet;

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
}

impl<'a, S: Stream> Engine<'a, S> {
    fn new(input: &'a S, track: bool) -> Self {
        Engine {
            input,
            fail: Failure::default(),
            depth: 0,
            track,
        }
    }
}

/// Parse production `r` at symbol `i`. On success, the tree (which may end
/// before the end of the input); otherwise the furthest failure.
/// It does not record what was expected.
pub fn run<S: Stream>(input: &S, r: Rule, i: usize) -> Result<Cst, Failure> {
    let mut e = Engine::new(input, false);
    let mut kids = Vec::new();
    match e.node(&Node::Ref(r), i, &mut kids) {
        Some(_) => kids.pop().ok_or(e.fail),
        None => Err(e.fail),
    }
}

/// Parse production `r` over the whole input, or report the furthest failure
/// (with "end of input" expected when the parse stopped early).
pub fn run_all<S: Stream>(input: &S, r: Rule) -> Result<Cst, Failure> {
    let mut e = Engine::new(input, true);
    let mut kids = Vec::new();
    let end = e.node(&Node::Ref(r), 0, &mut kids);
    match (end, kids.pop()) {
        (Some(end), Some(cst)) if end == input.size() => Ok(cst),
        (Some(end), _) if e.fail.too_deep.is_none() => {
            e.expect(end, Expected::End);
            Err(e.fail)
        }
        _ => Err(e.fail),
    }
}

impl<S: Stream> Engine<'_, S> {
    fn expect(&mut self, at: usize, what: Expected) {
        if !self.track {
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
    fn node(&mut self, n: &Node, i: usize, kids: &mut Vec<Cst>) -> Option<usize> {
        if self.fail.too_deep.is_some() {
            return None;
        }
        let mark = kids.len();
        let end = self.node_inner(n, i, kids);
        if end.is_none() {
            kids.truncate(mark);
        }
        end
    }

    fn node_inner(&mut self, n: &Node, i: usize, kids: &mut Vec<Cst>) -> Option<usize> {
        match n {
            Node::Seq(parts) => parts.iter().try_fold(i, |at, p| self.node(p, at, kids)),
            Node::Alt(alts) => alts.iter().find_map(|a| self.node(a, i, kids)),
            Node::Opt(a) => Some(self.node(a, i, kids).unwrap_or(i)),
            Node::Rep(a) => {
                let mut at = i;
                loop {
                    let mark = kids.len();
                    match self.node(a, at, kids) {
                        Some(next) if next > at => at = next,
                        // a match that reads nothing ends the repetition
                        // and is not kept
                        _ => {
                            kids.truncate(mark);
                            break;
                        }
                    }
                }
                Some(at)
            }
            Node::Term(t) => {
                let end = self.input.terminal(i, t);
                if end.is_none() {
                    self.expect(i, Expected::Term(t));
                }
                end
            }
            Node::Ref(r) => self.rule(*r, i, kids),
            Node::Except(a, b) => {
                let end = self.node(a, i, kids)?;
                (!self.spans(b, i, end)).then_some(end)
            }
            Node::Special(s) => self.input.special(i, *s),
        }
    }

    fn rule(&mut self, r: Rule, i: usize, kids: &mut Vec<Cst>) -> Option<usize> {
        if let Some(is) = self.input.class(i, r) {
            if !is {
                self.expect(i, Expected::Class(r));
                return None;
            }
            kids.push(Cst {
                rule: r,
                start: i,
                end: i + 1,
                kids: Vec::new(),
            });
            return Some(i + 1);
        }
        if self.depth >= MAX_DEPTH {
            self.fail.too_deep = Some(i);
            return None;
        }
        let mut inner = Vec::new();
        self.depth += 1;
        let end = self.node(r.body(), i, &mut inner);
        self.depth -= 1;
        let end = end?;
        kids.push(Cst {
            rule: r,
            start: i,
            end,
            kids: inner,
        });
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
