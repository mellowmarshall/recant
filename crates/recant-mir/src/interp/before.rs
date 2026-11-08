//! The store before the step a run stopped at ([`super::run_before_stop`]):
//! a test's reference for what a compiled program may hold at a stop (the
//! backend's memory test, #332). Before each step of `main`'s activation
//! (an instruction or a block's end, in run order) the run keeps `main`'s
//! store; a stop in a callee keeps the store before `main`'s call.
//!
//! The store is read from the live values by their variables: a value of a
//! block's head is the variable of its place there, and an instruction's
//! new value is its consumed value's variable (a swap's `dst.k` that of
//! `src.k`, a call's result `k` that of argument `k`). This assumes that
//! every block head lists the store in order, as the lowering writes it:
//! `wf` checks a link's width, not its order. A value whose variable this
//! does not find leaves the state out ([`Before::state`] `None`).
//!
//! **What a step may change before it stops.** An R-MIR step stops before
//! any effect, so an instruction or a block's end that stops has written
//! nothing. A call that stops in its callee has run part of it: it may
//! have written any variable the callee can write, through its own calls
//! (its static footprint, [`Footprint`]).

use super::{Cell, State};
use crate::ids::IdMap;
use crate::invert::Oriented;
use crate::ir::{Expr, Instr, Link, Module, Proc, Value};
use std::collections::{BTreeSet, HashMap};

/// The variable of each value of `p` (module doc).
fn variables(p: &Proc) -> HashMap<Value, usize> {
    let mut var = HashMap::new();
    for b in &p.blocks {
        for (i, v) in b.head.values().iter().enumerate() {
            var.insert(*v, i);
        }
        for i in &b.body {
            let pairs: Vec<(Value, Value)> = match i {
                Instr::Update { dst, src, .. }
                | Instr::Mem { dst, src, .. }
                | Instr::Flag { dst, src, .. } => vec![(*src, *dst)],
                Instr::Swap { dst, src } => vec![(src.0, dst.0), (src.1, dst.1)],
                Instr::Call { args, results, .. } => {
                    args.iter().copied().zip(results.iter().copied()).collect()
                }
            };
            for (s, d) in pairs {
                if let Some(k) = var.get(&s).or_else(|| var.get(&d)).copied() {
                    var.insert(s, k);
                    var.insert(d, k);
                }
            }
        }
    }
    var
}

/// The variables a procedure can read and write, through its own calls.
#[derive(Clone, Debug, Default)]
struct Footprint {
    reads: BTreeSet<usize>,
    writes: BTreeSet<usize>,
}

/// The variables `e` reads.
fn expr(var: &HashMap<Value, usize>, e: &Expr, out: &mut BTreeSet<usize>) {
    e.each_value(&mut |v| out.extend(var.get(&v)));
}

/// The footprint of every procedure of `m`: a procedure on a cycle of
/// calls (recursion) reads and writes every variable.
fn footprints(m: &Module) -> Vec<Footprint> {
    let n = m.vars.len();
    let all = Footprint {
        reads: (0..n).collect(),
        writes: (0..n).collect(),
    };
    let mut done: Vec<Option<Footprint>> = vec![None; m.procs.len()];
    fn visit(
        m: &Module,
        k: usize,
        done: &mut Vec<Option<Footprint>>,
        on: &mut Vec<usize>,
        all: &Footprint,
    ) -> Footprint {
        if let Some(f) = &done[k] {
            return f.clone();
        }
        if on.contains(&k) {
            return all.clone();
        }
        on.push(k);
        let p = &m.procs[k];
        let var = variables(p);
        let mut f = Footprint::default();
        for b in &p.blocks {
            for link in [&b.head, &b.tail] {
                if let Link::Fork(fk) = link {
                    expr(&var, &fk.cond, &mut f.reads);
                }
            }
            for i in &b.body {
                let step = instr(&var, view(i), &mut |q| visit(m, q, done, on, all));
                f.reads.extend(step.reads);
                f.writes.extend(step.writes);
            }
        }
        on.pop();
        done[k] = Some(f.clone());
        f
    }
    (0..m.procs.len())
        .map(|k| visit(m, k, &mut done, &mut Vec::new(), &all))
        .collect()
}

