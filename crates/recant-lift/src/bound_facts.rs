//! Shared SSA value-range and dominator facts for input-bounded loops and
//! bounded self-recursion (#483).

use crate::bound_eval::eval_inst;
use crate::llvm::{Bin, Function, Inst, Op, Operand, Pred, Term};
use crate::parse::{group, parts};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Parsed `range(iW lo, hi)` attributes by parameter name.
pub(crate) type Ranges = BTreeMap<String, (i64, i64)>;

/// Parse `range(iW lo, hi)` attributes from a function's `define` line.
pub(crate) fn parse_ranges(def: &str) -> Ranges {
    let mut out = BTreeMap::new();
    let Some(at) = def.find('@') else { return out };
    let Some(rel) = def[at..].find('(') else {
        return out;
    };
    let Some((ps, _)) = group(def, at + rel) else {
        return out;
    };
    for p in parts(ps) {
        let ws: Vec<&str> = p.split_whitespace().collect();
        let Some(name) = ws.last().and_then(|t| t.strip_prefix('%')) else {
            continue;
        };
        if let Some((_, rest)) = p.split_once("range(")
            && let Some((inner, _)) = rest.split_once(')')
            && let Some((ty_lo, hi_s)) = inner.split_once(',')
            && let Some((_, lo_s)) = ty_lo.trim().split_once(' ')
            && let (Ok(lo), Ok(hi)) = (lo_s.trim().parse::<i64>(), hi_s.trim().parse::<i64>())
            && hi > lo
        {
            out.insert(name.trim_matches('"').to_string(), (lo, hi));
        }
    }
    out
}

/// Sound value-range facts valid at a program point.
#[derive(Clone, Default)]
pub(crate) struct BlockFacts {
    pub(crate) max_u: HashMap<String, u32>,
    pub(crate) min_u: HashMap<String, u32>,
    pub(crate) nonneg: HashSet<String>,
}

impl BlockFacts {
    pub(crate) fn max_op(&self, op: &Operand) -> Option<u32> {
        match op {
            Operand::Const(k) => Some(*k),
            Operand::Local(n) => self.max_u.get(n).copied(),
            Operand::Undef => None,
        }
    }

    pub(crate) fn min_op(&self, op: &Operand) -> Option<u32> {
        match op {
            Operand::Const(k) => Some(*k),
            Operand::Local(n) => self.min_u.get(n).copied(),
            Operand::Undef => None,
        }
    }

    pub(crate) fn is_nonneg(&self, op: &Operand, width: u32) -> bool {
        let sb = sign_bit(width);
        match op {
            Operand::Const(k) => u64::from(*k) < sb,
            Operand::Local(n) => {
                self.nonneg.contains(n) || self.max_u.get(n).is_some_and(|&m| u64::from(m) < sb)
            }
            Operand::Undef => false,
        }
    }

    pub(crate) fn set_max(&mut self, name: &str, m: u32, width: u32) -> bool {
        let mut ch = match self.max_u.get_mut(name) {
            Some(cur) if *cur <= m => false,
            Some(cur) => {
                *cur = m;
                true
            }
            None => {
                self.max_u.insert(name.to_string(), m);
                true
            }
        };
        if u64::from(m) < sign_bit(width) {
            ch |= self.nonneg.insert(name.to_string());
        }
        ch
    }

    pub(crate) fn set_min(&mut self, name: &str, lo: u32) -> bool {
        match self.min_u.get_mut(name) {
            Some(cur) if *cur >= lo => false,
            Some(cur) => {
                *cur = lo;
                true
            }
            None => {
                self.min_u.insert(name.to_string(), lo);
                true
            }
        }
    }
}

pub(crate) fn sign_bit(width: u32) -> u64 {
    if width == 0 { 0 } else { 1u64 << (width - 1) }
}

pub(crate) fn signed_val(k: u32, width: u32) -> i64 {
    let shift = 64u32.saturating_sub(width);
    ((u64::from(k) << shift) as i64) >> shift
}

pub(crate) fn invert_pred(p: Pred) -> Pred {
    match p {
        Pred::Eq => Pred::Ne,
        Pred::Ne => Pred::Eq,
        Pred::Ult => Pred::Uge,
        Pred::Ule => Pred::Ugt,
        Pred::Ugt => Pred::Ule,
        Pred::Uge => Pred::Ult,
        Pred::Slt => Pred::Sge,
        Pred::Sle => Pred::Sgt,
        Pred::Sgt => Pred::Sle,
        Pred::Sge => Pred::Slt,
    }
}

