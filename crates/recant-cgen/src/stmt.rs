#![doc = "Region-level C99 emission orchestrating zero-check runs, memory zero loops, branchless compare-swaps, 64/128-bit wide fusion, leaf scratch promotion, and undo pairs."]

use crate::bounds::Bounds;
use crate::cswap::CswapOp;
use crate::footprint::Facts;
use crate::memory::{Touch, Words, touch};
use crate::memzero::ZeroMem;
use crate::scratch::Locals;
use crate::shape::Node;
use crate::undo::Undo;
use crate::undo_emit::Saved;
use crate::vars::Vars;
use recant_mir::ir::Instr;
use std::collections::BTreeSet;
use std::fmt::Write;

const INDENT: &str = "                                                                ";

fn empty_if(n: &Node<'_>) -> bool {
    let Node::If { then, els, .. } = n else {
        return false;
    };
    then.is_empty() && els.is_empty()
}

fn ok_mul128_undo(u: Option<&Undo>) -> bool {
    match u {
        None => true,
        Some(u) => u.at_len == 2 && u.check.is_empty() && u.mem.is_empty(),
    }
}

pub(crate) struct Body<'v, 'a> {
    pub(crate) vars: &'v Vars,
    pub(crate) facts: &'v Facts,
    cswaps: &'v [Option<CswapOp>],
    deep: bool,
    restrict_mem: bool,
    pub(crate) locals: Locals,
    pub(crate) bounds: Bounds,
    pub(crate) zero_vars: BTreeSet<usize>,
    pub(crate) zero_mem: ZeroMem,
    pub(crate) text: &'a mut String,
    pub(crate) depth: usize,
    pub(crate) fresh: usize,
    pub(crate) fresh_opt: usize,
}

impl<'v, 'a> Body<'v, 'a> {
    pub(crate) fn new(
        vars: &'v Vars,
        facts: &'v Facts,
        cswaps: &'v [Option<CswapOp>],
        deep: bool,
        restrict_mem: bool,
        text: &'a mut String,
    ) -> Body<'v, 'a> {
        Body {
            vars,
            facts,
            cswaps,
            deep,
            restrict_mem,
            locals: Locals::none(),
            bounds: Bounds::new(),
            zero_vars: BTreeSet::new(),
            zero_mem: ZeroMem::new(),
            text,
            depth: 1,
            fresh: 0,
            fresh_opt: 0,
        }
    }

