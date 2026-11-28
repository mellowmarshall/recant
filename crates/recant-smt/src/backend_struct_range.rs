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
//!   empty), a listed access whose address is `Val(i)`, `Lit(b) + Val(i)`
//!   or `Val(i) + Lit(b)` (an exchange or an exclusive or) needs no
//!   contract and, in its block's facts, `Below(i, n)` by `i`'s
//!   position at the statement with `b + n <= msize` in 64 bits (so `b + i`
//!   cannot wrap). Its address register holds the term of its R-MIR
//!   address, which the unguarded instance takes with no proof; the span
//!   records `(i, n)`, which the simulation certificates claim of where it
//!   runs. A listed access with neither form, or no such fact, is
//!   checked as any unguarded one: refused.

use super::Check;
use recant_backend::ranges::{Fact, indexed, masked};
use recant_backend::{At, Compiled, Step, Target};
use recant_mir::ir::{Expr, Instr, Link, MemOp, Module, Value};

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
        return match p.facts.iter().all(Vec::is_empty) {
            true => Ok(()),
            false => Err("range facts without an unmasked access".into()),
        };
    }
    let msize = p.layout.msize();
    for &(b, s) in &p.unmasked {
        let i = m.main.blocks.get(b).and_then(|blk| blk.body.get(s));
        let Some(Instr::Mem { op, addr, .. }) = i else {
            return Err(format!("unmasked ({b}, {s}): not an access of main"));
        };
        // an asserted access needs no contract (its facts are claimed),
        // and is listed only with no partial mask
        if p.bits.is_empty() && masked(addr).is_none() && indexed(addr).is_some() {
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
    if p.facts.len() != m.main.blocks.len() {
        return Err(format!(
            "{} fact lists for {} blocks",
            p.facts.len(),
            m.main.blocks.len()
        ));
    }
    let begin = m
        .main
        .blocks
        .iter()
        .position(|b| matches!(b.head, Link::Ends(_)));
    if let Some(b) = begin.filter(|b| p.facts[*b].contains(&Fact::Dead)) {
        return Err(format!("range fact Dead at the begin block {b}"));
    }
    for f in p.facts.iter().flatten() {
        let ok = match *f {
            Fact::Below(x, k) => x < n && k > 0,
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

/// A listed access's bound and the address its code takes.
pub(super) type Below = ((usize, u32), Expr);

impl Check<'_> {
    /// The unmasked or asserted access of step `s` with the R-MIR address
    /// `addr`: its `i`'s position and bound, and the address its code
    /// takes (module doc, The access, An asserted access).
    pub(super) fn unmasked(&self, s: &Step, addr: &Expr, slots: &[Value]) -> Option<Below> {
        let At::Stmt(j) = s.at else { return None };
        let listed = self.p.unmasked.binary_search(&(s.block, j)).is_ok();
        if s.target != Target::Main || !listed {
            return None;
        }
        let at = |v: Value| slots.iter().position(|w| *w == v);
        if let Some((v, k)) = masked(addr) {
            return Some(((at(v)?, k), Expr::Val(v)));
        }
        let (v, b) = indexed(addr)?;
        let x = at(v)?;
        let msize = u64::from(self.p.layout.msize());
        let n = self
            .p
            .facts
            .get(s.block)?
            .iter()
            .filter_map(|f| match *f {
                Fact::Below(y, n) if y == x && u64::from(b) + u64::from(n) <= msize => Some(n),
                _ => None,
            })
            .min()?;
        Some(((x, n), addr.clone()))
    }
}
