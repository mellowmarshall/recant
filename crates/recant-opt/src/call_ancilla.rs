//! Clean-ancilla `call`/`uncall` pair analysis (issue #26, slice 2).
//!
//! A pure, flag-free, memory-free procedure `p` that passes every store slot
//! in-place has a read/write footprint (`touch`) and a set of slots it can
//! change on exit (`modified`). Any slot written by `p` whose entry and exit
//! are both guarded by unconditional zero assertions on every returning path
//! (every `local` / `delocal` and `for` index lowered by `recant-syntax`) is
//! restored to 0 on exit in both directions (by Core Law L1 invertibility), so
//! it is excluded from `modified`.
//!
//! When `main` runs `call p`, leaves every slot in `touch` untouched until a
//! matching `uncall p` (and symmetrically for `uncall p; ...; call p`), and
//! every slot in `modified` was known 0 before `call p`, replacing `uncall p`
//! with one `burn` per slot in `modified` preserves the forward behavior
//! bit-for-bit on every input (including any stop inside `call p`).

use crate::ancilla;
use recant_mir::ir::{BinOp, Block, Expr, Instr, Label, Link, Module, Proc, Region, Value};
use std::collections::{HashMap, HashSet};

/// Static purity and footprint summary of one table procedure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcSummary {
    /// No `Mem`, no `Flag`, and every call argument list and block tail passes
    /// each slot in-place (transitively across all callees).
    pub pure_inplace: bool,
    /// Every store slot read or written by the procedure (transitively).
    pub touch: Vec<bool>,
    /// Every store slot written by the procedure (transitively, including
    /// self-restored locals).
    pub writes: Vec<bool>,
    /// Store slots that the procedure may leave changed from their entry word
    /// on a returning run (excludes statically zero-bracketed locals).
    pub modified: Vec<bool>,
}

/// One clean-ancilla `call`/`uncall` pair of a block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallAncilla {
    /// The called procedure's index in `Module::procs`.
    pub proc: usize,
    /// Body position of the computing call (`call p` or `uncall p`).
    pub call: usize,
    /// Body position of the uncomputing inverse call (`uncall p` or `call p`).
    pub uncall: usize,
    /// Store slots modified by `p` (all known 0 before `call`), ascending.
    pub slots: Vec<usize>,
}

/// Local (single-procedure) facts before transitive propagation.
struct LocalInfo {
    pure_inplace: bool,
    touch: Vec<bool>,
    direct_writes: Vec<bool>,
    callees: Vec<usize>,
}

/// Compute `value -> slot` safely without panicking on malformed blocks.
fn safe_slots(b: &Block, n_vars: usize) -> Option<HashMap<Value, usize>> {
    if b.head.values().len() != n_vars {
        return None;
    }
    let mut slot: HashMap<Value, usize> = b
        .head
        .values()
        .iter()
        .enumerate()
        .map(|(s, v)| (*v, s))
        .collect();
    for i in &b.body {
        match i {
            Instr::Update { dst, src, .. }
            | Instr::Mem { dst, src, .. }
            | Instr::Flag { dst, src, .. } => {
                let s = *slot.get(src)?;
                slot.insert(*dst, s);
            }
            Instr::Swap { dst, src } => {
                let (a, c) = (*slot.get(&src.0)?, *slot.get(&src.1)?);
                slot.insert(dst.0, a);
                slot.insert(dst.1, c);
            }
            Instr::Call { results, .. } => {
                if results.len() != n_vars {
                    return None;
                }
                slot.extend(results.iter().enumerate().map(|(s, v)| (*v, s)));
            }
        }
    }
    Some(slot)
}

fn mark_expr(e: &Expr, slot: &HashMap<Value, usize>, out: &mut [bool]) -> bool {
    let mut ok = true;
    e.each_value(&mut |v| match slot.get(&v) {
        Some(&s) if s < out.len() => out[s] = true,
        _ => ok = false,
    });
    ok
}

pub(crate) fn in_place(vals: &[Value], slot: &HashMap<Value, usize>, n_vars: usize) -> bool {
    vals.len() == n_vars
        && vals
            .iter()
            .enumerate()
            .all(|(s, v)| slot.get(v) == Some(&s))
}

