//! Guarded panics in this crate's own LLVM reading (#212), apart from the
//! lifter's (`recant_lift::panic`). A panic block ends with a call (no
//! result) of a function the module declares `noreturn`, then
//! `unreachable`. A branch to one is read as a jump to its other target
//! after a [`Kind::NoPanic`] instruction. `crate::llvm_walk` states it
//! twice, so that it is never hidden:
//! - as the precondition `pre_*panic_*`: where the block runs, the
//!   condition does not take the panic path;
//! - as a claim: the run panics nowhere ([`crate::llvm_walk::Reading::panic`]),
//!   which the precondition discharges. A claim whose precondition is
//!   lost is refuted on any input that panics.
//!
//! Refused: a jump to a panic block that no condition guards, a branch
//! whose both targets panic, a phi that names a panic block, a panic in
//! the entry block, and a panic block that no branch reaches. The
//! structural check takes the lifter's statement of the panics
//! (`Lifted::panics`) only when it names exactly this reading's
//! ([`all_stated`]).

use crate::llvm_ir::{Arg, Blk, Ins, Kind, Term};
use recant_lift::Lifted;
use recant_lift::llvm::Operand;
use recant_lift::{ops, walk};
use recant_syntax::ast::{Stmt, StmtKind, UpdateOp};

/// The functions `ir` declares `noreturn`: in the attributes after the
/// `declare` line's parameter list, or in an attribute group named there.
pub(crate) fn noreturn(ir: &str) -> Vec<String> {
    let groups: Vec<String> = ir
        .lines()
        .filter_map(|l| l.strip_prefix("attributes "))
        .filter_map(|l| l.split_once(" = "))
        .filter(|(_, body)| body.split_whitespace().any(|t| t == "noreturn"))
        .map(|(g, _)| g.trim().to_string())
        .collect();
    let mut out = Vec::new();
    for l in ir.lines().filter(|l| l.starts_with("declare ")) {
        let (Some(at), Some(close)) = (l.find('@'), l.rfind(')')) else {
            continue;
        };
        let Some(open) = l[at..].find('(').map(|i| at + i) else {
            continue;
        };
        let after = &l[close + 1..];
        if after
            .split_whitespace()
            .any(|t| t == "noreturn" || groups.iter().any(|g| g == t))
        {
            out.push(l[at + 1..open].trim_matches('"').to_string());
        }
    }
    out
}

/// Rewrite `blocks`: drop the panic blocks (`label`, callee), and read
/// each branch to one as a [`Kind::NoPanic`] and a jump to its other
/// target.
pub(crate) fn guard(blocks: Vec<Blk>, panics: &[(String, String)]) -> Result<Vec<Blk>, String> {
    let callee = |l: &str| panics.iter().find(|(p, _)| p == l).map(|(_, c)| c.clone());
    let mut out = Vec::new();
    let mut reached = Vec::new();
    for mut b in blocks {
        if callee(&b.label).is_some() {
            continue;
        }
        if let Some(p) = b
            .phis
            .iter()
            .find(|p| p.incoming.iter().any(|(_, l)| callee(l).is_some()))
        {
            return Err(format!("phi %{} names a panic block", p.name));
        }
        let (c, on, to, f) = match &b.term {
            Term::CondBr(c, t, e) => match (callee(t), callee(e)) {
                (Some(_), Some(_)) => {
                    return Err(format!("both targets of %{}'s branch panic", b.label));
                }
                (Some(f), None) => {
                    reached.push(t.clone());
                    (c.clone(), true, e.clone(), f)
                }
                (None, Some(f)) => {
                    reached.push(e.clone());
                    (c.clone(), false, t.clone(), f)
                }
                (None, None) => {
                    out.push(b);
                    continue;
                }
            },
            Term::Br(l) if callee(l).is_some() => {
                return Err(format!("%{} jumps to a panic with no guard", b.label));
            }
            _ => {
                out.push(b);
                continue;
            }
        };
        b.insts.push(Ins {
            name: None,
            width: 1,
            kind: Kind::NoPanic { c, on, callee: f },
        });
        b.term = Term::Br(to);
        out.push(b);
    }
    match panics.iter().find(|(l, _)| !reached.contains(l)) {
        Some((l, f)) => Err(format!("no branch reaches the panic block %{l} (@{f})")),
        None => Ok(out),
    }
}

