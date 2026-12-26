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

use crate::cost::{self, Cost, Costed};
use crate::egraph::EGraph;
use crate::emit;
use crate::extract::{self, Choice};
use crate::pass::Place;
use crate::pipeline;
use crate::rules::rules;
use crate::sample;
use crate::saturate::{self, Stop};
use crate::shape::{Check, Shape};
use recant_mir::ir::{Expr, Instr, Module, UpdateOp, Value};
use std::collections::HashMap;
use std::sync::Arc;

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
    /// The nodes added to the e-graph (`EGraph::size`).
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

/// A candidate: the module with the update rewritten, the update, its new
/// code (one instruction, or none) and the value its target ends with.
pub struct Candidate {
    /// The module (shared with its cost, `crate::cost::Costed::changed`).
    pub module: Arc<Module>,
    /// The procedure it changes.
    pub place: Place,
    /// The update it replaces.
    pub old: Instr,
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
/// Not guarded against park flags: it makes what it is asked for, and
/// only the optimizers (`optimize`, `optimize_with`, `optimize_checked`)
/// refuse a module that parks.
pub fn rewrite(
    m: &Module,
    place: Place,
    k: usize,
    at: usize,
    choice: &Choice,
) -> Option<Candidate> {
    // the one block it changes is copied, and only for an update there;
    // the others stay shared with `m`
    let mut out = m.clone();
    let old = place.of_mut(&mut out).blocks[k].body.get(at).cloned()?;
    let Instr::Update { op, dst, src, .. } = old else {
        return None;
    };
    let b = Arc::make_mut(&mut place.of_mut(&mut out).blocks[k]);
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
        module: Arc::new(out),
        place,
        old,
        code,
        end,
    })
}

/// Why the pass's own checks refuse a candidate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// It gives other words than the update from a sampled start
    /// (`crate::sample`).
    Differs,
    /// The module's cost does not drop below `before`
    /// (`crate::cost::Cost::improves`).
    Costs,
}

/// The cost of candidate `c`'s module (`None` when `c` fails the sampled
/// check or is not well formed), and whether the pass's own checks keep it
/// against the module it rewrites, costed as `before`: the sampled check,
/// then the cost rule.
pub fn admit(before: &Costed, c: &Candidate) -> (Option<Costed>, Result<(), Refused>) {
    if !matches!(c.old, Instr::Update { .. }) {
        return (None, Err(Refused::Differs));
    }
    if !agrees(&c.old, &c.code, c.end) {
        return (None, Err(Refused::Differs));
    }
    let after = before.changed(&c.module, c.place);
    let outcome = if after
        .as_ref()
        .is_some_and(|a| a.cost.improves(&before.cost))
    {
        Ok(())
    } else {
        Err(Refused::Costs)
    };
    (after, outcome)
}

/// Does `code`, whose target ends with value `end`, give the same words
/// as the update `old` from every sampled start (`crate::sample`)?
pub(crate) fn agrees(old: &Instr, code: &[Instr], end: Value) -> bool {
    let Instr::Update { dst, src, e, .. } = old else {
        return false;
    };
    let mut inputs = vec![*src];
    inputs.extend(reads(e));
    let mut outputs = inputs.clone();
    outputs[0] = *dst;
    let mut ends = inputs.clone();
    ends[0] = end;
    sample::agrees(&inputs, &outputs, std::slice::from_ref(old), code, &ends)
}

/// [`admit`]'s verdict on a candidate whose sampled check gave `agrees`,
/// costed as `after`.
fn verdict(before: &Costed, agrees: bool, after: Option<&Costed>) -> Result<(), Refused> {
    match (agrees, after.is_some_and(|a| a.cost.improves(&before.cost))) {
        (false, _) => Err(Refused::Differs),
        (true, false) => Err(Refused::Costs),
        (true, true) => Ok(()),
    }
}

/// [`optimize_with`] with no hook: the module, and what was done with each
/// update. A module that is not well formed is given back as it is.
pub fn optimize(m: &Module) -> (Module, Vec<Saturated>) {
    run(m, None, &mut |_, _| {}, &mut |_, _| true)
}

/// [`optimize`], showing `seen` every well-formed candidate module with
/// the module it rewrites (the certificates check each one, kept or not).
pub fn optimize_with(
    m: &Module,
    seen: &mut dyn FnMut(&Module, &Module),
) -> (Module, Vec<Saturated>) {
    run(m, None, seen, &mut |_, _| true)
}

