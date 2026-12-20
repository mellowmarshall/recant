//! The range contract in the structural check (#793): the backend's
//! unmasked accesses (`Compiled::unmasked`) and range facts
//! (`Compiled::facts`) are checked for form only. The facts are not
//! trusted: the simulation certificates claim them ([`crate::sim_range`]).
//!
//! - **The lists.** `bits` is sorted, unique, below the variable count
//!   and has no 0 mask. `unmasked` is sorted and unique, empty with no
//!   contract (`zero` and `bits` both empty), and names only
//!   exclusive-or accesses (`x ^= m[e]`) of `main` whose address is
//!   `Val(i) & Lit(2^k - 1)`, with `k >= 1` and `2^k <= msize`.
//!   `facts` is empty with `unmasked` empty, else one list per block of
//!   `main`, each fact's positions below the variable count and each
//!   bound above 0, and no `Dead` at `begin`.
//! - **The access.** At an unmasked access, the address register may hold
//!   `T`, the term of the statement's `i`, where its R-MIR address is
//!   `T & (2^k - 1)`: the unguarded `mxor` takes it with no
//!   proof that it is below `msize`, and the span records `(i, 2^k)`
//!   (`Span::below`), which the simulation certificates claim `T < 2^k`
//!   of where it runs.
//! - **An asserted access** (#921). With no partial mask (`bits`
//!   empty), a listed access (an exchange or an exclusive or) whose
//!   address is `Val(i)` with closed terms added or subtracted, `b` their
//!   sum (`Lit(b) + Val(i)`, `Lit(a) + (Val(i) + (256 >> 1))`, #2048),
//!   needs no contract and, in its block's facts, `Below(i, n)` by `i`'s
//!   position at the statement with `b + n <= msize` in 64 bits (so `b + i`
//!   cannot wrap). Its address register holds the term of its R-MIR
//!   address, which the unguarded instance takes with no proof; the span
//!   records `(i, n)`, which the simulation certificates claim of where it
//!   runs. A listed access with neither form, or no such fact, is
//!   checked as any unguarded one: refused.
//! - **A called code's asserted accesses** (#1063, `Compiled::called`).
//!   Only with no partial mask; each entry is a procedure in either
//!   direction, named once, whose code the program has; its accesses are sorted, unique,
//!   not empty, and each an access of its code with the asserted address
//!   form (never a mask); its facts are one list per block of its code,
//!   each a `Below` (positions below the variable count, bound above 0)
//!   or `Dead`, and no `Dead` at `begin`. Each access is then checked as an
//!   asserted access of `main` is, against its own code's facts.

use super::Check;
use recant_backend::ranges::{
    Called, ExprFact, Fact,
    expr::{candidates, fits, has_val, normalize},
    masked,
};
use recant_backend::{At, Compiled, Step, Target};
use recant_mir::ir::{BinOp, Expr, Instr, Link, MemOp, Module, Proc, Value};

/// Verify `p`'s range lists against `m` (module doc, The lists).
pub(super) fn verify(m: &Module, p: &Compiled) -> Result<(), String> {
    let n = m.vars.len();
    let bits_ok = p.bits.windows(2).all(|w| w[0].0 < w[1].0);
    if !bits_ok || p.bits.iter().any(|(i, k)| *i >= n || *k == 0) {
        return Err(format!(
            "range bits {:?}: not sorted, unique, < {n}",
            p.bits
        ));
    }
    if !p.unmasked.windows(2).all(|w| w[0] < w[1]) {
        return Err(format!("unmasked {:?}: not sorted, unique", p.unmasked));
    }
    if p.unmasked.is_empty() {
        return match p.facts.iter().all(Vec::is_empty) && p.expr_facts.is_empty() {
            true => Ok(()),
            false => Err("range facts without an unmasked access".into()),
        };
    }
    if !p.bits.is_empty() && !p.expr_facts.is_empty() {
        return Err("expression range facts under a partial mask".into());
    }
    let msize = p.layout.msize();
    for &(b, s) in &p.unmasked {
        let i = m.main.blocks.get(b).and_then(|blk| blk.body.get(s));
        let Some(Instr::Mem { op, addr, .. }) = i else {
            return Err(format!("unmasked ({b}, {s}): not an access of main"));
        };
        if p.bits.is_empty()
            && masked(addr).is_none()
            && (linear(addr).is_some()
                || (!p.expr_facts.is_empty() && !candidates(addr).is_empty()))
        {
            continue;
        }
        if p.zero.is_empty() && p.bits.is_empty() {
            return Err("unmasked accesses without a contract".into());
        }
        if *op != MemOp::Xor {
            return Err(format!("unmasked ({b}, {s}): an exchange, not `^=`"));
        }
        match masked(addr) {
            Some((_, k)) if k <= msize => {}
            _ => return Err(format!("unmasked ({b}, {s}): no mask below msize")),
        }
    }
    facts(&m.main, &p.facts, n)?;
    expr_facts(&m.main, &p.expr_facts, n)
}