/// The lifter states exactly the guarded panics of `f` (this reading's,
/// unrolled copies `label~j` taken as their block): none of `f` is
/// missing from `Lifted::panics`, and the lifter states none `f` lacks.
pub(crate) fn all_stated(f: &crate::llvm_ir::Func, l: &Lifted) -> Result<(), String> {
    let base = |s: &str| s.split('~').next().unwrap_or(s).to_string();
    let mut read: Vec<String> = f
        .blocks
        .iter()
        .filter(|b| {
            b.insts
                .iter()
                .any(|i| matches!(i.kind, Kind::NoPanic { .. }))
        })
        .map(|b| base(&b.label))
        .collect();
    let mut stated: Vec<String> = l.panics.iter().map(|p| p.block.clone()).collect();
    read.sort();
    read.dedup();
    stated.sort();
    match read == stated {
        true => Ok(()),
        false => Err(format!(
            "the guarded panics are at the end of {read:?}, the lifter states {stated:?}"
        )),
    }
}

/// The lifter states the guarded panic at the end of block `label`, on
/// condition `c` taken when `on`, of `callee` (`recant_lift::panic`): the
/// structural check refuses a lifted program that drops one. A copy of an
/// unrolled block (`label~j`) matches the lifter's original block.
pub(crate) fn stated(
    l: &Lifted,
    label: &str,
    (c, on): (&Arg, bool),
    callee: &str,
) -> Result<(), String> {
    let base = |s: &str| s.split('~').next().unwrap_or(s).to_string();
    let same = |x: &Operand| match (x, c) {
        (Operand::Local(a), Arg::Local(b)) => *a == base(b),
        (Operand::Const(a), Arg::Int(b)) => u64::from(*a) == *b,
        _ => false,
    };
    match l
        .panics
        .iter()
        .any(|p| p.block == base(label) && p.on == on && p.callee == callee && same(&p.cond))
    {
        true => Ok(()),
        false => Err(format!(
            "the guarded panic at the end of %{label} (@{callee}) is not stated by the lifter"
        )),
    }
}

impl crate::lift_struct_path::St<'_> {
    pub(crate) fn panic_assertion(
        &self,
        p: &mut crate::lift_struct_path::Path,
        cond: &Arg,
        on: bool,
        stmts: &[Stmt],
        at: &mut usize,
    ) -> Result<(), String> {
        let local = match cond {
            Arg::Local(n) => Some(n.as_str()),
            _ => None,
        };
        let (want, guard) = self.cond(p, cond, local, stmts, at)?;
        let StmtKind::If { c, t, f, d } = &guard.kind else {
            return Err("no reversible panic assertion".into());
        };
        let [arm] = t.as_slice() else {
            return Err("a panic assertion with no single then update".into());
        };
        let StmtKind::Update { x, .. } = &arm.kind else {
            return Err("a panic assertion with no then update".into());
        };
        let v = &x.text;
        let one = || ops::lit(1);
        let op = if on { UpdateOp::Add } else { UpdateOp::Sub };
        if *c != want
            || *d != ops::lit(u32::from(!on))
            || !self.fresh_ancilla(p, v)
            || *t != [walk::update(UpdateOp::Add, v, one())]
            || *f != [walk::update(UpdateOp::Sub, v, one())]
            || *self.next(stmts, at, "the panic assertion cleanup")? != walk::update(op, v, one())
        {
            return Err("a panic assertion that does not match the guarded branch".into());
        }
        Ok(())
    }
}