fn local_info(p: &Proc, n_vars: usize, n_procs: usize) -> LocalInfo {
    let mut pure_inplace = true;
    let mut touch = vec![false; n_vars];
    let mut direct_writes = vec![false; n_vars];
    let mut callees = Vec::new();
    for b in &p.blocks {
        let Some(slot) = safe_slots(b, n_vars) else {
            pure_inplace = false;
            continue;
        };
        if let Link::Fork(f) = &b.head
            && !mark_expr(&f.cond, &slot, &mut touch)
        {
            pure_inplace = false;
        }
        for i in &b.body {
            match i {
                Instr::Update { src, e, .. } => {
                    if let Some(&s) = slot.get(src) {
                        touch[s] = true;
                        direct_writes[s] = true;
                    } else {
                        pure_inplace = false;
                    }
                    if !mark_expr(e, &slot, &mut touch) {
                        pure_inplace = false;
                    }
                }
                Instr::Swap { src, .. } => {
                    for v in [src.0, src.1] {
                        if let Some(&s) = slot.get(&v) {
                            touch[s] = true;
                            direct_writes[s] = true;
                        } else {
                            pure_inplace = false;
                        }
                    }
                }
                Instr::Mem { src, addr, .. } => {
                    pure_inplace = false;
                    if let Some(&s) = slot.get(src) {
                        touch[s] = true;
                        direct_writes[s] = true;
                    }
                    mark_expr(addr, &slot, &mut touch);
                }
                Instr::Flag { src, .. } => {
                    pure_inplace = false;
                    if let Some(&s) = slot.get(src) {
                        touch[s] = true;
                        direct_writes[s] = true;
                    }
                }
                Instr::Call { proc, args, .. } => {
                    if *proc >= n_procs || !in_place(args, &slot, n_vars) {
                        pure_inplace = false;
                    }
                    if *proc < n_procs && !callees.contains(proc) {
                        callees.push(*proc);
                    }
                }
            }
        }
        if let Link::Fork(f) = &b.tail
            && !mark_expr(&f.cond, &slot, &mut touch)
        {
            pure_inplace = false;
        }
        if !in_place(b.tail.values(), &slot, n_vars) {
            pure_inplace = false;
        }
    }
    LocalInfo {
        pure_inplace,
        touch,
        direct_writes,
        callees,
    }
}

/// Live forward CFG of a pure in-place procedure, pruning dead literal forks.
struct LiveCfg {
    begin: usize,
    end: usize,
    live_blocks: Vec<bool>,
    succs: Vec<Vec<usize>>,
    preds: Vec<Vec<usize>>,
    assert_zero: Vec<Option<usize>>,
}

fn zero_expr_slot(cond: &Expr, values: &[Value]) -> Option<usize> {
    let val_slot = |v: Value| values.iter().position(|w| *w == v);
    match cond {
        Expr::Bin(BinOp::Eq, a, b) => match (a.as_ref(), b.as_ref()) {
            (Expr::Val(v), Expr::Lit(0)) | (Expr::Lit(0), Expr::Val(v)) => val_slot(*v),
            _ => None,
        },
        Expr::Not(inner) => match inner.as_ref() {
            Expr::Val(v) => val_slot(*v),
            _ => None,
        },
        _ => None,
    }
}

fn live_cfg(p: &Proc) -> Option<LiveCfg> {
    let n = p.blocks.len();
    let begin = p
        .blocks
        .iter()
        .position(|b| matches!(b.head, Link::Ends(_)))?;
    let end = p
        .blocks
        .iter()
        .position(|b| matches!(b.tail, Link::Ends(_)))?;
    let mut heads: HashMap<Label, usize> = HashMap::new();
    for (bi, b) in p.blocks.iter().enumerate() {
        for &l in b.head.labels() {
            heads.insert(l, bi);
        }
    }
    let mut live_blocks = vec![false; n];
    let mut live_labels: HashSet<Label> = HashSet::new();
    let mut succs = vec![Vec::new(); n];
    let mut preds = vec![Vec::new(); n];
    let mut stack = vec![begin];
    live_blocks[begin] = true;
    while let Some(bi) = stack.pop() {
        let out_labels: Vec<Label> = match &p.blocks[bi].tail {
            Link::Ends(_) => Vec::new(),
            Link::Jump(l, _) => vec![*l],
            Link::Fork(f) => match &f.cond {
                Expr::Lit(0) => vec![f.labels[1]],
                Expr::Lit(_) => vec![f.labels[0]],
                _ => vec![f.labels[0], f.labels[1]],
            },
        };
        for l in out_labels {
            let &next = heads.get(&l)?;
            live_labels.insert(l);
            if !succs[bi].contains(&next) {
                succs[bi].push(next);
                preds[next].push(bi);
            }
            if !live_blocks[next] {
                live_blocks[next] = true;
                stack.push(next);
            }
        }
    }
    let assert_zero = p
        .blocks
        .iter()
        .enumerate()
        .map(|(bi, b)| {
            if !live_blocks[bi] {
                return None;
            }
            let Link::Fork(f) = &b.head else {
                return None;
            };
            if f.region != Region::If {
                return None;
            }
            if !live_labels.contains(&f.labels[0]) || live_labels.contains(&f.labels[1]) {
                return None;
            }
            zero_expr_slot(&f.cond, &f.values)
        })
        .collect();
    Some(LiveCfg {
        begin,
        end,
        live_blocks,
        succs,
        preds,
        assert_zero,
    })
}

