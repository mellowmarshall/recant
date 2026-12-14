//! Exact callee register footprints for `Instr::Call` scheduling hazards in
//! the Pass 3 reversible R-MIR scheduler (`crate::sched`, issues #909, #27,
//! #36, #12).
//!
//! A call site is **exact** when all of these hold, else it stays a full
//! scheduling barrier ([`crate::sched::dag::HazardKind::CallBarrier`]):
//!
//! - the callee index exists in `Module::procs`;
//! - the callee is `pure_inplace` per [`call_ancilla::summarize`]: no `Mem`,
//!   no `Flag`, and every block tail and nested call passes each store slot
//!   in place, transitively (so its slot footprint is expressed in the
//!   caller's slot space);
//! - the callee is not recursive (no procedure on any call path from it
//!   calls it again);
//! - the call site passes every store slot in place (`args[s]` lives in
//!   slot `s`) and defines one result per store variable.
//!
//! An exact call reads every slot in the callee's transitive `touch` set
//! and writes every slot in its transitive `writes` set. `writes` is used
//! (not the net `modified` set) so that zero-bracketed callee locals keep
//! their WAW/RAW edges and soundness never depends on the zero-assertion
//! analysis. Both sets are identical for `call` and `uncall` (the inverse
//! touches the exact same slots), so `Dir::Backward` call sites need no
//! separate handling.
//!
//! **Stops and memory.** Any call can stop (`SFuel` at the least, and
//! `SAssert` from a callee's assertions), and any `Instr::Mem` can stop with
//! `SMem`, so exact calls stay totally ordered with every other call and
//! every data-memory access ([`crate::sched::dag::HazardKind::CallOrder`]).
//! Only register updates and swaps, which cannot stop on a module that
//! passes `park::check`, move across an exact call.
//!
//! **SSA rethreading.** At the R-MIR value level a call consumes one value
//! per store slot and defines one per slot, even for slots its callee never
//! touches, so moving an update across an exact call changes which SSA value
//! it consumes (the word is the same: an untouched slot leaves the callee
//! unchanged). [`rethread`] applies a schedule order to a block and renames
//! every consumed or read value to the live value of its slot at the new
//! position (and the tail likewise), which is the identity on every order
//! that moves nothing across a call.
//!
//! **Call-site ancilla pairs.** Every instruction that writes a slot the
//! callee touches stays on the same side of the call, so the
//! `call p; ...; uncall p` windows of [`crate::ancilla::regions_in`] keep
//! the same set of footprint writers and remain valid after scheduling.

use crate::{ancilla, call_ancilla};
use recant_mir::ir::{Block, Expr, Instr, Link, Module, Value};
use std::collections::HashMap;

/// The exact slot footprint of one callee, in caller slot space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Footprint {
    /// Sorted store slots the callee may read (transitive `touch`).
    pub reads: Vec<usize>,
    /// Sorted store slots the callee may write (transitive `writes`).
    pub writes: Vec<usize>,
}

/// Per-procedure exact footprints of a module (`None` = barrier fallback).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Footprints {
    procs: Vec<Option<Footprint>>,
}

/// Indices set in a footprint bit vector, ascending.
fn set_slots(bits: &[bool]) -> Vec<usize> {
    bits.iter()
        .enumerate()
        .filter_map(|(s, &b)| b.then_some(s))
        .collect()
}

/// Direct callee indices of every procedure (out-of-range indices kept).
fn call_graph(m: &Module) -> Vec<Vec<usize>> {
    m.procs
        .iter()
        .map(|p| {
            let mut out: Vec<usize> = Vec::new();
            for b in &p.blocks {
                for i in &b.body {
                    if let Instr::Call { proc, .. } = i
                        && !out.contains(proc)
                    {
                        out.push(*proc);
                    }
                }
            }
            out
        })
        .collect()
}

/// True when procedure `start` can reach itself through one or more calls.
fn recursive(graph: &[Vec<usize>], start: usize) -> bool {
    let mut seen = vec![false; graph.len()];
    let mut stack: Vec<usize> = graph[start].clone();
    while let Some(q) = stack.pop() {
        if q == start {
            return true;
        }
        if q >= graph.len() || seen[q] {
            continue;
        }
        seen[q] = true;
        stack.extend(graph[q].iter().copied());
    }
    false
}

impl Footprints {
    /// No module context: every call site is a full barrier.
    pub fn opaque() -> Footprints {
        Footprints::default()
    }

