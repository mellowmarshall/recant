//! The structure check: control flow is the image of structured `if`s and
//! loops. A walk from `begin` gives each block the stack of regions it is
//! in; every way into a block must give the same stack.
//!
//! - An `if` fork (a tail) puts `If(fork, arm)` on the stack of each arm
//!   (`fork` names the fork, `arm` is true for the true arm). An `if` join
//!   (a head) takes it off: the true arm must land on its true label and
//!   the false arm on its false label, from the same fork. So the two arms
//!   of one fork meet at one join, each on its own label.
//! - A loop's top (a head with labels `[in, back]`, entered by `in`) puts
//!   `Loop(back, Body)` on the stack. The loop's exit (a tail) needs
//!   `Loop(_, Body)` on top: its true label leaves the loop (the entry comes
//!   off), its false label goes on with `Loop(back, Return)`. A jump to
//!   `back` needs `Loop(back, Return)` on top. So a loop is `top; b; exit;
//!   r; back`, with one exit, and every return to the top passes the exit
//!   once.
//! - `end` needs the empty stack, and every block must be reached.
//!
//! So every cycle passes a loop's exit on its false label, which spends one
//! unit of iteration budget: a run of a checked procedure ends. The
//! interpreter's loop frames are this stack's `Loop` entries.

use crate::ir::{Label, Link, Proc, Region};
use std::collections::HashMap;

/// The part of a loop a block is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Between the top and the exit (`b`).
    Body,
    /// Between the exit and the back edge (`r`).
    Return,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    /// An `if` arm: the fork's true label, and whether this is the true arm.
    If(Label, bool),
    /// A loop: its back label, and the part.
    Loop(Label, Phase),
}

/// The stack a block is reached with (the key every way in must agree on)
/// and the stack inside it, or what is wrong.
fn enter(head: &Link, via: Option<Label>, arrival: Vec<Scope>) -> Result<[Vec<Scope>; 2], &str> {
    let mut outer = arrival.clone();
    let top = outer.pop();
    match (head, via) {
        (Link::Ends(_), None) | (Link::Jump(..), Some(_)) => Ok([arrival.clone(), arrival]),
        (Link::Fork(f), Some(l)) => match (f.region, top) {
            (Region::If, Some(Scope::If(fork, arm))) if arm == (l == f.labels[0]) => {
                let mut key = outer.clone();
                key.push(Scope::If(fork, true));
                Ok([key, outer])
            }
            (Region::If, _) => Err("an if join reached other than by the arms of one fork"),
            (Region::Loop, _) if l == f.labels[0] => {
                let mut inner = arrival.clone();
                inner.push(Scope::Loop(f.labels[1], Phase::Body));
                Ok([arrival, inner])
            }
            (Region::Loop, Some(Scope::Loop(back, Phase::Return))) if back == f.labels[1] => {
                let mut inner = outer.clone();
                inner.push(Scope::Loop(back, Phase::Body));
                Ok([outer, inner])
            }
            (Region::Loop, _) => {
                Err("a loop's back edge comes from outside the loop's return part")
            }
        },
        _ => Err("the head does not match the way into the block"),
    }
}

/// Check the structure of `p`, whose labels land on the blocks `heads`
/// gives, from the `begin` block. Each error names a block.
pub fn check(
    p: &Proc,
    heads: &HashMap<Label, usize>,
    begin: usize,
    errs: &mut Vec<(usize, String)>,
) {
    let mut key: Vec<Option<Vec<Scope>>> = vec![None; p.blocks.len()];
    let mut work: Vec<(usize, Option<Label>, Vec<Scope>)> = vec![(begin, None, Vec::new())];
    while let Some((b, via, arrival)) = work.pop() {
        let block = &p.blocks[b];
        let [k, mut inner] = match enter(&block.head, via, arrival) {
            Ok(ks) => ks,
            Err(e) => {
                errs.push((b, e.to_string()));
                continue;
            }
        };
        match &key[b] {
            Some(old) if *old != k => {
                errs.push((b, "two ways into the block are in different regions".into()));
                continue;
            }
            Some(_) => continue,
            None => key[b] = Some(k),
        }
        let mut to = |l: &Label, s: Vec<Scope>| match heads.get(l) {
            Some(&h) => work.push((h, Some(*l), s)),
            None => errs.push((b, format!("L{} lands nowhere", l.0))),
        };
        match &block.tail {
            Link::Ends(_) if inner.is_empty() => {}
            Link::Ends(_) => errs.push((b, "`end` inside an if or a loop".into())),
            Link::Jump(l, _) => to(l, inner),
            Link::Fork(f) => match (f.region, inner.pop()) {
                (Region::If, top) => {
                    inner.extend(top);
                    for (l, arm) in [(f.labels[0], true), (f.labels[1], false)] {
                        let mut s = inner.clone();
                        s.push(Scope::If(f.labels[0], arm));
                        to(&l, s);
                    }
                }
                (Region::Loop, Some(Scope::Loop(back, Phase::Body))) => {
                    to(&f.labels[0], inner.clone());
                    inner.push(Scope::Loop(back, Phase::Return));
                    to(&f.labels[1], inner);
                }
                (Region::Loop, _) => errs.push((b, "a loop exit outside a loop's body".into())),
            },
        }
    }
    for (b, k) in key.iter().enumerate() {
        if k.is_none() {
            errs.push((b, "the block is not reached from `begin`".into()));
        }
    }
}