fn expr_facts(code: &Proc, ef: &[Vec<ExprFact>], n: usize) -> Result<(), String> {
    if ef.is_empty() {
        return Ok(());
    }
    if ef.len() != code.blocks.len() {
        return Err(format!(
            "{} expression fact lists for {} blocks",
            ef.len(),
            code.blocks.len()
        ));
    }
    for (e, limit) in ef.iter().flatten() {
        let mut ok = *limit > 0 && !e.can_assert() && has_val(e);
        e.each_value(&mut |v| ok &= (v.0 as usize) < n);
        if !ok {
            return Err(format!(
                "expression range fact ({e:?}, {limit}): malformed for {n} variables"
            ));
        }
    }
    Ok(())
}

/// Verify `facts` as code `code`'s (module doc, The lists): one list per
/// block, no `Dead` at `begin`, each fact's positions below `n` and each
/// bound above 0.
fn facts(code: &Proc, facts: &[Vec<Fact>], n: usize) -> Result<(), String> {
    if facts.len() != code.blocks.len() {
        return Err(format!(
            "{} fact lists for {} blocks",
            facts.len(),
            code.blocks.len()
        ));
    }
    let begin = code
        .blocks
        .iter()
        .position(|b| matches!(b.head, Link::Ends(_)));
    if let Some(b) = begin.filter(|b| facts[*b].contains(&Fact::Dead)) {
        return Err(format!("range fact Dead at the begin block {b}"));
    }
    for f in facts.iter().flatten() {
        let ok = match *f {
            Fact::Below(x, k) | Fact::OffsetBelow(x, _, k) => x < n && k > 0,
            Fact::NonZero(x) => x < n,
            Fact::Sum(a, b, c) => a < n && b < n && c < n,
            Fact::Le(a, b) => a < n && b < n,
            Fact::Dead => true,
        };
        if !ok {
            return Err(format!("range fact {f:?}: malformed for {n} variables"));
        }
    }
    Ok(())
}

/// Verify `p`'s called codes' asserted lists against `m` (module doc, A
/// called code's asserted accesses).
pub(super) fn verify_called(m: &Module, p: &Compiled) -> Result<(), String> {
    if !p.called.is_empty() && !p.bits.is_empty() {
        return Err("called asserted accesses under a partial mask".into());
    }
    for (i, c) in p.called.iter().enumerate() {
        let t = c.target.prefix();
        if c.target == Target::Main || p.called[..i].iter().any(|d| d.target == c.target) {
            return Err(format!("called {t}: main, or named twice"));
        }
        let emitted = p.program.labels.contains_key(&c.target.entry());
        let code = c.target.code(m).filter(|_| emitted);
        let code = code.ok_or_else(|| format!("called {t}: no code"))?;
        verify_one(&code, c, m.vars.len()).map_err(|e| format!("called {t}: {e}"))?;
    }
    Ok(())
}

