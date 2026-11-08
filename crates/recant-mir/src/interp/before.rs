//! The store before the step a run stopped at ([`super::run_before_stop`]):
//! a test's reference for what a compiled program may hold at a stop (the
//! backend's memory test, #332). Before each step of `main`'s activation
//! (an instruction or a block's end, in run order) the run keeps `main`'s
//! store; a stop in a callee keeps the store before `main`'s call.
//!
//! The store is read from the live values by their variables: a value of a
//! block's head is the variable of its place there (the lowering passes
//! the store in order), and an instruction's new value is its consumed
//! value's variable (a swap's `dst.k` that of `src.k`, a call's result
//! `k` that of argument `k`). A value whose variable this does not find
//! leaves its variable out ([`Before::state`] `None`).

use super::{Cell, State};
use crate::ids::IdMap;
use crate::invert::Oriented;
use crate::ir::{Instr, Proc, Value};
use std::collections::HashMap;

/// The variable of each value of `p` (module doc).
pub(super) fn variables(p: &Proc) -> HashMap<Value, usize> {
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

/// The store kept before the last step of `main`, and the variables that
/// step writes.
#[derive(Clone, Debug, Default)]
pub struct Before {
    var: HashMap<Value, usize>,
    vars: usize,
    /// `main`'s store before the step (`None` when a value's variable is
    /// not found).
    pub state: Option<State>,
    /// The variables the step writes: an update's, exchange's or flag
    /// instruction's one, a swap's two, every variable for a call, none
    /// for a block's end.
    pub writes: Vec<usize>,
}

impl Before {
    pub(super) fn new(main: &Proc, vars: usize) -> Before {
        Before {
            var: variables(main),
            vars,
            state: None,
            writes: Vec::new(),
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
        let var = |v: &Value| self.var.get(v).copied();
        self.writes = match i {
            None => Vec::new(),
            Some(
                Oriented::Update { src, .. }
                | Oriented::Mem { src, .. }
                | Oriented::Flag { src, .. },
            ) => var(&src).into_iter().collect(),
            Some(Oriented::Swap { src, .. }) => {
                [var(&src.0), var(&src.1)].into_iter().flatten().collect()
            }
            Some(Oriented::Call { .. }) => (0..self.vars).collect(),
        };
    }
}