/// An instruction as its footprint reads it: what it consumes, the
/// expression it reads, or the call it makes.
enum View<'a> {
    One(Value, Option<&'a Expr>),
    Two(Value, Value),
    Call(usize, &'a [Value]),
}

fn view(i: &Instr) -> View<'_> {
    match i {
        Instr::Update { src, e, .. } | Instr::Mem { src, addr: e, .. } => View::One(*src, Some(e)),
        Instr::Flag { src, .. } => View::One(*src, None),
        Instr::Swap { src, .. } => View::Two(src.0, src.1),
        Instr::Call { proc, args, .. } => View::Call(*proc, args),
    }
}

fn view_of<'a>(i: &Oriented<'a>) -> View<'a> {
    match *i {
        Oriented::Update { src, e, .. } | Oriented::Mem { src, addr: e, .. } => {
            View::One(src, Some(e))
        }
        Oriented::Flag { src, .. } => View::One(src, None),
        Oriented::Swap { src, .. } => View::Two(src.0, src.1),
        Oriented::Call { proc, args, .. } => View::Call(proc, args),
    }
}

/// The footprint of one instruction, a call's from its callee's
/// (`callee`), in the caller's variables.
fn instr(
    var: &HashMap<Value, usize>,
    i: View<'_>,
    callee: &mut dyn FnMut(usize) -> Footprint,
) -> Footprint {
    let mut f = Footprint::default();
    let one = |v: &Value| var.get(v).copied();
    match i {
        View::One(src, e) => {
            f.writes.extend(one(&src));
            f.reads.extend(one(&src));
            if let Some(e) = e {
                expr(var, e, &mut f.reads);
            }
        }
        View::Two(a, b) => {
            f.writes.extend([one(&a), one(&b)].into_iter().flatten());
            f.reads.clone_from(&f.writes);
        }
        View::Call(proc, args) => {
            let q = callee(proc);
            let map = |s: &BTreeSet<usize>| -> BTreeSet<usize> {
                s.iter()
                    .filter_map(|j| args.get(*j).and_then(one))
                    .collect()
            };
            f.reads = map(&q.reads);
            f.writes = map(&q.writes);
        }
    }
    f
}

/// The store kept before the last step of `main`, what that step may have
/// written before it stopped, and what its code may touch.
#[derive(Clone, Debug, Default)]
pub struct Before {
    var: HashMap<Value, usize>,
    vars: usize,
    procs: Vec<Footprint>,
    /// The variables `main`'s conditions read.
    conds: BTreeSet<usize>,
    /// `main`'s store before the step (`None` when a value's variable is
    /// not found).
    pub state: Option<State>,
    /// The variables the step may have written before it stopped: none
    /// for an instruction or a block's end (a stop comes before any
    /// effect), the callee's footprint for a call.
    pub writes: Vec<usize>,
    /// The variables the step reads or writes: an instruction's own and
    /// those its expression reads, a call's callee footprint, and for a
    /// block's end every variable a condition of `main` reads (the end
    /// may check the next block's entry assertion).
    pub touches: Vec<usize>,
}

impl Before {
    pub(super) fn new(m: &Module) -> Before {
        let var = variables(&m.main);
        let mut conds = BTreeSet::new();
        for b in &m.main.blocks {
            for link in [&b.head, &b.tail] {
                if let Link::Fork(f) = link {
                    expr(&var, &f.cond, &mut conds);
                }
            }
        }
        Before {
            var,
            vars: m.vars.len(),
            procs: footprints(m),
            conds,
            state: None,
            writes: Vec::new(),
            touches: Vec::new(),
        }
    }

    /// Keep the store of `env` and `mem` before the step `i` (`None`: a
    /// block's end).
    pub(super) fn keep(&mut self, env: &IdMap<Value, Cell>, mem: &[u32], i: Option<Oriented<'_>>) {
        let mut cells: Vec<Option<Cell>> = vec![None; self.vars];
        for (v, c) in env {
            if let Some(k) = self.var.get(v) {
                cells[*k] = Some(*c);
            }
        }
        self.state = cells
            .into_iter()
            .collect::<Option<Vec<Cell>>>()
            .map(|vars| State {
                vars,
                mem: mem.to_vec(),
            });
        let step = match i {
            None => Footprint {
                reads: self.conds.clone(),
                writes: BTreeSet::new(),
            },
            Some(o) => {
                let procs = &self.procs;
                let f = instr(&self.var, view_of(&o), &mut |q| procs[q].clone());
                match o {
                    Oriented::Call { .. } => f,
                    _ => Footprint {
                        reads: f.reads.union(&f.writes).copied().collect(),
                        writes: BTreeSet::new(),
                    },
                }
            }
        };
        self.touches = step.reads.union(&step.writes).copied().collect();
        self.writes = step.writes.into_iter().collect();
    }
}