pub(crate) fn swap_pred(p: Pred) -> Pred {
    match p {
        Pred::Eq | Pred::Ne => p,
        Pred::Ult => Pred::Ugt,
        Pred::Ule => Pred::Uge,
        Pred::Ugt => Pred::Ult,
        Pred::Uge => Pred::Ule,
        Pred::Slt => Pred::Sgt,
        Pred::Sle => Pred::Sge,
        Pred::Sgt => Pred::Slt,
        Pred::Sge => Pred::Sle,
    }
}

/// Extract positive decrement `step` from `add p, -step` or `sub p, step`.
pub(crate) fn dec_step(op: &Op, phi_name: &str, width: u32) -> Option<u32> {
    let sb = sign_bit(width);
    match op {
        Op::Bin(Bin::Add, Operand::Local(x), Operand::Const(c))
        | Op::Bin(Bin::Add, Operand::Const(c), Operand::Local(x))
            if x == phi_name =>
        {
            let s = signed_val(*c, width);
            (s < 0 && (-s as u64) < sb).then_some((-s) as u32)
        }
        Op::Bin(Bin::Sub, Operand::Local(x), Operand::Const(c))
            if x == phi_name && *c >= 1 && u64::from(*c) < sb =>
        {
            Some(*c)
        }
        _ => None,
    }
}

/// Dominator and value-range context for a [`Function`].
pub(crate) struct ValueFacts<'a> {
    f: &'a Function,
    ranges: &'a Ranges,
    seed_param_min: bool,
    pub(crate) dom: Vec<Vec<bool>>,
    preds: Vec<Vec<usize>>,
    insts: HashMap<&'a str, &'a Inst>,
    def_blk: HashMap<&'a str, usize>,
}

impl<'a> ValueFacts<'a> {
    pub(crate) fn new(f: &'a Function, ranges: &'a Ranges) -> Self {
        Self::build(f, ranges, true)
    }

    pub(crate) fn without_param_min(f: &'a Function, ranges: &'a Ranges) -> Self {
        Self::build(f, ranges, false)
    }

    fn build(f: &'a Function, ranges: &'a Ranges, seed_param_min: bool) -> Self {
        let n = f.blocks.len();
        let idx: HashMap<&str, usize> = f
            .blocks
            .iter()
            .enumerate()
            .map(|(i, b)| (b.label.as_str(), i))
            .collect();
        let mut reach = vec![false; n];
        if n > 0 {
            let mut stack = vec![0usize];
            reach[0] = true;
            while let Some(u) = stack.pop() {
                for s in f.blocks[u].succs() {
                    if let Some(&v) = idx.get(s)
                        && !reach[v]
                    {
                        reach[v] = true;
                        stack.push(v);
                    }
                }
            }
        }
        let mut preds = vec![Vec::new(); n];
        for u in 0..n {
            if reach[u] {
                for s in f.blocks[u].succs() {
                    if let Some(&v) = idx.get(s)
                        && !preds[v].contains(&u)
                    {
                        preds[v].push(u);
                    }
                }
            }
        }
        let mut dom = vec![vec![true; n]; n];
        if n > 0 {
            dom[0] = vec![false; n];
            dom[0][0] = true;
            loop {
                let mut ch = false;
                for b in 1..n {
                    if !reach[b] || preds[b].is_empty() {
                        continue;
                    }
                    let mut next = vec![true; n];
                    for &p in &preds[b] {
                        for (k, slot) in next.iter_mut().enumerate() {
                            *slot &= dom[p][k];
                        }
                    }
                    next[b] = true;
                    if next != dom[b] {
                        dom[b] = next;
                        ch = true;
                    }
                }
                if !ch {
                    break;
                }
            }
        }
        let mut insts = HashMap::new();
        let mut def_blk = HashMap::new();
        for (bi, b) in f.blocks.iter().enumerate() {
            for p in &b.phis {
                def_blk.insert(p.name.as_str(), bi);
            }
            for i in &b.insts {
                insts.insert(i.name.as_str(), i);
                def_blk.insert(i.name.as_str(), bi);
            }
        }
        ValueFacts {
            f,
            ranges,
            seed_param_min,
            dom,
            preds,
            insts,
            def_blk,
        }
    }

