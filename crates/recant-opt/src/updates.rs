//! The e-graph pass (issue #152): the operand of every update `x op= e`
//! is saturated with the rules (`crate::saturate`), and the cheapest
//! operand extracted (`crate::extract`) replaces it when the module's
//! cost drops (`crate::cost::Cost::improves`, the rule of the linear pass).
//!
//! **Reversibility.** The new operand is built from `e`'s own classes, so
//! it reads only values `e` reads, never `x` (core R-CHK); the pass checks
//! this, and that the module stays well formed (`wf`), for each candidate.
//! An update whose operand's word leaves `x` as it is (`x += 0`,
//! `x rotl= 32`) is removed, and the rest of the block reads `x`'s value
//! from before it.
//!
//! A candidate is kept only when it is well formed, gives the same words
//! as the update on the interpreter from the sampled starts
//! (`crate::sample`), lowers the module's cost, and the caller's check
//! takes it (`recant ... --opt` passes the `rewrite` certificate there).
//! Updates are visited from a block's last to its first, so a removed one
//! leaves the others' places.

use crate::cost::{self, Cost};
use crate::egraph::EGraph;
use crate::emit;
use crate::extract::{self, Choice};
use crate::pass::Place;
use crate::rules::rules;
use crate::sample;
use crate::saturate::{self, Stop};
use recant_mir::ir::{Expr, Instr, Module, Value};
use recant_mir::wf;
use std::collections::HashMap;

/// What the pass did with one update.
#[derive(Clone, Debug)]
pub struct Saturated {
    /// The procedure's name.
    pub proc: String,
    /// The block's index.
    pub block: usize,
    /// The update's index in the block's body.
    pub at: usize,
    /// Its operand.
    pub old: Expr,
    /// Why saturation stopped.
    pub stop: Stop,
    /// The nodes of the saturated e-graph.
    pub nodes: usize,
    /// What extraction gave.
    pub choice: Option<Choice>,
    /// The module's cost before.
    pub before: Cost,
    /// The module's cost with the candidate, when it was well formed.
    pub after: Option<Cost>,
    /// Was it kept?
    pub accepted: bool,
}

/// A candidate: the module with the update rewritten, the update's new
/// code (one instruction, or none) and the value its target ends with.
pub struct Candidate {
    /// The module.
    pub module: Module,
    /// The new code.
    pub code: Vec<Instr>,
    /// The target's value after it.
    pub end: Value,
}

/// The values `e` reads, each once, in order.
fn reads(e: &Expr) -> Vec<Value> {
    let mut out = Vec::new();
    e.each_value(&mut |v| {
        if !out.contains(&v) {
            out.push(v);
        }
    });
    out
}

/// The candidate that makes `choice` of update `at` of block `k` of
/// `place` in `m`; `None` when it is not an update, or the new operand
/// reads the update's target.
pub fn rewrite(
    m: &Module,
    place: Place,
    k: usize,
    at: usize,
    choice: &Choice,
) -> Option<Candidate> {
    let mut out = m.clone();
    let b = &mut place.of_mut(&mut out).blocks[k];
    let Some(Instr::Update { op, dst, src, .. }) = b.body.get(at).cloned() else {
        return None;
    };
    let (code, end) = match choice {
        Choice::Operand(t) if t.reads(src) => return None,
        Choice::Operand(t) => {
            let new = Instr::Update {
                op,
                dst,
                src,
                e: t.clone(),
            };
            b.body[at] = new.clone();
            (vec![new], dst)
        }
        Choice::Drop => {
            b.body.remove(at);
            emit::rename_rest(b, at, &HashMap::from([(dst, src)]));
            (Vec::new(), src)
        }
    };
    Some(Candidate {
        module: out,
        code,
        end,
    })
}

/// [`optimize_with`] with no hook: the module, and what was done with each
/// update. A module that is not well formed is given back as it is.
pub fn optimize(m: &Module) -> (Module, Vec<Saturated>) {
    run(m, &mut |_, _| {}, &mut |_, _| true)
}

/// [`optimize`], showing `seen` every well-formed candidate module with
/// the module it rewrites (the certificates check each one, kept or not).
pub fn optimize_with(
    m: &Module,
    seen: &mut dyn FnMut(&Module, &Module),
) -> (Module, Vec<Saturated>) {
    run(m, seen, &mut |_, _| true)
}

/// [`optimize`], keeping a candidate only when `accept` also takes it
/// (given the module it rewrites and the candidate module).
pub fn optimize_checked(
    m: &Module,
    accept: &mut dyn FnMut(&Module, &Module) -> bool,
) -> (Module, Vec<Saturated>) {
    run(m, &mut |_, _| {}, accept)
}

/// The pass, with the hooks of [`optimize_with`] and [`optimize_checked`].
fn run(
    m: &Module,
    seen: &mut dyn FnMut(&Module, &Module),
    accept: &mut dyn FnMut(&Module, &Module) -> bool,
) -> (Module, Vec<Saturated>) {
    let mut cur = m.clone();
    let mut log = Vec::new();
    let Some(mut before) = cost::of(m) else {
        return (cur, log);
    };
    let vars = m.vars.len();
    for place in Place::all(m) {
        for k in 0..place.of(m).blocks.len() {
            for at in (0..place.of(&cur).blocks[k].body.len()).rev() {
                let Some(Instr::Update { op, dst, src, e }) =
                    place.of(&cur).blocks[k].body.get(at).cloned()
                else {
                    continue;
                };
                if matches!(e, Expr::Val(_)) {
                    continue;
                }
                let mut g = EGraph::new();
                let root = g.add_expr(&e);
                let stop = saturate::saturate(&mut g, rules());
                let choice = match stop {
                    Stop::Conflict => None,
                    _ => extract::best(&g, root, vars, op, &e),
                };
                let mut entry = Saturated {
                    proc: place.of(&cur).name.clone(),
                    block: k,
                    at,
                    old: e.clone(),
                    stop,
                    nodes: g.size(),
                    choice: choice.clone(),
                    before,
                    after: None,
                    accepted: false,
                };
                let cand = choice
                    .as_ref()
                    .and_then(|c| rewrite(&cur, place, k, at, c))
                    .filter(|c| wf::check(&c.module).is_ok());
                if let Some(c) = cand {
                    seen(&cur, &c.module);
                    let mut inputs = vec![src];
                    inputs.extend(reads(&e));
                    let mut outputs = inputs.clone();
                    outputs[0] = dst;
                    let mut ends = inputs.clone();
                    ends[0] = c.end;
                    let old = [Instr::Update { op, dst, src, e }];
                    entry.after = cost::of(&c.module);
                    entry.accepted = sample::agrees(&inputs, &outputs, &old, &c.code, &ends)
                        && entry.after.is_some_and(|a| a.improves(&before))
                        && accept(&cur, &c.module);
                    if entry.accepted {
                        cur = c.module;
                        before = entry.after.unwrap_or(before);
                    }
                }
                log.push(entry);
            }
        }
    }
    (cur, log)
}
