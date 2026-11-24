//! The entry-zero contract in the structural check (#782): the backend's
//! zero sets (`Compiled::zero`, `Compiled::zeros`) are a proof term the
//! check verifies by its own write rule, and each statement of `main` runs
//! from the machine with its zero variables 0.
//!
//! - **The sets.** `zero` is sorted, unique and below the variable count.
//!   With `zero` empty, `zeros` is empty too. Else `zeros` has one set per
//!   block of `main`: the `begin` block's is in `zero`, and for each edge
//!   `pred -> succ` of `main`, `zeros[succ]` is in `pred`'s end set: its
//!   own set less what its statements write ([`post_block`]). So each set
//!   holds at its block's start on every run from a store that meets the
//!   contract (by induction on the run).
//! - **The statements.** In a block, the check drops from the set what
//!   each statement writes (an update's, an access's and a flag's
//!   variable, both of a swap's; a call drops all), and each statement's
//!   step runs from the start with its set's variables 0
//!   ([`Check::start_cached_zero`]): no word in the frame, 0 where it is
//!   cached. The span records the set (`Span::zero_in`); the simulation
//!   certificates discharge it ([`crate::sim_backend`]).
//!
//! Procedures and inverses have no sets: their statements run from the
//! machine with every variable its own atom.

use super::{Cache, Check, LINK, SP, State};
use crate::backend_terms::T;
use recant_backend::regs::Home;
use recant_backend::{Compiled, Target};
use recant_mir::ir::{Instr, Label, Link, Module, Proc, Value};
use std::collections::{BTreeMap, HashMap};

/// The positions `i` writes, by the check's own rule (module doc), with
/// `slots` the value at each position before it; `None` for a call.
pub(super) fn written(i: &Instr, slots: &[Value]) -> Option<Vec<usize>> {
    let pos = |v: &Value| slots.iter().position(|w| w == v);
    match i {
        Instr::Update { src, .. } | Instr::Mem { src, .. } | Instr::Flag { src, .. } => {
            Some(pos(src).into_iter().collect())
        }
        Instr::Swap { src, .. } => Some([pos(&src.0), pos(&src.1)].into_iter().flatten().collect()),
        Instr::Call { .. } => None,
    }
}

/// The set less what `i` writes (a call: empty).
pub(super) fn drop_written(zero: &mut Vec<usize>, i: &Instr, slots: &[Value]) {
    match written(i, slots) {
        Some(w) => zero.retain(|x| !w.contains(x)),
        None => zero.clear(),
    }
}

/// The values at each position after `i`.
fn next_slots(i: &Instr, slots: &mut Vec<Value>) {
    let pos = |s: &[Value], v: &Value| s.iter().position(|w| w == v);
    match i {
        Instr::Update { dst, src, .. }
        | Instr::Mem { dst, src, .. }
        | Instr::Flag { dst, src, .. } => {
            if let Some(k) = pos(slots, src) {
                slots[k] = *dst;
            }
        }
        Instr::Swap { dst, src } => {
            if let (Some(a), Some(b)) = (pos(slots, &src.0), pos(slots, &src.1)) {
                slots[a] = dst.0;
                slots[b] = dst.1;
            }
        }
        Instr::Call { results, .. } => slots.clone_from(results),
    }
}

/// Block `k`'s end set of `p`, from `zero_in` at its start.
pub(super) fn post_block(p: &Proc, k: usize, zero_in: &[usize]) -> Vec<usize> {
    let b = &p.blocks[k];
    let mut zero = zero_in.to_vec();
    let mut slots = b.head.values().to_vec();
    for i in &b.body {
        drop_written(&mut zero, i, &slots);
        next_slots(i, &mut slots);
    }
    zero
}

/// Is `a` a subset of `b`?
fn subset(a: &[usize], b: &[usize]) -> bool {
    a.iter().all(|x| b.contains(x))
}

/// Verify `p`'s zero sets against `m` (module doc, The sets).
pub(super) fn verify(m: &Module, p: &Compiled) -> Result<(), String> {
    let n = m.vars.len();
    let sorted = p.zero.windows(2).all(|w| w[0] < w[1]);
    if !sorted || p.zero.iter().any(|i| *i >= n) {
        return Err(format!(
            "zero contract {:?}: not sorted, unique, < {n}",
            p.zero
        ));
    }
    if p.zero.is_empty() {
        return match p.zeros.iter().all(Vec::is_empty) {
            true => Ok(()),
            false => Err("zero sets without a zero contract".into()),
        };
    }
    let main = &m.main;
    if p.zeros.len() != main.blocks.len() {
        return Err(format!(
            "{} zero sets for {} blocks of main",
            p.zeros.len(),
            main.blocks.len()
        ));
    }
    let begin = main
        .blocks
        .iter()
        .position(|b| matches!(b.head, Link::Ends(_)))
        .ok_or("main has no begin block")?;
    if !subset(&p.zeros[begin], &p.zero) {
        return Err(format!("main block {begin}: zero set past the contract"));
    }
    let dst: HashMap<Label, usize> = main
        .blocks
        .iter()
        .enumerate()
        .flat_map(|(k, b)| b.head.labels().iter().map(move |l| (*l, k)))
        .collect();
    for (k, b) in main.blocks.iter().enumerate() {
        let post = post_block(main, k, &p.zeros[k]);
        for s in b.tail.labels().iter().filter_map(|l| dst.get(l)) {
            if !subset(&p.zeros[*s], &post) {
                return Err(format!(
                    "main block {s}: zero set {:?} not in block {k}'s end set {post:?}",
                    p.zeros[*s]
                ));
            }
        }
    }
    Ok(())
}

impl Check<'_> {
    /// The zero set at the start of block `k` of `t` (`main` only).
    pub(super) fn zero_at(&self, t: Target, k: usize) -> Vec<usize> {
        match t {
            Target::Main => self.p.zeros.get(k).cloned().unwrap_or_default(),
            Target::Proc(..) => Vec::new(),
        }
    }

    /// [`Check::start_cached`] with the variables of `zero_in` 0: no
    /// word in the frame, 0 in a cached pool register.
    pub(super) fn start_cached_zero(&self, cond: T, cache: &Cache, zero_in: &[usize]) -> State {
        let l = self.p.layout;
        let mut st = State {
            regs: vec![T::Const(0); 32],
            mem: BTreeMap::new(),
        };
        let first = l.first_temp();
        for i in 0..l.vars() {
            let v = match zero_in.contains(&i) {
                true => T::Const(0),
                false => T::Atom(i as u32),
            };
            if let Some(r) = cache.reg_of(i, first) {
                st.regs[r as usize] = v;
            } else {
                match l.home(i) {
                    Home::Reg(r) => st.regs[r.index()] = v,
                    Home::Word(a) if v != T::Const(0) => _ = st.mem.insert(a, v),
                    Home::Word(_) => {}
                }
            }
        }
        st.regs[30] = T::Atom(SP);
        st.regs[31] = T::Atom(LINK);
        st.regs[l.cond().index()] = cond;
        if cache.at != 0 {
            st.regs[l.addr().index()] = T::Const(cache.at);
        }
        st
    }
}

/// Each variable's word at a step's start: 0 for one of `zero_in`, else
/// its own atom.
pub(super) fn start_vals(vars: usize, zero_in: &[usize]) -> Vec<T> {
    (0..vars)
        .map(|i| match zero_in.contains(&i) {
            true => T::Const(0),
            false => T::Atom(i as u32),
        })
        .collect()
}