/// [`optimize`], keeping a candidate only when `accept` also takes it
/// (given the module it rewrites and the candidate module).
pub fn optimize_checked(
    m: &Module,
    accept: &mut dyn FnMut(&Module, &Module) -> bool,
) -> (Module, Vec<Saturated>) {
    run(m, None, &mut |_, _| {}, accept)
}

/// [`optimize_checked`] for `crate::pipeline` (#26): a module with a park
/// flag is rewritten too, while the park-flag check finds no fault in it
/// (`crate::pipeline::parks_safe`), and each candidate kept has the same
/// park flags at every barrier (`crate::pipeline::flags_kept`, #1049).
pub(crate) fn optimize_parked(
    m: &Module,
    guard: Option<&pipeline::FlagGuard>,
    accept: &mut dyn FnMut(&Module, &Module) -> bool,
) -> (Module, Vec<Saturated>) {
    run(m, guard, &mut |_, _| {}, accept)
}

/// What the pass found for an operand's shape (`crate::shape`): why
/// saturation stopped, the e-graph's size, the choice, and the last
/// sampled check, renamed, with its result.
struct Found {
    stop: Stop,
    nodes: usize,
    choice: Option<Choice>,
    checked: Option<(Check, bool)>,
}

/// Saturation and extraction of the update `x op= e` in a module of
/// `vars` store variables.
fn saturated(op: UpdateOp, e: &Expr, vars: usize) -> Found {
    if let Expr::Lit(k) = *e {
        let choice = (recant_mir::eval::apply(op, 1, k) == 1).then_some(Choice::Drop);
        return Found {
            stop: Stop::Saturated,
            nodes: 1,
            choice,
            checked: None,
        };
    }
    let mut g = EGraph::new();
    let root = g.add_expr(e);
    let stop = saturate::saturate(&mut g, rules());
    let choice = match stop {
        Stop::Conflict => None,
        _ => extract::best(&g, root, vars, op, e),
    };
    Found {
        stop,
        nodes: g.size(),
        choice,
        checked: None,
    }
}

/// [`agrees`] for candidate `c`, whose operand has shape `shape`: kept in
/// `found` by the check renamed (`crate::shape::Shape::check`).
fn agrees_as(shape: &Shape, found: &mut Found, c: &Candidate) -> bool {
    let Some(k) = shape.check(&c.old, &c.code, c.end) else {
        return agrees(&c.old, &c.code, c.end);
    };
    match &found.checked {
        Some((seen, a)) if *seen == k => *a,
        _ => {
            let a = agrees(&k.old, &k.code, k.end);
            found.checked = Some((k, a));
            a
        }
    }
}

fn reads_preserved(place: Place, old: &Instr, choice: &Choice, main_borrowed: bool) -> bool {
    let Instr::Update { e, .. } = old else {
        return false;
    };
    match choice {
        Choice::Drop => place == Place::Main && !main_borrowed,
        Choice::Operand(t) => {
            let old_r = reads(e);
            let new_r = reads(t);
            match place {
                Place::Main if !main_borrowed => new_r.iter().all(|v| old_r.contains(v)),
                _ => old_r.len() == new_r.len() && old_r.iter().all(|v| new_r.contains(v)),
            }
        }
    }
}

