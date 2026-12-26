#![doc = "Contiguous memory zero-check loop detection and zero-memory range tracking for `memset` restores and fast-path exit check elision."]

use crate::counted;
use crate::footprint::Facts;
use crate::memory::Words;
use crate::shape::Node;
use crate::stmt::Body;
use crate::undo::Undo;
use crate::vars::Vars;
use recant_mir::ir::{BinOp, Expr, Instr, MemOp, UpdateOp};
use std::collections::BTreeSet;
use std::fmt::Write;

pub(crate) const MIN_MEM_ZERO: u64 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MemZeroLoop {
    pub(crate) len_nodes: usize,
    pub(crate) idx: usize,
    pub(crate) tmp: usize,
    pub(crate) base: u64,
    pub(crate) count: u64,
    pub(crate) clears_idx: bool,
}

#[derive(Clone, Default)]
pub(crate) struct ZeroMem {
    guaranteed: Words,
    guarded: Vec<(usize, Words)>,
}

impl ZeroMem {
    pub(crate) fn new() -> ZeroMem {
        ZeroMem {
            guaranteed: Words::none(),
            guarded: Vec::new(),
        }
    }

    pub(crate) fn add_guaranteed(&mut self, lo: u64, hi: u64) {
        self.guaranteed.add(&Words::range(lo, hi));
    }

    pub(crate) fn add_guarded(&mut self, guard: usize, ranges: &[(u64, u64)]) {
        let mut w = Words::none();
        for &(lo, hi) in ranges {
            w.add(&Words::range(lo, hi));
        }
        self.guarded.push((guard, w));
    }

    pub(crate) fn covers_guaranteed(&self, ranges: &[(u64, u64)]) -> bool {
        let Some(have) = self.guaranteed.ranges() else {
            return false;
        };
        ranges
            .iter()
            .all(|&(lo, hi)| have.iter().any(|&(a, b)| a <= lo && hi <= b))
    }

    pub(crate) fn guard_for(&self, lo: u64, hi: u64) -> Option<usize> {
        self.guarded.iter().rev().find_map(|(id, w)| {
            let have = w.ranges()?;
            have.iter().any(|&(a, b)| a <= lo && hi <= b).then_some(*id)
        })
    }

    pub(crate) fn invalidate(&mut self, written: &Words) {
        if written.ranges() == Some(&[]) {
            return;
        }
        if !self.guaranteed.disjoint(written) {
            self.guaranteed = Words::none();
        }
        self.guarded.retain(|(_, w)| w.disjoint(written));
    }
}

fn base_plus_var(addr: &Expr, vars: &Vars, idx: usize) -> Option<u64> {
    match addr {
        Expr::Val(v) if vars.get(*v).ok()? == idx => Some(0),
        Expr::Bin(BinOp::Add, a, b) => match (&**a, &**b) {
            (Expr::Lit(base), Expr::Val(v)) | (Expr::Val(v), Expr::Lit(base))
                if vars.get(*v).ok()? == idx =>
            {
                Some(u64::from(*base))
            }
            _ => None,
        },
        _ => None,
    }
}

pub(crate) fn detect(
    facts: &Facts,
    vars: &Vars,
    ns: &[Node<'_>],
    start: &[Option<&Undo>],
    end: &[bool],
    zero_vars: &BTreeSet<usize>,
) -> Result<Option<MemZeroLoop>, String> {
    let Some(Node::Loop {
        entry,
        body,
        exit,
        ret,
    }) = ns.first()
    else {
        return Ok(None);
    };
    if start.first().is_some_and(Option::is_some) || end.first().copied().unwrap_or(false) {
        return Ok(None);
    }
    let Some((idx, 0, hi)) = counted::range(facts, vars, entry, body, exit, ret) else {
        return Ok(None);
    };
    let count = u64::from(hi) + 1;
    if count < MIN_MEM_ZERO {
        return Ok(None);
    }
    let [
        Node::Instr(Instr::Update {
            op: UpdateOp::Add,
            e: Expr::Lit(1),
            ..
        }),
    ] = ret.as_slice()
    else {
        return Ok(None);
    };
    if body.len() != 2 {
        return Ok(None);
    }
    let Node::Instr(Instr::Mem {
        op: MemOp::Xor,
        src,
        addr,
        ..
    }) = body[0]
    else {
        return Ok(None);
    };
    let tmp = vars.get(*src)?;
    if tmp == idx || !zero_vars.contains(&tmp) {
        return Ok(None);
    }
    let Some(base) = base_plus_var(addr, vars, idx) else {
        return Ok(None);
    };
    if base + count > facts.msize {
        return Ok(None);
    }
    if crate::zero::checked_var(&body[1], vars)? != Some(tmp) {
        return Ok(None);
    }
    let clears_idx = ns.get(1).is_some_and(|n| {
        start.get(1).is_none_or(Option::is_none)
            && !end.get(1).copied().unwrap_or(false)
            && matches!(
                n,
                Node::Instr(Instr::Update {
                    op: UpdateOp::Xor,
                    src,
                    e: Expr::Lit(k),
                    ..
                }) if vars.get(*src).ok() == Some(idx) && *k == hi
            )
    });
    Ok(Some(MemZeroLoop {
        len_nodes: if clears_idx { 2 } else { 1 },
        idx,
        tmp,
        base,
        count,
        clears_idx,
    }))
}

impl Body<'_, '_> {
    pub(crate) fn emit_memzero(&mut self, mz: MemZeroLoop, idx_zero: bool) {
        let idx_name = self.locals.var_name(mz.idx);
        if !idx_zero {
            self.indent();
            let _ = writeln!(self.text, "RC_ASSERT({idx_name} == 0u);");
        }
        let lo = mz.base;
        let hi = mz.base + mz.count;
        if !self.zero_mem.covers_guaranteed(&[(lo, hi)]) {
            let mem = self.mem_ptr();
            if let Some(guard) = self.zero_mem.guard_for(lo, hi) {
                self.indent();
                let _ = writeln!(
                    self.text,
                    "if (!rc_mz{guard}) {{ uint32_t rc_z = 0u; for (size_t rc_i = 0u; rc_i < {}u; rc_i++) rc_z |= {mem}[{lo}u + rc_i]; RC_ASSERT(rc_z == 0u); }}",
                    mz.count
                );
            } else {
                self.indent();
                let _ = writeln!(
                    self.text,
                    "{{ uint32_t rc_z = 0u; for (size_t rc_i = 0u; rc_i < {}u; rc_i++) rc_z |= {mem}[{lo}u + rc_i]; RC_ASSERT(rc_z == 0u); }}",
                    mz.count
                );
            }
        }
        if !mz.clears_idx {
            self.indent();
            let _ = writeln!(self.text, "{idx_name} = {}u;", mz.count - 1);
        }
    }
}
