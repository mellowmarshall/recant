//! The operator levels of the expression grammar, read from the generated
//! productions: the printer uses them to put in only the parentheses a
//! program needs, and `tests/readme.rs` checks the README's precedence line
//! against them.
//!
//! From `expression` down, a level is `next , [ op , x ]` (binary, does not
//! chain), `next , { op , x }` (binary, chains to the left), or
//! `op , self | next` (prefix; the last level).

use crate::engine::Node;
use crate::grammar::Rule;

/// One operator level.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Level {
    /// The terminals of its operators.
    pub ops: Vec<&'static str>,
    /// Whether a chain of its operators is allowed (`{ op , x }`).
    pub chains: bool,
    /// Whether it is the prefix level.
    pub prefix: bool,
}

/// The terminals a production spells, through the productions it names.
fn terms(n: &'static Node, out: &mut Vec<&'static str>) {
    match n {
        Node::Seq(xs) | Node::Alt(xs) => xs.iter().for_each(|x| terms(x, out)),
        Node::Opt(a) | Node::Rep(a) => terms(a, out),
        Node::Term(t) => out.push(t),
        Node::Ref(r) => terms(r.body(), out),
        Node::Except(..) | Node::Special(_) => {}
    }
}

fn ops(r: Rule) -> Vec<&'static str> {
    let mut out = Vec::new();
    terms(r.body(), &mut out);
    out
}

/// The levels, loosest first, as far as the productions have the shapes
/// above.
pub fn levels() -> Vec<Level> {
    let mut out = Vec::new();
    let mut r = Rule::Expression;
    loop {
        match r.body() {
            Node::Seq([Node::Ref(next), tail @ (Node::Opt(_) | Node::Rep(_))]) => {
                let (Node::Opt(Node::Seq([op, _])) | Node::Rep(Node::Seq([op, _]))) = tail else {
                    return out;
                };
                let mut operators = Vec::new();
                terms(op, &mut operators);
                out.push(Level {
                    ops: operators,
                    chains: matches!(tail, Node::Rep(_)),
                    prefix: false,
                });
                r = *next;
            }
            Node::Alt([Node::Seq([Node::Ref(op), Node::Ref(me)]), _]) if *me == r => {
                out.push(Level {
                    ops: ops(*op),
                    chains: false,
                    prefix: true,
                });
                return out;
            }
            _ => return out,
        }
    }
}