/// The pass, with the hooks of [`optimize_with`] and [`optimize_checked`].
/// Each operand's shape is saturated once, and its sampled check run once
/// (`crate::shape`).
fn run(
    m: &Module,
    guard: Option<&pipeline::FlagGuard>,
    seen: &mut dyn FnMut(&Module, &Module),
    accept: &mut dyn FnMut(&Module, &Module) -> bool,
) -> (Module, Vec<Saturated>) {
    let mut log = Vec::new();
    // the pass models no park flags: a module that parks is given back as
    // it is (#319), but by the pipeline's entry, which rewrites it while
    // the park-flag check finds no fault (`crate::pipeline`, #26)
    if pipeline::tracks_charge(m) && guard.is_none() {
        return (m.clone(), log);
    }
    let Some(mut before) = cost::costed(m) else {
        return (m.clone(), log);
    };
    // the module the candidates rewrite, shared with `before`'s check
    let mut cur = Arc::new(m.clone());
    let mut sweep = Sweep {
        vars: m.vars.len(),
        shapes: HashMap::new(),
        log: &mut log,
        seen,
        accept,
    };
    for place in Place::all(m) {
        let Some(g) = guard else {
            sweep.place(place, None, &mut cur, &mut before, None);
            continue;
        };
        let len0 = sweep.log.len();
        let defer = !(place == Place::Main && !g.main_borrowed);
        let mut snapshot = None;
        let deferred = sweep.place(
            place,
            Some((g, defer)),
            &mut cur,
            &mut before,
            defer.then_some(&mut snapshot),
        );
        if deferred || cfg!(debug_assertions) {
            let ok = before
                .check(&cur, place)
                .0
                .is_ok_and(|chk| g.allows(&chk, place));
            debug_assert!(deferred || ok);
            if !ok {
                if let Some((cur0, before0)) = snapshot {
                    (cur, before) = (cur0, before0);
                }
                sweep.log.truncate(len0);
                sweep.place(place, Some((g, false)), &mut cur, &mut before, None);
            }
        }
    }
    drop(before);
    (Arc::unwrap_or_clone(cur), log)
}

struct Sweep<'a> {
    vars: usize,
    shapes: HashMap<(UpdateOp, Expr), Found>,
    log: &'a mut Vec<Saturated>,
    seen: &'a mut dyn FnMut(&Module, &Module),
    accept: &'a mut dyn FnMut(&Module, &Module) -> bool,
}

impl Sweep<'_> {
    fn place(
        &mut self,
        place: Place,
        guard: Option<(&pipeline::FlagGuard, bool)>,
        cur: &mut Arc<Module>,
        before: &mut Costed,
        mut snapshot: Option<&mut Option<(Arc<Module>, Costed)>>,
    ) -> bool {
        let mut deferred = false;
        for k in 0..place.of(cur).blocks.len() {
            if pipeline::block_skips(&place.of(cur).blocks[k]) {
                continue;
            }
            for at in (0..place.of(cur).blocks[k].body.len()).rev() {
                let Some(Instr::Update { op, e, .. }) =
                    place.of(cur).blocks[k].body.get(at).cloned()
                else {
                    continue;
                };
                if matches!(e, Expr::Val(_)) || e.can_assert() {
                    continue;
                }
                let shape = Shape::of(&e);
                let vars = self.vars;
                let found = self
                    .shapes
                    .entry((op, shape.expr.clone()))
                    .or_insert_with(|| saturated(op, &shape.expr, vars));
                let (stop, nodes) = (found.stop, found.nodes);
                let choice = found.choice.as_ref().map(|c| shape.back(c));
                let mut entry = Saturated {
                    proc: place.of(cur).name.clone(),
                    block: k,
                    at,
                    old: e.clone(),
                    stop,
                    nodes,
                    choice: choice.clone(),
                    before: before.cost,
                    after: None,
                    accepted: false,
                };
                let cand = choice.as_ref().and_then(|c| rewrite(cur, place, k, at, c));
                // costed once: `None` exactly where it is not well formed
                if let Some(c) = cand
                    && let Some((after, chk)) = before.changed_checked(&c.module, c.place)
                {
                    (self.seen)(cur, &c.module);
                    let agrees = agrees_as(&shape, found, &c);
                    let verdict = verdict(before, agrees, Some(&after));
                    entry.after = Some(after.cost);
                    let mut defers = false;
                    let flags_ok = verdict.is_ok()
                        && guard.is_none_or(|(g, defer)| {
                            let preserved = choice.as_ref().is_some_and(|ch| {
                                reads_preserved(place, &c.old, ch, g.main_borrowed)
                            });
                            defers = defer && !preserved;
                            preserved || defer || g.allows(&chk, place)
                        });
                    drop(chk);
                    entry.accepted = flags_ok && (self.accept)(cur, &c.module);
                    if entry.accepted {
                        if let Some(snap) = snapshot.as_deref_mut()
                            && snap.is_none()
                        {
                            *snap = Some((Arc::clone(cur), before.clone()));
                        }
                        deferred |= defers;
                        *cur = c.module;
                        *before = after;
                    }
                }
                self.log.push(entry);
            }
        }
        deferred
    }
}