    pub(crate) fn def(&self, name: &str) -> Option<&'a Inst> {
        self.insts.get(name).copied()
    }

    /// Compute sound [`BlockFacts`] holding at block `b`.
    pub(crate) fn at_block(&self, b: usize) -> BlockFacts {
        let mut bf = BlockFacts::default();
        for (name, &(lo, hi)) in self.ranges {
            let w = self
                .f
                .params
                .iter()
                .find(|(p, _)| p == name)
                .map_or(32, |(_, w)| *w);
            if lo >= 0
                && hi > lo
                && let (Ok(u_lo), Ok(u_hi)) = (u32::try_from(lo), u32::try_from(hi - 1))
            {
                if self.seed_param_min {
                    bf.set_min(name, u_lo);
                }
                bf.set_max(name, u_hi, w);
            }
        }
        for _ in 0..6 {
            let mut ch = false;
            for d in 0..self.f.blocks.len() {
                if !self.dom[b][d] {
                    continue;
                }
                let entries: Vec<usize> = self.preds[d]
                    .iter()
                    .copied()
                    .filter(|&p| !self.dom[p][d])
                    .collect();
                let [p] = entries.as_slice() else { continue };
                let Term::CondBr(Operand::Local(c), t, e) = &self.f.blocks[*p].term else {
                    continue;
                };
                if t == e {
                    continue;
                }
                let taken = self.f.blocks[d].label == *t;
                let Some(ci) = self.def(c) else { continue };
                let Op::Icmp(pred, lhs, rhs) = &ci.op else {
                    continue;
                };
                let ok_edge = |op: &Operand| match op {
                    Operand::Local(n) => {
                        self.preds[d].len() == 1
                            || self
                                .def_blk
                                .get(n.as_str())
                                .is_none_or(|&db| self.dom[*p][db] && db != d)
                    }
                    _ => true,
                };
                if ok_edge(lhs) && ok_edge(rhs) {
                    let eff = if taken { *pred } else { invert_pred(*pred) };
                    ch |= apply_cmp(&mut bf, eff, ci.arg_width, lhs, rhs);
                    ch |= apply_cmp(&mut bf, swap_pred(eff), ci.arg_width, rhs, lhs);
                }
            }
            for (bi, blk) in self.f.blocks.iter().enumerate() {
                if !self.dom[b][bi] {
                    continue;
                }
                for inst in &blk.insts {
                    ch |= eval_inst(&mut bf, inst, &self.insts);
                }
            }
            if !ch {
                break;
            }
        }
        bf
    }
}

pub(crate) fn apply_cmp(
    bf: &mut BlockFacts,
    pred: Pred,
    width: u32,
    lhs: &Operand,
    rhs: &Operand,
) -> bool {
    let Operand::Local(x) = lhs else {
        return false;
    };
    let mut ch = false;
    if let Operand::Const(k) = *rhs {
        let ks = signed_val(k, width);
        match pred {
            Pred::Sge if ks >= 0 => {
                ch |= bf.nonneg.insert(x.clone());
                if let Ok(u) = u32::try_from(ks) {
                    ch |= bf.set_min(x, u);
                }
            }
            Pred::Sgt if ks >= -1 => {
                ch |= bf.nonneg.insert(x.clone());
                if ks >= 0
                    && let Ok(u) = u32::try_from(ks + 1)
                {
                    ch |= bf.set_min(x, u);
                }
            }
            Pred::Ne if k == 0 => ch |= bf.set_min(x, 1),
            Pred::Uge => ch |= bf.set_min(x, k),
            Pred::Ugt if k < u32::MAX => ch |= bf.set_min(x, k + 1),
            _ => {}
        }
    }
    let Some(ru) = bf.max_op(rhs) else {
        return ch;
    };
    let (x_nn, r_nn) = (bf.is_nonneg(lhs, width), bf.is_nonneg(rhs, width));
    let upper = match pred {
        Pred::Ult if ru >= 1 => Some(ru - 1),
        Pred::Ule | Pred::Eq => Some(ru),
        Pred::Slt if x_nn && r_nn && ru >= 1 => Some(ru - 1),
        Pred::Sle if x_nn && r_nn => Some(ru),
        _ => None,
    };
    if let Some(m) = upper {
        ch |= bf.set_max(x, m, width);
    }
    ch
}
