//! Condition-step checking for the structural backend check ([`super`]):
//! maps each block's head/tail fork to its `(Reg, negate, CondForm)` fact,
//! handling dedicated condition-register steps (the condition itself or,
//! for an equality, `a ^ b`, #769) and direct resident-variable branches
//! (#692; in memory modules too, #784).

use super::{Cache, Check, Effect, Span, by_position};
use crate::backend_flow::{CondFact, CondForm};
use crate::backend_terms::{T, expr};
use recant_backend::regs::{Home, Layout};
use recant_backend::{At, Step};
use recant_emu::isa::Reg;
use recant_mir::ir::{BinOp, Expr, Fork, Link, Proc, Value};

/// The fork whose condition the head or tail code of block `k` computes or
/// clears, if it has that code.
pub(super) fn fork_of(code: &Proc, k: usize, at: At) -> Option<&Fork> {
    let b = &code.blocks[k];
    let other = |l, tail: bool| {
        code.blocks.iter().find_map(|o| {
            let link = if tail { &o.tail } else { &o.head };
            match link {
                Link::Fork(f) if f.labels.contains(&l) => Some(f),
                _ => None,
            }
        })
    };
    match (at, &b.head, &b.tail) {
        (At::Head, Link::Fork(g), _) | (At::Tail, _, Link::Fork(g)) => Some(g),
        (At::Head, Link::Jump(l, _), _) => other(*l, true),
        (At::Tail, _, Link::Jump(l, _)) => other(*l, false),
        _ => None,
    }
}

/// Trusted check: whether `cond` is equivalent in nonzero-ness (under the
/// returned `negate` polarity) to a single SSA value `v`. The five forms are
/// pairwise disjoint between `negate = false` and `negate = true`:
/// - `false`: `v`, `!!v`, `!(v == 0)`, `!(0 == v)`
/// - `true`:  `!v`, `v == 0`, `0 == v`
fn direct_var(cond: &Expr) -> Option<(Value, bool)> {
    let eq_zero = |a: &Expr, b: &Expr| match (a, b) {
        (Expr::Val(v), Expr::Lit(0)) | (Expr::Lit(0), Expr::Val(v)) => Some(*v),
        _ => None,
    };
    match cond {
        Expr::Val(v) => Some((*v, false)),
        Expr::Not(inner) => match inner.as_ref() {
            Expr::Val(v) => Some((*v, true)),
            Expr::Not(v) => match v.as_ref() {
                Expr::Val(v) => Some((*v, false)),
                _ => None,
            },
            Expr::Bin(BinOp::Eq, a, b) => eq_zero(a, b).map(|v| (v, false)),
            _ => None,
        },
        Expr::Bin(BinOp::Eq, a, b) => eq_zero(a, b).map(|v| (v, true)),
        _ => None,
    }
}

/// Resident register and polarity for an empty direct-variable condition
/// step (`layout.is_cond_reg(r)`; in memory modules too, #784).
fn direct_cond(layout: Layout, f: &Fork) -> Option<(Reg, bool)> {
    let (v, neg) = direct_var(&f.cond)?;
    let idx = f.values.iter().position(|w| w == v)?;
    match layout.home(idx) {
        Home::Reg(r) if layout.is_cond_reg(r) => Some((r, neg)),
        _ => None,
    }
}

/// The `a ^ b` form of a condition `a == b` (negated) or `!(a == b)`
/// (#769): its polarity and the difference expression. No zero side is
/// excluded here: the word is checked against the term either way.
fn xor_diff(cond: &Expr) -> Option<(bool, Expr)> {
    let (neg, eq) = match cond {
        Expr::Not(inner) => (false, inner.as_ref()),
        e => (true, e),
    };
    match eq {
        Expr::Bin(BinOp::Eq, a, b) => Some((neg, Expr::Bin(BinOp::Xor, a.clone(), b.clone()))),
        _ => None,
    }
}

impl<'a> Check<'a> {
    /// A head's code (`clear`: from the condition, or its negation, in the
    /// condition register to 0) or a tail's (from 0 to it): the register that
    /// holds the branch condition (`Layout::cond`, or a resident variable
    /// register on an empty direct branch, #692, #784),
    /// whether it is negated, and its form ([`CondForm`]: the condition
    /// itself, or `a ^ b` for an equality, #769).
    pub(super) fn cond(
        &mut self,
        s: &Step,
        pc: u32,
        f: &Fork,
        clear: bool,
    ) -> Result<CondFact, String> {
        if s.insts.is_empty()
            && let Some((r, neg)) = direct_cond(self.p.layout, f)
        {
            return Ok((r, neg, CondForm::Bool));
        }
        let read = |v: Value| {
            f.values
                .iter()
                .position(|w| w == v)
                .map(|i| T::Atom(i as u32))
        };
        let x = expr(&f.cond, &read).ok_or("the condition reads a value that is not live")?;
        let nx = expr(&Expr::Not(Box::new(f.cond.clone())), &read).ok_or("not live")?;
        let e = by_position(&f.cond, &f.values.to_vec()).ok_or("not live")?;
        let ne = Expr::Not(Box::new(e.clone()));
        let mut cands = vec![
            (false, CondForm::Bool, x, e),
            (true, CondForm::Bool, nx, ne),
        ];
        if let Some((neg, d)) = xor_diff(&f.cond) {
            let t = expr(&d, &read).ok_or("not live")?;
            let pd = by_position(&d, &f.values.to_vec()).ok_or("not live")?;
            cands.push((neg, CondForm::XorDiff, t, pd));
        }
        for (neg, form, want, e) in cands {
            let (from, to) = match clear {
                true => (want.clone(), T::Const(0)),
                false => (T::Const(0), want.clone()),
            };
            let (end, mut got) = self.run(s, pc, self.start(from))?;
            self.untouched()?;
            crate::backend_terms_shift::normalize_mux_state(&mut got.regs, &mut got.mem);
            if got == self.start(to) {
                let touched: Vec<usize> = crate::rmir_block::reads(&f.cond)
                    .into_iter()
                    .filter_map(|v| f.values.iter().position(|w| w == v))
                    .collect();
                let stops = self.stops(&touched, Cache::default(), &[])?;
                if end > pc {
                    let effect = Effect::Cond(e, !clear);
                    self.out.spans.insert(
                        pc,
                        Span {
                            end,
                            effect,
                            stops,
                            in_cache: Cache::default(),
                            zero_in: Vec::new(),
                            zero_out: Vec::new(),
                            below: None,
                            below_expr: None,
                            out_cache: Cache::default(),
                        },
                    );
                }
                return Ok((self.p.layout.cond(), neg, form));
            }
        }
        Err(format!(
            "{:?}: the instances do not compute the condition",
            s.at
        ))
    }
}
