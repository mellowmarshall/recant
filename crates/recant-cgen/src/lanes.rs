#![doc = "Eliminate round trips through scratch words for array updates, lane-wise arithmetic and constant lane permutations. Each matched run restores every scalar, including nonzero scratch."]

use crate::expr::c_with;
use crate::memory::{Touch, touch};
use crate::shape::Node;
use crate::stmt::Body;
use crate::undo::Undo;
use recant_mir::ir::{Expr, Instr, MemOp, UpdateOp, Value};
use std::collections::BTreeSet;
use std::fmt::Write;

fn memory<'a>(n: &Node<'a>, want: MemOp) -> Option<(Value, Value, &'a Expr)> {
    let Node::Instr(Instr::Mem { op, src, dst, addr }) = n else {
        return None;
    };
    (*op == want).then_some((*src, *dst, addr))
}

/// A single scratch word travels through both exchanges and the update.
/// The address and the operand must be independent of the scratch word.
fn update<'a>(ns: &[Node<'a>]) -> Option<(&'a Expr, &'static str, &'a Expr)> {
    let [first, Node::Instr(Instr::Update { src, dst, op, e }), last] = ns else {
        return None;
    };
    let (old, input, addr) = memory(first, MemOp::Exch)?;
    let (output, _, back) = memory(last, MemOp::Exch)?;
    if *src != input || *dst != output || addr != back || addr.reads(old) || e.reads(input) {
        return None;
    }
    let sign = match op {
        UpdateOp::Add => "+",
        UpdateOp::Sub => "-",
        UpdateOp::Xor => "^",
        _ => return None,
    };
    Some((addr, sign, e))
}

impl Body<'_, '_> {
    /// Group entry checks across straight-line memory operations.
    /// Only SAssert can stop this region, and a stop exposes neither
    /// memory nor scalar state. Never move a check across a write to
    /// its word, a possible SMem, control transfer or I/O.
    pub(crate) fn lane_checks(&mut self, ns: &[Node<'_>]) -> Result<(), String> {
        if ns.len() > 128 || !matches!(ns.first(), Some(Node::If { .. })) {
            return Ok(());
        }
        let mut written = BTreeSet::new();
        let mut checks = BTreeSet::new();
        let mut memory = false;
        let mut moved = false;
        for n in ns {
            match n {
                Node::If { then, els, .. } if then.is_empty() && els.is_empty() => {
                    if let Some(w) = crate::zero::checked_var(n, self.vars)?
                        && !written.contains(&w)
                        && checks.insert(w)
                    {
                        moved |= memory;
                    }
                }
                Node::Instr(Instr::Mem { src, addr, .. })
                    if self.bounds.in_range(addr, self.vars, self.facts.msize) =>
                {
                    memory = true;
                    written.insert(self.vars.get(*src)?);
                }
                Node::Instr(Instr::Update { src, .. }) => {
                    written.insert(self.vars.get(*src)?);
                }
                _ => return Ok(()),
            }
        }
        if moved && checks.len() >= 2 && checks.len() < crate::zero::MIN_ZERO_LOOP {
            let words: Vec<_> = checks.into_iter().collect();
            self.zero_checks(&words);
            self.zero_vars.extend(words);
        }
        Ok(())
    }

    /// A matching pair of XOR loads around a lane update is its own
    /// undo pair. Consume it only as a whole, with disjoint constant
    /// addresses and a known-zero source scratch.
    fn lane(&self, ns: &[Node<'_>]) -> Option<String> {
        let (_, load, Expr::Lit(from)) = memory(&ns[0], MemOp::Xor)? else {
            return None;
        };
        let (Expr::Lit(to), op, Expr::Val(rhs)) = update(&ns[1..4])? else {
            return None;
        };
        let (restore, _, Expr::Lit(back)) = memory(&ns[4], MemOp::Xor)? else {
            return None;
        };
        if load != *rhs
            || restore != load
            || from != back
            || from == to
            || u64::from(*from.max(to)) >= self.facts.msize
            || !self.zero_vars.contains(&self.vars.get(load).ok()?)
        {
            return None;
        }
        let m = self.mem_ptr();
        Some(format!("{m}[{to}u] = {m}[{to}u] {op} {m}[{from}u];"))
    }

    /// A chain exchanging one word with distinct lanes and then the
    /// first lane again is a cycle. Copy backwards to avoid clobbering
    /// a source and save just the first lane.
    fn cycle(&self, ns: &[Node<'_>]) -> Option<(usize, String)> {
        let (mut next, _, _) = memory(&ns[0], MemOp::Exch)?;
        let mut lanes = Vec::new();
        for node in ns.iter().take(17) {
            let (src, dst, Expr::Lit(index)) = memory(node, MemOp::Exch)? else {
                return None;
            };
            if src != next || u64::from(*index) >= self.facts.msize {
                return None;
            }
            if lanes.first() == Some(index) && lanes.len() >= 2 {
                let m = self.mem_ptr();
                let mut c = format!("{{ const uint32_t rc_w = {m}[{index}u];");
                let mut target = index;
                for source in lanes[1..].iter().rev() {
                    let _ = write!(c, " {m}[{target}u] = {m}[{source}u];");
                    target = source;
                }
                let _ = write!(c, " {m}[{target}u] = rc_w; }}");
                return Some((lanes.len() + 1, c));
            }
            if lanes.contains(index) {
                return None;
            }
            lanes.push(*index);
            next = dst;
        }
        None
    }

    pub(crate) fn lane_run(
        &mut self,
        ns: &[Node<'_>],
        start: &[Option<&Undo>],
        end: &[bool],
    ) -> Result<Option<usize>, String> {
        let free = |i: usize| {
            start.get(i).is_none_or(Option::is_none) && !end.get(i).copied().unwrap_or(false)
        };
        let (len, c) = if ns.len() >= 5
            && start
                .first()
                .copied()
                .flatten()
                .is_some_and(|u| u.end == u.at + 4)
            && (1..4).all(free)
            && let Some(c) = self.lane(ns)
        {
            (5, c)
        } else if ns.len() >= 3
            && (0..3).all(free)
            && let Some((addr, op, e)) = update(&ns[..3])
            && self
                .bounds
                .in_bounds(addr, self.vars, &self.locals, self.facts.msize)?
            && !e.can_assert()
        {
            let m = self.mem_ptr();
            let a = c_with(addr, self.vars, &self.locals)?;
            let rhs = c_with(e, self.vars, &self.locals)?;
            (3, format!("{m}[{a}] = {m}[{a}] {op} {rhs};"))
        } else if let Some(step) = self.cycle(ns)
            && (0..step.0).all(free)
        {
            step
        } else {
            return Ok(None);
        };
        self.line(&c);
        let mut mem = Touch::nothing();
        for k in 0..len {
            touch(Some(self.facts), self.vars, ns, k, &mut mem);
        }
        self.zero_mem.invalidate(&mem.writes);
        Ok(Some(len))
    }
}