/// Does block `b` write slot `s` directly or via a call whose `modified`
/// contains `s`?
fn block_writes_slot(b: &Block, s: usize, modified: &[Vec<bool>]) -> bool {
    let slot = ancilla::slots(b);
    for i in &b.body {
        match i {
            Instr::Update { src, .. } | Instr::Mem { src, .. } | Instr::Flag { src, .. } => {
                if slot.get(src) == Some(&s) {
                    return true;
                }
            }
            Instr::Swap { src, .. } => {
                if slot.get(&src.0) == Some(&s) || slot.get(&src.1) == Some(&s) {
                    return true;
                }
            }
            Instr::Call { proc, .. } => {
                if modified.get(*proc).is_none_or(|m| m[s]) {
                    return true;
                }
            }
        }
    }
    false
}

/// Is slot `s` guaranteed 0 at entry (before any write) and at exit (after all
/// writes) on every returning execution of `p`?
fn zero_bracketed(p: &Proc, cfg: &LiveCfg, s: usize, modified: &[Vec<bool>]) -> bool {
    if !cfg.live_blocks[cfg.end] {
        return false;
    }
    let writes_s: Vec<bool> = p
        .blocks
        .iter()
        .map(|b| block_writes_slot(b, s, modified))
        .collect();
    // Forward DFS from begin: stop at AssertZero(s); fail if a write to `s` or
    // `end` is reachable before AssertZero(s).
    let mut seen = vec![false; p.blocks.len()];
    let mut stack = vec![cfg.begin];
    seen[cfg.begin] = true;
    while let Some(bi) = stack.pop() {
        if cfg.assert_zero[bi] == Some(s) {
            continue;
        }
        if writes_s[bi] || bi == cfg.end {
            return false;
        }
        for &next in &cfg.succs[bi] {
            if !seen[next] {
                seen[next] = true;
                stack.push(next);
            }
        }
    }
    // Backward DFS from end: fail if a write to `s` or `begin` is reachable
    // without passing AssertZero(s) (whose own body does not write `s`).
    let mut seen_back = vec![false; p.blocks.len()];
    let mut back = vec![cfg.end];
    seen_back[cfg.end] = true;
    while let Some(bi) = back.pop() {
        if writes_s[bi] {
            return false;
        }
        if cfg.assert_zero[bi] == Some(s) {
            continue;
        }
        if bi == cfg.begin {
            return false;
        }
        for &prev in &cfg.preds[bi] {
            if !seen_back[prev] {
                seen_back[prev] = true;
                back.push(prev);
            }
        }
    }
    true
}

/// Summarize every procedure in `m.procs` for clean-ancilla call-pair analysis.
pub fn summarize(m: &Module) -> Vec<ProcSummary> {
    let n_vars = m.vars.len();
    let n_procs = m.procs.len();
    let locals: Vec<LocalInfo> = m
        .procs
        .iter()
        .map(|p| local_info(p, n_vars, n_procs))
        .collect();
    let mut pure_inplace: Vec<bool> = locals.iter().map(|l| l.pure_inplace).collect();
    let mut touch: Vec<Vec<bool>> = locals.iter().map(|l| l.touch.clone()).collect();
    let mut writes: Vec<Vec<bool>> = locals.iter().map(|l| l.direct_writes.clone()).collect();
    loop {
        let mut changed = false;
        for i in 0..n_procs {
            for &q in &locals[i].callees {
                if !pure_inplace[q] && pure_inplace[i] {
                    pure_inplace[i] = false;
                    changed = true;
                }
                for s in 0..n_vars {
                    if touch[q][s] && !touch[i][s] {
                        touch[i][s] = true;
                        changed = true;
                    }
                    if writes[q][s] && !writes[i][s] {
                        writes[i][s] = true;
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    let cfgs: Vec<Option<LiveCfg>> = (0..n_procs)
        .map(|i| pure_inplace[i].then(|| live_cfg(&m.procs[i])).flatten())
        .collect();
    // Least fixed point for `modified` (monotone in `modified`).
    let mut modified = vec![vec![false; n_vars]; n_procs];
    loop {
        let mut next = vec![vec![false; n_vars]; n_procs];
        for i in 0..n_procs {
            if !pure_inplace[i] {
                next[i] = writes[i].clone();
                continue;
            }
            let Some(cfg) = &cfgs[i] else {
                next[i] = writes[i].clone();
                continue;
            };
            for s in 0..n_vars {
                let raw =
                    locals[i].direct_writes[s] || locals[i].callees.iter().any(|&q| modified[q][s]);
                if raw && !zero_bracketed(&m.procs[i], cfg, s, &modified) {
                    next[i][s] = true;
                }
            }
        }
        if next == modified {
            break;
        }
        modified = next;
    }
    (0..n_procs)
        .map(|i| ProcSummary {
            pure_inplace: pure_inplace[i],
            touch: std::mem::take(&mut touch[i]),
            writes: std::mem::take(&mut writes[i]),
            modified: std::mem::take(&mut modified[i]),
        })
        .collect()
}
