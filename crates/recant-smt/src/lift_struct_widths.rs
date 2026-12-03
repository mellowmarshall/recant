//! The widths and phi entries of the structural lift check (#572,
//! [`crate::lift_struct`]), checked on the checker's own reading before
//! the walk. Trusted code, written apart from the reading's encoders
//! (`crate::llvm_bv::operand`, `crate::llvm_walk`), which check the same
//! on their own: one fault does not weaken both.
//!
//! **Widths.** Each use of a local value is at the width of the value's
//! one definition (its parameter, phi or instruction). Each rule lemma
//! (`crate::lift_rules`) takes operand `k` as a word below `2^w_k` that is
//! its bits' zero extension, `w_k` the width the instruction states for
//! that use; the walk discharges that premise from the definition, so the
//! two widths must be one (a `select`'s condition of 32 bits made its
//! lemma's `x0 < 2` a premise nothing gave, #566's finding). The same for
//! a phi's incoming value, a condition (1 bit: a branch, `assume`, a
//! guarded panic, a `select`) and each returned word (its width in
//! [`Func::rets`], in order: the result words a store adds come after
//! them, `crate::llvm_store`). A use with no definition is refused too.
//!
//! **Phi entries.** Each phi has one entry for each edge into its block
//! and none for another block, and two entries for one block hold one
//! value, as LLVM's verifier requires: the walk copies the entry of the
//! block it comes from (the first), so an entry for no edge, or a second
//! one with another value, is a value no run gives.

use crate::llvm_ir::{Arg, Func, Kind, Term};
use std::collections::HashMap;

/// Every use in `f` at its definition's width and every phi's entries
/// its block's edges, or the first that is not, by name.
pub fn check(f: &Func) -> Result<(), String> {
    let mut defs: HashMap<&str, u32> = HashMap::new();
    let mut edges: HashMap<&str, Vec<&str>> = HashMap::new();
    for p in &f.params {
        defs.insert(&p.name, p.width);
    }
    for b in &f.blocks {
        let names = b.phis.iter().map(|p| (&p.name, p.width));
        let insts = b
            .insts
            .iter()
            .filter_map(|i| Some((i.name.as_ref()?, i.width)));
        defs.extend(names.chain(insts).map(|(n, w)| (n.as_str(), w)));
        let to = match &b.term {
            Term::Br(t) => vec![t],
            Term::CondBr(_, t, e) => vec![t, e],
            Term::Ret(_) | Term::Beyond => vec![],
        };
        for t in to {
            edges.entry(t).or_default().push(&b.label);
        }
    }
    let name = &f.name;
    let at = |a: &Arg, w: u32, what: &str| -> Result<(), String> {
        let Arg::Local(n) = a else { return Ok(()) };
        match defs.get(n.as_str()) {
            Some(d) if *d == w => Ok(()),
            Some(d) => Err(format!(
                "`{name}`: `%{n}` has width {d}, used at width {w} ({what})"
            )),
            None => Err(format!("`{name}`: `%{n}` has no definition ({what})")),
        }
    };
    for b in &f.blocks {
        let mut want = edges.get(b.label.as_str()).cloned().unwrap_or_default();
        want.sort_unstable();
        for p in &b.phis {
            let mut got: Vec<&str> = p.incoming.iter().map(|(_, l)| l.as_str()).collect();
            got.sort_unstable();
            if got != want {
                return Err(format!(
                    "`{name}`: phi `%{}` has entries for {got:?}, its block's edges are from {want:?}",
                    p.name
                ));
            }
            for (a, l) in &p.incoming {
                if p.incoming.iter().any(|(x, k)| k == l && x != a) {
                    return Err(format!(
                        "`{name}`: phi `%{}` has two entries for `%{l}` with other values",
                        p.name
                    ));
                }
            }
            for (a, _) in &p.incoming {
                at(a, p.width, "a phi's incoming value")?;
            }
        }
        for i in &b.insts {
            let w = i.width;
            match &i.kind {
                Kind::Bin { a, b, .. } => [a, b].iter().try_for_each(|x| at(x, w, "an operand"))?,
                Kind::Icmp { w: aw, a, b, .. } => [a, b]
                    .iter()
                    .try_for_each(|x| at(x, *aw, "a compare's operand"))?,
                Kind::Select(c, a, b) => {
                    at(c, 1, "a select's condition")?;
                    [a, b]
                        .iter()
                        .try_for_each(|x| at(x, w, "a select's value"))?
                }
                Kind::Cast { from, a, .. } => at(a, *from, "a cast's operand")?,
                Kind::Freeze(a) => at(a, w, "a freeze's operand")?,
                Kind::Call(_, args) => args
                    .iter()
                    .try_for_each(|(aw, a)| at(a, *aw, "a call's argument"))?,
                Kind::Intrinsic(f, args) => {
                    for (k, (a, _)) in args.iter().enumerate() {
                        match (f.as_str(), k) {
                            ("abs", 1) => at(a, 1, "`abs`'s flag")?,
                            ("sadd.overflow" | "ssub.overflow", _) => {
                                at(a, 32, "an overflow intrinsic's operand")?
                            }
                            _ => at(a, w, "an intrinsic's argument")?,
                        }
                    }
                }
                Kind::Assume(c) => at(c, 1, "an assumption")?,
                Kind::NoPanic { c, .. } => at(c, 1, "a guarded panic's condition")?,
                Kind::Load { idx, from, .. } => at(idx, *from, "a load's index")?,
                Kind::Store { idx, from, val, .. } => {
                    at(idx, *from, "a store's index")?;
                    at(val, w, "a store's value")?
                }
            }
        }
        match &b.term {
            Term::CondBr(c, ..) => at(c, 1, "a branch's condition")?,
            Term::Ret(xs) if xs.len() > f.rets.len() => {
                return Err(format!(
                    "`{name}`: a return of {} words, {} result words",
                    xs.len(),
                    f.rets.len()
                ));
            }
            Term::Ret(xs) => {
                for (a, w) in xs.iter().zip(&f.rets) {
                    at(a, *w, "a result word")?;
                }
            }
            Term::Br(_) | Term::Beyond => {}
        }
    }
    Ok(())
}
