//! Intervals for the word-sized reading of counted `i64` loops.
//!
//! Only the induction proof may introduce a bound for a phi. Re-evaluating
//! the incoming values using a guard on this pass would say nothing about
//! the value carried from the preceding pass. Arithmetic is checked before
//! narrowing, including the last increment and any flagged casts.

use crate::bound_facts::{BlockFacts, Ranges, ValueFacts, sign_bit};
use crate::llvm::{Bin, Function, Inst, Intrinsic, Op, Operand};
use crate::parse_body::PreWide;
use crate::target::Target;
use std::collections::HashMap;

pub(crate) fn candidate(pre: &PreWide, target: Target) -> bool {
    target.index_bits() == 64
        && pre
            .numbered
            .iter()
            .any(|(_, line)| line.contains(" = phi i64 ") || line.contains(" = phi ptr "))
}

#[derive(Clone, Copy)]
pub(crate) struct Interval {
    pub(crate) lo: u32,
    pub(crate) hi: u32,
}

impl Interval {
    fn new(lo: u32, hi: u32) -> Option<Self> {
        (lo <= hi).then_some(Self { lo, hi })
    }
}

/// Only the flags of the definition itself count. A metadata attachment,
/// a quoted name or a comment cannot supply a flag.
#[derive(Default, Clone, Copy)]
pub(crate) struct Flags {
    pub(crate) nuw: bool,
    pub(crate) nsw: bool,
    nneg: bool,
    gep: bool,
}

pub(crate) struct Values<'a> {
    pub(crate) facts: ValueFacts<'a>,
    flags: HashMap<String, Flags>,
    known: HashMap<String, Interval>,
    pub(crate) counter: Option<(&'a str, Interval)>,
    pub(crate) signed: bool,
}

impl<'a> Values<'a> {
    pub(crate) fn new(
        f: &'a Function,
        ranges: &'a Ranges,
        lines: &[(usize, String)],
    ) -> Result<Self, String> {
        let mut flags = HashMap::new();
        for (_, raw) in lines {
            let Some((name, rhs)) = crate::line::text(raw)
                .ok()
                .and_then(crate::line::assignment)
            else {
                continue;
            };
            let mut tokens = rhs.split_whitespace();
            let mut fl = Flags {
                gep: tokens.next() == Some("getelementptr"),
                ..Flags::default()
            };
            for token in tokens {
                match token {
                    "nuw" => fl.nuw = true,
                    "nsw" => fl.nsw = true,
                    "nneg" => fl.nneg = true,
                    "inbounds" => (),
                    _ => break,
                }
            }
            if fl.gep && !fl.nuw {
                return Err(format!("counted getelementptr `%{name}` lacks nuw"));
            }
            flags.insert(name, fl);
        }
        let mut params = HashMap::new();
        for (name, w) in &f.params {
            let range = ranges.get(name).and_then(|&(lo, end)| {
                Interval::new(
                    u32::try_from(lo).ok()?,
                    u32::try_from(end.checked_sub(1)?).ok()?,
                )
            });
            let span = if let Some(s) = f.slices.iter().find(|s| s.len == *name) {
                Interval {
                    lo: 0,
                    hi: s.capacity,
                }
            } else if *w == 64 {
                range.ok_or_else(|| {
                    format!("i64 parameter `%{name}` requires a non-negative word range")
                })?
            } else {
                let hi = crate::ops::mask(*w);
                range
                    .filter(|r| r.hi <= hi)
                    .unwrap_or(Interval { lo: 0, hi })
            };
            params.insert(name.clone(), span);
        }
        Ok(Self {
            facts: ValueFacts::new(f, ranges),
            flags,
            known: params,
            counter: None,
            signed: false,
        })
    }

    pub(crate) fn flags(&self, name: &str) -> Flags {
        self.flags.get(name).copied().unwrap_or_default()
    }

    pub(crate) fn range(&self, op: &Operand) -> Option<Interval> {
        self.eval(op, 0)
    }

