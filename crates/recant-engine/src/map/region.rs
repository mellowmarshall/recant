//! The structured control of one procedure (slices 4 and 7): its blocks
//! as a tree of straight-line code, structured `if`s and structured
//! loops.
//!
//! A procedure has this shape when, from its `begin` block, every tail is
//! `end`, a jump to a block that a jump enters (the code goes on there),
//! a jump to an `if` join (an arm ends), an `if` fork whose two arms
//! (each entered by a jump head on the fork's label) end at one join, the
//! true arm on the join's true label and the false arm on its false
//! label (the code then goes on in the join block), or a jump to a loop's
//! entry label whose top (`Region::Loop` head) runs a body to one
//! `Region::Loop` exit fork whose false label enters a return part that
//! jumps back to the top's back label, and whose true label continues
//! after the loop. Every block is part of the tree once. Any other layout
//! is not this shape ([`tree`] gives `None`; the walk refuses it with
//! `MapError::Control`).

use recant_mir::ir::{Block, Expr, Fork, Instr, Label, Link, Proc, Region, Value};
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
    /// A structured loop.
    Loop(Box<Loop<'p>>),
}

/// A structured loop: entry jump, top assertion, body, exit condition,
/// return part and continuation head.
pub(super) struct Loop<'p> {
    /// The values the entry jump passes.
    pub(super) enter: &'p [Value],
    /// The entry assertion, over `head`.
    pub(super) entry: &'p Expr,
    /// The values the loop top defines.
    pub(super) head: &'p [Value],
    /// The body `b`.
    pub(super) body: Vec<Item<'p>>,
    /// The exit condition, over `exit`.
    pub(super) until: &'p Expr,
    /// The values the exit fork passes.
    pub(super) exit: &'p [Value],
    /// The return part `r`.
    pub(super) ret: Arm<'p>,
    /// The values the block after the loop defines.
    pub(super) after: &'p [Value],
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
    /// At a loop exit fork.
    Until {
        cond: &'p Expr,
        values: &'p [Value],
        out: Label,
        ret: Label,
    },
    /// By a back-edge jump on `label` to the loop top `block`.
    LoopBack {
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

/// The tree of `p`, or `None` if `p` is not straight-line code,
/// structured `if`s and structured loops.
pub(super) fn tree(p: &Proc) -> Option<Tree<'_>> {
    let mut heads = HashMap::new();
    let mut begin = None;
    for (i, b) in p.blocks.iter().enumerate() {
        if matches!(&b.head, Link::Ends(_)) && begin.replace(i).is_some() {
            return None;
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

    /// The sequence from block `b` on, to `end`, a join, a loop exit or
    /// a loop back-edge.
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
                        Link::Fork(f) if f.region == Region::Loop && *l == f.labels[1] => {
                            let exit = Exit::LoopBack {
                                label: *l,
                                block: next,
                                values: out,
                            };
                            return Some((items, exit));
                        }
                        Link::Fork(f) if f.region == Region::Loop && *l == f.labels[0] => {
                            let (lp, cont) = self.loop_region(out, next, f)?;
                            items.push(Item::Loop(Box::new(lp)));
                            block = cont;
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
                Link::Fork(f) if f.region == Region::Loop => {
                    let exit = Exit::Until {
                        cond: &f.cond,
                        values: &f.values,
                        out: f.labels[0],
                        ret: f.labels[1],
                    };
                    return Some((items, exit));
                }
                Link::Fork(_) => return None,
            }
        }
    }

    /// A structured loop entered on `top` (with top fork `f`) by `enter`,
    /// returning the loop and the already-visited continuation block after
    /// its exit label.
    fn loop_region(
        &mut self,
        enter: &'p [Value],
        top: usize,
        f: &'p Fork,
    ) -> Option<(Loop<'p>, &'p Block)> {
        let p: &'p Proc = self.p;
        let (body, exit) = self.seq(top)?;
        let Exit::Until {
            cond: until,
            values: exit_vals,
            out,
            ret: ret_label,
        } = exit
        else {
            return None;
        };
        let rb = *self.heads.get(&ret_label)?;
        let Link::Jump(rl, ret_head) = &p.blocks[rb].head else {
            return None;
        };
        if *rl != ret_label {
            return None;
        }
        let (ret_items, ret_exit) = self.seq(rb)?;
        let Exit::LoopBack {
            label: back_label,
            block: back_block,
            values: ret_tail,
        } = ret_exit
        else {
            return None;
        };
        if back_block != top || back_label != f.labels[1] {
            return None;
        }
        let ob = *self.heads.get(&out)?;
        let cont = self.visit(ob)?;
        let Link::Jump(ol, after) = &cont.head else {
            return None;
        };
        if *ol != out {
            return None;
        }
        let lp = Loop {
            enter,
            entry: &f.cond,
            head: &f.values,
            body,
            until,
            exit: exit_vals,
            ret: Arm {
                head: ret_head,
                items: ret_items,
                tail: ret_tail,
            },
            after,
        };
        Some((lp, cont))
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