    /// Exact footprints of every eligible procedure of `m` via
    /// [`call_ancilla::summarize`] (see the module documentation).
    pub fn of(m: &Module) -> Footprints {
        let graph = call_graph(m);
        let procs = call_ancilla::summarize(m)
            .into_iter()
            .enumerate()
            .map(|(i, sum)| {
                (sum.pure_inplace && !recursive(&graph, i)).then(|| Footprint {
                    reads: set_slots(&sum.touch),
                    writes: set_slots(&sum.writes),
                })
            })
            .collect();
        Footprints { procs }
    }

    /// The exact footprint of procedure `proc`, if it has one.
    pub fn proc(&self, proc: usize) -> Option<&Footprint> {
        self.procs.get(proc).and_then(Option::as_ref)
    }

    /// The exact footprint of call site `ins` in a block whose value-to-slot
    /// map is `slot` with `vars` store variables, or `None` when the site
    /// must stay a full barrier.
    pub fn site(
        &self,
        ins: &Instr,
        slot: &HashMap<Value, usize>,
        vars: usize,
    ) -> Option<&Footprint> {
        let Instr::Call {
            proc,
            args,
            results,
            ..
        } = ins
        else {
            return None;
        };
        if results.len() != vars || !call_ancilla::in_place(args, slot, vars) {
            return None;
        }
        let fp = self.proc(*proc)?;
        let in_range = |v: &[usize]| v.last().is_none_or(|&s| s < vars);
        (in_range(&fp.reads) && in_range(&fp.writes)).then_some(fp)
    }
}

fn rename_expr(e: &mut Expr, f: &impl Fn(Value) -> Value) {
    match e {
        Expr::Lit(_) => {}
        Expr::Val(v) => *v = f(*v),
        Expr::Bin(_, a, b) => {
            rename_expr(a, f);
            rename_expr(b, f);
        }
        Expr::Not(a) | Expr::Shift(_, a, _) => rename_expr(a, f),
        Expr::Wide(_, args) => args.iter_mut().for_each(|a| rename_expr(a, f)),
    }
}

/// Rename every value `ins` consumes or reads with `f` (never its results).
fn rename_inputs(ins: &mut Instr, f: &impl Fn(Value) -> Value) {
    match ins {
        Instr::Update { src, e, .. } => {
            *src = f(*src);
            rename_expr(e, f);
        }
        Instr::Mem { src, addr, .. } => {
            *src = f(*src);
            rename_expr(addr, f);
        }
        Instr::Flag { src, .. } => *src = f(*src),
        Instr::Swap { src, .. } => *src = (f(src.0), f(src.1)),
        Instr::Call { args, .. } => args.iter_mut().for_each(|v| *v = f(*v)),
    }
}

/// Record the values `ins` defines as the live values of their slots.
fn define(cur: &mut [Value], slot: &HashMap<Value, usize>, ins: &Instr) {
    let mut set = |v: Value| {
        if let Some(&s) = slot.get(&v) {
            cur[s] = v;
        }
    };
    match ins {
        Instr::Update { dst, .. } | Instr::Mem { dst, .. } | Instr::Flag { dst, .. } => set(*dst),
        Instr::Swap { dst, .. } => {
            set(dst.0);
            set(dst.1);
        }
        Instr::Call { results, .. } => results.iter().for_each(|&v| set(v)),
    }
}

/// `orig` with its body permuted by `order` (`new[k] = orig.body[order[k]]`)
/// and every consumed or read value (and every tail value) rethreaded to the
/// live value of its slot at its new position (see the module docs).
///
/// **Precondition:** `orig` comes from a well-formed module and `order` is a
/// topological order of its [`crate::sched::dag::Dag`] built with exact
/// footprints from that module.
pub fn rethread(orig: &Block, order: &[usize]) -> Block {
    let slot = ancilla::slots(orig);
    let mut cur: Vec<Value> = orig.head.values().to_vec();
    let mut body = Vec::with_capacity(order.len());
    for &i in order {
        let mut ins = orig.body[i].clone();
        {
            let live = |v: Value| slot.get(&v).map_or(v, |&s| cur[s]);
            rename_inputs(&mut ins, &live);
        }
        define(&mut cur, &slot, &ins);
        body.push(ins);
    }
    let live = |v: Value| slot.get(&v).map_or(v, |&s| cur[s]);
    let mut tail = orig.tail.clone();
    match &mut tail {
        Link::Ends(vs) | Link::Jump(_, vs) => vs.iter_mut().for_each(|v| *v = live(*v)),
        Link::Fork(f) => {
            rename_expr(&mut f.cond, &live);
            f.values.iter_mut().for_each(|v| *v = live(*v));
        }
    }
    Block {
        head: orig.head.clone(),
        body,
        tail,
    }
}