/// Verify one called code's lists against its code, of `n` variables.
fn verify_one(code: &Proc, c: &Called, n: usize) -> Result<(), String> {
    let sorted = c.unmasked.windows(2).all(|w| w[0] < w[1]);
    if c.unmasked.is_empty() || !sorted {
        return Err(format!(
            "unmasked {:?}: not sorted, unique, not empty",
            c.unmasked
        ));
    }
    for &(b, s) in &c.unmasked {
        let i = code.blocks.get(b).and_then(|blk| blk.body.get(s));
        let Some(Instr::Mem { addr, .. }) = i else {
            return Err(format!("unmasked ({b}, {s}): not an access"));
        };
        if masked(addr).is_some()
            || (linear(addr).is_none() && (c.expr_facts.is_empty() || candidates(addr).is_empty()))
        {
            return Err(format!("unmasked ({b}, {s}): not an asserted address"));
        }
    }
    if let Some(f) = c
        .facts
        .iter()
        .flatten()
        .find(|f| !matches!(f, Fact::Below(..) | Fact::OffsetBelow(..) | Fact::Dead))
    {
        return Err(format!("range fact {f:?}: not an asserted one"));
    }
    facts(code, &c.facts, n)?;
    expr_facts(code, &c.expr_facts, n)
}

pub(super) enum BoundKind {
    Slot(usize, u32, u32),
    Expr(Expr, u32),
}

/// A listed access's bound and the address its code takes.
pub(super) type Below = (BoundKind, Expr);

/// The address `Val(i)` with closed terms (a literal, or one such as
/// `256 >> 1` that reads no value, #2048) added or subtracted: `(i, b)`.
fn linear(mut addr: &Expr) -> Option<(Value, u32)> {
    let closed = |e: &Expr| recant_mir::eval::eval(e, &|_| None);
    let mut base = 0u32;
    loop {
        match addr {
            Expr::Val(v) => return Some((*v, base)),
            Expr::Bin(op, a, b) => match (op, closed(a), closed(b)) {
                (BinOp::Add, Some(n), None) => {
                    base = base.wrapping_add(n);
                    addr = b;
                }
                (BinOp::Add, None, Some(n)) => {
                    base = base.wrapping_add(n);
                    addr = a;
                }
                (BinOp::Sub, None, Some(n)) => {
                    base = base.wrapping_sub(n);
                    addr = a;
                }
                _ => return None,
            },
            _ => return None,
        }
    }
}

impl Check<'_> {
    /// The unmasked or asserted access of step `s` with the R-MIR address
    /// `addr`: its `i`'s position and bound, and the address its code
    /// takes (module doc, The access, An asserted access).
    pub(super) fn unmasked(&self, s: &Step, addr: &Expr, slots: &[Value]) -> Option<Below> {
        let At::Stmt(j) = s.at else { return None };
        let (facts, unmasked) = self.p.ranged(s.target);
        if unmasked.binary_search(&(s.block, j)).is_err() {
            return None;
        }
        let at = |v: Value| slots.iter().position(|w| *w == v);
        // a mask is left out only in `main`, under the contract
        if let (Target::Main, Some((v, k))) = (s.target, masked(addr)) {
            return Some((BoundKind::Slot(at(v)?, 0, k), Expr::Val(v)));
        }
        let msize = self.p.layout.msize();
        if let Some((v, b)) = linear(addr)
            && let Some(x) = at(v)
            && let Some((offset, n)) = facts
                .get(s.block)
                .into_iter()
                .flatten()
                .filter_map(|f| {
                    let (y, delta, n) = match *f {
                        Fact::Below(y, n) => (y, 0, n),
                        Fact::OffsetBelow(y, offset, n) => (y, offset, n),
                        _ => return None,
                    };
                    let base = u64::from(b.wrapping_sub(delta));
                    (x == y && base + u64::from(n) <= u64::from(msize)).then_some((delta, n))
                })
                .min()
        {
            return Some((BoundKind::Slot(x, offset, n), addr.clone()));
        }
        if !self.p.bits.is_empty() {
            return None;
        }
        let efs = self.p.ranged_expr(s.target).get(s.block)?;
        let mut best: Option<(u32, Expr)> = None;
        for (base, e, doubled) in candidates(addr) {
            let Some(norm) = normalize(e, slots) else {
                continue;
            };
            for (fe, limit) in efs {
                if *fe == norm && fits(base, *limit, doubled, msize) {
                    match &best {
                        None => best = Some((*limit, norm.clone())),
                        Some((prev, _)) if *limit < *prev => best = Some((*limit, norm.clone())),
                        _ => {}
                    }
                }
            }
        }
        best.map(|(n, e)| (BoundKind::Expr(e, n), addr.clone()))
    }
}