    pub(crate) fn mem_ptr(&self) -> &'static str {
        if self.restrict_mem { "m" } else { "rc_m" }
    }

    pub(crate) fn indent(&mut self) {
        let mut spaces = self.depth * 4;
        while spaces > INDENT.len() {
            self.text.push_str(INDENT);
            spaces -= INDENT.len();
        }
        self.text.push_str(&INDENT[..spaces]);
    }

    pub(crate) fn line(&mut self, s: &str) {
        self.indent();
        self.text.push_str(s);
        self.text.push('\n');
    }

    pub(crate) fn block(&mut self, open: &str, ns: &[Node<'_>]) -> Result<(), String> {
        self.line(open);
        self.depth += 1;
        self.nodes(ns)?;
        self.depth -= 1;
        Ok(())
    }

    pub(crate) fn run_in(&mut self, vars: &Vars, ns: &[Node<'_>]) -> Result<(), String> {
        let mut sub = Body {
            vars,
            facts: self.facts,
            cswaps: self.cswaps,
            deep: self.deep,
            restrict_mem: self.restrict_mem,
            locals: Locals::none(),
            bounds: std::mem::take(&mut self.bounds),
            zero_vars: std::mem::take(&mut self.zero_vars),
            zero_mem: std::mem::take(&mut self.zero_mem),
            text: self.text,
            depth: self.depth,
            fresh: self.fresh,
            fresh_opt: self.fresh_opt,
        };
        let res = sub.top_nodes(ns);
        self.bounds = sub.bounds;
        self.zero_vars = sub.zero_vars;
        self.zero_mem = sub.zero_mem;
        self.fresh = sub.fresh;
        self.fresh_opt = sub.fresh_opt;
        res
    }

    fn invalidate_node(&mut self, ns: &[Node<'_>], k: usize) {
        let mut w = BTreeSet::new();
        self.facts.writes_of(self.vars, &ns[k], &mut w);
        self.bounds.invalidate_set(&w);
        for v in &w {
            self.zero_vars.remove(v);
        }
        let mut mem = Touch::nothing();
        touch(Some(self.facts), self.vars, ns, k, &mut mem);
        self.zero_mem.invalidate(&mem.writes);
    }

    fn fuse_run<'n>(
        &self,
        ns: &[Node<'n>],
        start: &[Option<&Undo>],
        end: &[bool],
        k: usize,
        first: &'n Instr,
    ) -> ([&'n Instr; 5], usize) {
        let mut run = [first; 5];
        let mut run_len = 0;
        let mut written = [0usize; 5];
        let mut written_len = 0;
        let mut written_ok = true;
        for offset in 0..5.min(ns.len() - k) {
            let idx = k + offset;
            if end.get(idx).copied().unwrap_or(false) {
                break;
            }
            let Node::Instr(instr) = &ns[idx] else {
                break;
            };
            let instr = *instr;
            if !crate::wide_fuse::is_fusable_update(instr) {
                break;
            }
            let Instr::Update { src, .. } = instr else {
                break;
            };
            if let Some(u) = start.get(idx).copied().flatten() {
                let ok = u.at_len == 1
                    && u.check.is_empty()
                    && u.mem.is_empty()
                    && written_ok
                    && !u.vars.iter().any(|v| written[..written_len].contains(v));
                if !ok {
                    break;
                }
            }
            run[run_len] = instr;
            run_len += 1;
            if written_ok {
                match self.vars.get(*src) {
                    Ok(v) => {
                        written[written_len] = v;
                        written_len += 1;
                    }
                    Err(_) => written_ok = false,
                }
            }
        }
        (run, run_len)
    }

    pub(crate) fn top_nodes(&mut self, ns: &[Node<'_>]) -> Result<(), String> {
        let pairs = if self.deep {
            Vec::new()
        } else {
            crate::undo::pairs(self.facts, self.vars, ns)?
        };
        if !self.deep
            && let Some(plan) = crate::scratch::analyze(self.facts, self.vars, ns, &pairs)?
        {
            self.nodes_with_pairs(ns, &pairs, 0, plan.entry_end)?;
            let promoted: Vec<usize> = plan.locals.iter().collect();
            for chunk in promoted.chunks(16) {
                self.indent();
                self.text.push_str("uint32_t ");
                for (i, w) in chunk.iter().enumerate() {
                    if i > 0 {
                        self.text.push_str(", ");
                    }
                    let _ = write!(self.text, "rc_l{w} = 0u");
                }
                self.text.push_str(";\n");
            }
            self.locals = plan.locals;
            self.nodes_with_pairs(ns, &pairs, plan.entry_end, plan.exit_start)?;
            let dropped = std::mem::replace(&mut self.locals, Locals::none());
            let mut keep = Vec::new();
            for n in &ns[plan.exit_start..] {
                if let Some(w) = crate::zero::checked_var(n, self.vars)?
                    && !dropped.has(w)
                {
                    keep.push(w);
                }
            }
            keep.sort_unstable();
            keep.dedup();
            if !keep.is_empty() {
                self.zero_checks(&keep);
            }
            return Ok(());
        }
        self.nodes_with_pairs(ns, &pairs, 0, ns.len())
    }

    pub(crate) fn nodes(&mut self, ns: &[Node<'_>]) -> Result<(), String> {
        let pairs = if self.deep {
            Vec::new()
        } else {
            crate::undo::pairs(self.facts, self.vars, ns)?
        };
        self.nodes_with_pairs(ns, &pairs, 0, ns.len())
    }

    fn nodes_with_pairs(
        &mut self,
        ns: &[Node<'_>],
        pairs: &[Undo],
        from: usize,
        to: usize,
    ) -> Result<(), String> {
        let (start, end, mut restore) = if pairs.is_empty() {
            (Vec::new(), Vec::new(), Vec::new())
        } else {
            let mut start: Vec<Option<&Undo>> = vec![None; ns.len()];
            let mut end = vec![false; ns.len()];
            for u in pairs {
                start[u.at] = Some(u);
                for idx in u.end..u.end + u.end_len {
                    end[idx] = true;
                }
            }
            let mut restore: Vec<Option<(Saved, &Undo)>> = Vec::with_capacity(ns.len());
            restore.resize_with(ns.len(), || None);
            (start, end, restore)
        };
        self.lane_checks(&ns[from..to])?;
        let mut fused = 0;
        for k in from..to {
            let n = &ns[k];
            if fused > 0 {
                fused -= 1;
                continue;
            }
            let at_start = start.get(k).copied().flatten();
            let at_end = end.get(k).copied().unwrap_or(false);
            if !at_end
                && matches!(n, Node::Instr(Instr::Mem { .. }))
                && let Some(len) = self.lane_run(
                    &ns[k..to],
                    start.get(k..to).unwrap_or(&[]),
                    end.get(k..to).unwrap_or(&[]),
                )?
            {
                fused = len - 1;
                continue;
            }
            if at_start.is_none() && !at_end && empty_if(n) {
                let s_tail = start.get(k..to).unwrap_or(&[]);
                let e_tail = end.get(k..to).unwrap_or(&[]);
                if let Some(w) = crate::zero::checked_var(n, self.vars)?
                    && self.zero_vars.contains(&w)
                {
                    continue;
                }
                let zero = crate::zero::run(&ns[k..to], s_tail, e_tail, self.vars)?;
                if let Some((len, words)) = zero {
                    self.zero_checks(&words);
                    for &w in &words {
                        self.zero_vars.insert(w);
                    }
                    fused = len - 1;
                    continue;
                }
            }
            if at_start.is_none() && !at_end {
                let s_tail = start.get(k..to).unwrap_or(&[]);
                let e_tail = end.get(k..to).unwrap_or(&[]);
                if let Some(mz) = crate::memzero::detect(
                    self.facts,
                    self.vars,
                    &ns[k..to],
                    s_tail,
                    e_tail,
                    &self.zero_vars,
                )? {
                    let idx_zero = self.zero_vars.contains(&mz.idx);
                    self.emit_memzero(mz, idx_zero);
                    self.zero_mem.add_guaranteed(mz.base, mz.base + mz.count);
                    if mz.clears_idx {
                        self.zero_vars.insert(mz.idx);
                    } else {
                        self.bounds.invalidate_var(mz.idx);
                        self.zero_vars.remove(&mz.idx);
                    }
                    fused = mz.len_nodes - 1;
                    continue;
                }
                if let Some((len, hist, ops)) =
                    crate::cswap::run(&ns[k..to], s_tail, e_tail, self.vars, self.cswaps)
                {
                    self.emit_cswap_run(hist, &ops, &ns[k..k + len])?;
                    for idx in k..k + len {
                        self.invalidate_node(ns, idx);
                    }
                    fused = len - 1;
                    continue;
                }
            }
            if let Some((saved, u)) = restore.get_mut(k).and_then(Option::take) {
                let guard = self.restore(&saved, u, n)?;
                for &v in &u.vars {
                    self.bounds.invalidate_var(v);
                    self.zero_vars.remove(&v);
                }
                if u.check.is_empty() {
                    for &(lo, len) in &saved.zero_var_runs {
                        for w in lo..lo + len {
                            self.zero_vars.insert(w);
                        }
                    }
                }
                if !u.mem.is_empty() {
                    let mut w = Words::none();
                    for &(lo, hi) in &u.mem {
                        w.add(&Words::range(lo, hi));
                    }
                    self.zero_mem.invalidate(&w);
                }
                if saved.zero_mem {
                    if let Some(g) = guard {
                        self.zero_mem.add_guarded(g, &u.mem);
                    } else {
                        for &(lo, hi) in &u.mem {
                            self.zero_mem.add_guaranteed(lo, hi);
                        }
                    }
                }
                fused = u.end_len - 1;
                continue;
            }
            if k + 4 <= to
                && (k..k + 4).all(|idx| !end.get(idx).copied().unwrap_or(false))
                && ok_mul128_undo(at_start)
                && start.get(k + 1).copied().flatten().is_none()
                && ok_mul128_undo(start.get(k + 2).copied().flatten())
                && start.get(k + 3).copied().flatten().is_none()
                && let (Node::Instr(i0), Node::Instr(i1), Node::Instr(i2), Node::Instr(i3)) =
                    (&ns[k], &ns[k + 1], &ns[k + 2], &ns[k + 3])
                && let Some(c) =
                    crate::wide_fuse::mul128_pair([i0, i1, i2, i3], self.vars, &self.locals)?
            {
                if let Some(u1) = at_start {
                    restore[u1.end] = Some((self.snapshot(u1), u1));
                }
                if let Some(u2) = start.get(k + 2).copied().flatten() {
                    restore[u2.end] = Some((self.snapshot(u2), u2));
                }
                self.line(&c);
                for idx in k..k + 4 {
                    self.invalidate_node(ns, idx);
                }
                fused = 3;
                continue;
            }
            if let Some(u) = at_start
                && u.at_len == 2
                && let (Node::Instr(i0), Node::Instr(i1)) = (&ns[k], &ns[k + 1])
                && let Some((2, c)) =
                    crate::wide_fuse::fuse_with(&[*i0, *i1], self.vars, &self.locals)?
            {
                restore[u.end] = Some((self.snapshot(u), u));
                self.line(&c);
                for &v in &u.vars {
                    self.bounds.invalidate_var(v);
                    self.zero_vars.remove(&v);
                }
                fused = 1;
                continue;
            }
            if !at_end
                && let Node::Instr(first) = n
                && crate::wide_fuse::is_fusable_update(first)
            {
                let (run, run_len) = self.fuse_run(&ns[..to], &start, &end, k, first);
                if run_len >= 2
                    && let Some((len, c)) =
                        crate::wide_fuse::fuse_with(&run[..run_len], self.vars, &self.locals)?
                {
                    if !start.is_empty() {
                        for &u in start[k..k + len].iter().flatten() {
                            restore[u.end] = Some((self.snapshot(u), u));
                        }
                    }
                    self.line(&c);
                    for idx in k..k + len {
                        self.invalidate_node(ns, idx);
                    }
                    fused = len - 1;
                    continue;
                }
            }
            if let Some(u) = at_start {
                restore[u.end] = Some((self.save(u, n)?, u));
                self.invalidate_node(ns, k);
                continue;
            }
            self.node(n)?;
            if !empty_if(n) {
                self.invalidate_node(ns, k);
            }
        }
        Ok(())
    }
}