    fn eval(&self, op: &Operand, depth: usize) -> Option<Interval> {
        if depth > 16 {
            return None;
        }
        let name = match op {
            Operand::Const(k) => return Interval::new(*k, *k),
            Operand::Undef => return None,
            Operand::Local(name) => name,
        };
        if let Some((n, r)) = self.counter
            && n == name
        {
            return Some(r);
        }
        if let Some(r) = self.known.get(name) {
            return Some(*r);
        }
        let i = self.facts.def(name)?;
        let fl = self.flags(name);
        let of = |x| self.eval(x, depth + 1);
        let r = match &i.op {
            Op::Zext(x) | Op::Trunc(x) => {
                let r = of(x)?;
                if fl.nneg && u64::from(r.hi) >= sign_bit(i.arg_width) {
                    return None;
                }
                r
            }
            Op::Bin(Bin::And, a, b) => {
                let (x, y) = (of(a)?, of(b)?);
                Interval {
                    lo: 0,
                    hi: x.hi.min(y.hi),
                }
            }
            Op::Intrinsic(Intrinsic::Umin, args) => {
                let [a, b] = args.as_slice() else { return None };
                let (x, y) = (of(a)?, of(b)?);
                Interval {
                    lo: x.lo.min(y.lo),
                    hi: x.hi.min(y.hi),
                }
            }
            Op::Bin(op @ (Bin::Add | Bin::Mul | Bin::Shl), a, b) => {
                if !(fl.nuw || self.signed && fl.nsw && !fl.gep) {
                    return None;
                }
                let (x, y) = (of(a)?, of(b)?);
                if *op == Bin::Shl && y.hi >= i.width {
                    return None;
                }
                let combine = |a: u32, b: u32| match op {
                    Bin::Add => a.checked_add(b),
                    Bin::Mul => a.checked_mul(b),
                    Bin::Shl => a.checked_mul(1u32.checked_shl(b)?),
                    _ => None,
                };
                Interval::new(combine(x.lo, y.lo)?, combine(x.hi, y.hi)?)?
            }
            _ => return None,
        };
        (r.hi <= crate::ops::mask(i.width) && (!fl.nsw || u64::from(r.hi) < sign_bit(i.width)))
            .then_some(r)
    }

    /// Peel only identities in the proven intervals. The slice pointer
    /// reader represents an end pointer as `0 + len` in element units.
    pub(crate) fn source<'b>(&'b self, mut x: &'b Operand) -> &'b Operand {
        for _ in 0..16 {
            let Operand::Local(n) = x else { break };
            match self.facts.def(n).map(|i| &i.op) {
                Some(Op::Zext(a) | Op::Trunc(a) | Op::Bin(Bin::Add, Operand::Const(0), a)) => x = a,
                _ => break,
            }
        }
        x
    }

    /// A signed limit can be negative on a bypass path. Its only use
    /// must be the loop test, where the entry guard proves both endpoints.
    pub(crate) fn signed_limit(
        &mut self,
        f: &Function,
        limit: &Operand,
        entry: &BlockFacts,
    ) -> Option<()> {
        let Operand::Local(n) = limit else {
            return Some(());
        };
        let Some(Inst {
            op: Op::Sext(x),
            arg_width,
            ..
        }) = self.facts.def(n)
        else {
            return Some(());
        };
        let uses = f
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .flat_map(|i| i.op.operands())
            .filter(|&op| op == limit)
            .count();
        let span = Interval::new(entry.min_op(x)?, entry.max_op(x)?)?;
        if uses != 1
            || !entry.is_nonneg(x, *arg_width)
            || u64::from(span.hi) >= sign_bit(*arg_width)
        {
            return None;
        }
        self.known.insert(n.clone(), span);
        Some(())
    }

    pub(crate) fn limit(&self, x: &Operand, entry: &BlockFacts) -> Option<Interval> {
        let mut r = self.range(x)?;
        for value in [x, self.source(x)] {
            if let Some(lo) = entry.min_op(value) {
                r.lo = r.lo.max(lo);
            }
            if let Some(hi) = entry.max_op(value) {
                r.hi = r.hi.min(hi);
            }
        }
        Interval::new(r.lo, r.hi)
    }

    pub(crate) fn within_len(&self, limit: &Operand, len: &str) -> bool {
        let is_len = |x| matches!(self.source(x), Operand::Local(n) if n == len);
        if is_len(limit) {
            return true;
        }
        let Operand::Local(n) = self.source(limit) else {
            return false;
        };
        matches!(self.facts.def(n), Some(Inst { op: Op::Intrinsic(Intrinsic::Umin, args), .. })
            if args.iter().any(is_len))
    }
}
