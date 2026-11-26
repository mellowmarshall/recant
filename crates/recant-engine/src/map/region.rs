//! The structured control of one procedure (slice 4): its blocks as a
//! tree of straight-line code and structured `if`s.
//!
//! A procedure has this shape when, from its `begin` block, every tail is
//! `end`, a jump to a block that a jump enters (the code goes on there),
//! a jump to an `if` join (an arm ends), or an `if` fork whose two arms
//! (each entered by a jump head on the fork's label) end at one join, the
//! true arm on the join's true label and the false arm on its false
//! label; the code then goes on in the join block. Every block is part of
//! the tree once. A loop (a `Region::Loop` head or tail), or any other
//! layout, is not this shape ([`tree`] gives `None`; the walk refuses it
//! with `MapError::Control`).

use recant_mir::ir::{Block, Expr, Instr, Label, Link, Proc, Region, Value};
use std::collections::HashMap;

/// One step of a straight-line sequence.
pub(super) enum Item<'p> {
    /// An instruction.
    Instr(&'p Instr),
    /// A jump to a block that a jump enters: `out` leaves, `into` is
    /// defined again.
    Link {
        /// The values the jump passes.
        out: &'p [Value],
        /// The values the next block's head defines.
        into: &'p [Value],
    },
    /// A structured `if`.
    If(Box<If<'p>>),
}

/// A structured `if`: a fork, two arms and their join.
pub(super) struct If<'p> {
    /// The fork's condition, over `out`.
    pub(super) cond: &'p Expr,
    /// The values the fork passes.
    pub(super) out: &'p [Value],
    /// The true arm, then the false arm.
    pub(super) arms: [Arm<'p>; 2],
    /// The join's assertion, over `join`.
    pub(super) assert: &'p Expr,
    /// The values the join defines.
    pub(super) join: &'p [Value],
}

/// One arm of an `if`.
pub(super) struct Arm<'p> {
    /// The values its head defines.
    pub(super) head: &'p [Value],
    /// Its code.
    pub(super) items: Vec<Item<'p>>,
    /// The values its jump to the join passes.
    pub(super) tail: &'p [Value],
}

/// A procedure as a tree.
pub(super) struct Tree<'p> {
    /// The values `begin` defines.
    pub(super) begin: &'p [Value],
    /// The code.
    pub(super) items: Vec<Item<'p>>,
    /// The values `end` passes.
    pub(super) end: &'p [Value],
}

/// How a sequence ends.
enum Exit<'p> {
    /// At `end`.
    End(&'p [Value]),
    /// By a jump on `label` to the join block `block`.
    Join {
        label: Label,
        block: usize,
        values: &'p [Value],
    },
}

/// The parse state: the procedure, the block each label lands on, and
/// the blocks already in the tree.
struct Parse<'p> {
    p: &'p Proc,
    heads: HashMap<Label, usize>,
    seen: Vec<bool>,
}

/// The tree of `p`, or `None` if `p` is not straight-line code and
/// structured `if`s.
pub(super) fn tree(p: &Proc) -> Option<Tree<'_>> {
    let mut heads = HashMap::new();
    let mut begin = None;
    for (i, b) in p.blocks.iter().enumerate() {
        match &b.head {
            Link::Ends(_) if begin.replace(i).is_some() => return None,
            Link::Fork(f) if f.region == Region::Loop => return None,
            _ => {}
        }
        for &l in b.head.labels() {
            if heads.insert(l, i).is_some() {
                return None;
            }
        }
    }
    let begin = begin?;
    let mut s = Parse {
        p,
        heads,
        seen: vec![false; p.blocks.len()],
    };
    let (items, exit) = s.seq(begin)?;
    let (Exit::End(end), Link::Ends(values)) = (exit, &p.blocks[begin].head) else {
        return None;
    };
    if s.seen.contains(&false) {
        return None;
    }
    Some(Tree {
        begin: values,
        items,
        end,
    })
}

impl<'p> Parse<'p> {
    /// Block `b`, the first time it is reached.
    fn visit(&mut self, b: usize) -> Option<&'p Block> {
        let p: &'p Proc = self.p;
        let seen = self.seen.get_mut(b)?;
        if std::mem::replace(seen, true) {
            return None;
        }
        Some(&p.blocks[b])
    }

    /// The sequence from block `b` on, to `end` or to a join.
    fn seq(&mut self, b: usize) -> Option<(Vec<Item<'p>>, Exit<'p>)> {
        let p: &'p Proc = self.p;
        let mut items = Vec::new();
        let mut block = self.visit(b)?;
        loop {
            items.extend(block.body.iter().map(Item::Instr));
            match &block.tail {
                Link::Ends(values) => return Some((items, Exit::End(values))),
                Link::Jump(l, out) => {
                    let next = *self.heads.get(l)?;
                    match &p.blocks[next].head {
                        Link::Jump(_, into) => {
                            block = self.visit(next)?;
                            items.push(Item::Link { out, into });
                        }
                        Link::Fork(f) if f.region == Region::If => {
                            let exit = Exit::Join {
                                label: *l,
                                block: next,
                                values: out,
                            };
                            return Some((items, exit));
                        }
                        _ => return None,
                    }
                }
                Link::Fork(f) if f.region == Region::If => {
                    let (t, tl, tb) = self.arm(f.labels[0])?;
                    let (e, el, eb) = self.arm(f.labels[1])?;
                    let join = self.visit(tb).filter(|_| tb == eb)?;
                    let Link::Fork(j) = &join.head else {
                        return None;
                    };
                    if j.region != Region::If || j.labels != [tl, el] {
                        return None;
                    }
                    items.push(Item::If(Box::new(If {
                        cond: &f.cond,
                        out: &f.values,
                        arms: [t, e],
                        assert: &j.cond,
                        join: &j.values,
                    })));
                    block = join;
                }
                Link::Fork(_) => return None,
            }
        }
    }

    /// The arm entered on `label`, with the label and block of the join
    /// it ends at.
    fn arm(&mut self, label: Label) -> Option<(Arm<'p>, Label, usize)> {
        let p: &'p Proc = self.p;
        let b = *self.heads.get(&label)?;
        let Link::Jump(l, head) = &p.blocks[b].head else {
            return None;
        };
        if *l != label {
            return None;
        }
        let (items, exit) = self.seq(b)?;
        let Exit::Join {
            label,
            block,
            values,
        } = exit
        else {
            return None;
        };
        let arm = Arm {
            head,
            items,
            tail: values,
        };
        Some((arm, label, block))
    }
}
