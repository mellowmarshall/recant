//! Bounded register-promoted data memory (slice 9, issue #878): promotes
//! `m[0..msize]` to homed PE cells `vars .. vars + msize` across one PE or
//! `K`-site clusters, streaming them through edge ports alongside store
//! variables.
//!
//! - **Constant address** (`eval(addr) == Some(k)`): fails closed with
//!   [`MapError::Assert`] if `k >= msize`; otherwise emits direct `SWAP`
//!   (`EXCH`) or `XOR` (`MXOR`) on cell `vars + k + 1` (0 temporaries, 1 op,
//!   guarded via `CSWAP` under `if` arms).
//! - **Counted-loop memory unrolling**: when a counted loop body (directly or
//!   through a callee) accesses memory with an address depending on the loop
//!   counter or loop-written variables, unrolls its `N` iterations within
//!   `MAX_OPS` so `base + i` folds to constants and `bounds(e, N)` proves
//!   statically.
//! - **Bounded runtime index**: when `addr` is runtime-valued, proves
//!   `[lo, hi]` with `hi < msize` via [`expr_range`] (failing closed with
//!   [`MapError::Assert`] before the `MAX_DYN_MEM` cap check, so an unproved
//!   index always returns `Assert` even when `msize > MAX_DYN_MEM`) and, for
//!   `msize <= MAX_DYN_MEM`, lowers via a guarded `CSWAP`/`XOR` mux over
//!   `k in lo..=hi` (failing closed with [`Unsupported::Memory`] when a proved
//!   in-bounds runtime index targets `msize > MAX_DYN_MEM`).

use super::clean::Step;
use super::error::{MapError, Unsupported};
use super::loops::Plan;
use super::region::{Item, Loop};
use super::state::Writes;
use super::walk::{Ctx, Vals, Walk, assert, control, define, in_order, order};
use recant_mir::ir::{BinOp, Expr, Instr, MemOp, Module, Proc, ShiftOp, UpdateOp, Value};

/// Maximum data-memory size supported for runtime-indexed guarded muxes.
pub(super) const MAX_DYN_MEM: usize = 16;

/// Conservative mask of bits that may be `1` in cell-indexed `e` under `known`.
fn possible_bits_known(e: &Expr, known: &[Option<u32>]) -> u32 {
    if let Some(k) = eval_known(e, known) {
        return k;
    }
    match e {
        Expr::Lit(k) => *k,
        Expr::Val(v) => (v.0 as usize)
            .checked_sub(1)
            .and_then(|i| known.get(i).copied().flatten())
            .unwrap_or(u32::MAX),
        Expr::Wide(..) => u32::MAX,
        Expr::Not(_) | Expr::Bin(BinOp::Eq | BinOp::Lt, ..) => 1,
        Expr::Shift(_, _, k) if *k >= 32 => 0,
        Expr::Shift(ShiftOp::Left, a, k) => possible_bits_known(a, known) << *k,
        Expr::Shift(ShiftOp::Right, a, k) => possible_bits_known(a, known) >> *k,
        Expr::Bin(BinOp::And, a, b) => {
            possible_bits_known(a, known) & possible_bits_known(b, known)
        }
        Expr::Bin(BinOp::Or | BinOp::Xor, a, b) => {
            possible_bits_known(a, known) | possible_bits_known(b, known)
        }
        Expr::Bin(BinOp::Mul, a, b) => {
            let (ma, mb) = (possible_bits_known(a, known), possible_bits_known(b, known));
            if ma == 0 || mb == 0 {
                0
            } else if ma <= 1 {
                mb
            } else if mb <= 1 {
                ma
            } else {
                u32::MAX
            }
        }
        Expr::Bin(..) => u32::MAX,
    }
}

/// Evaluate cell-indexed `e` under `known`.
fn eval_known(e: &Expr, known: &[Option<u32>]) -> Option<u32> {
    recant_mir::eval::eval(e, &|v| {
        let idx = (v.0 as usize).checked_sub(1)?;
        known.get(idx).copied().flatten()
    })
}

/// Sound closed unsigned range `[lo, hi]` for cell-indexed `e` under `known`:
/// for every assignment agreeing with `known`, `lo <= eval(e) <= hi`.
pub(super) fn expr_range(e: &Expr, known: &[Option<u32>]) -> (u32, u32) {
    if let Some(k) = eval_known(e, known) {
        return (k, k);
    }
    match e {
        Expr::Lit(k) => (*k, *k),
        Expr::Val(_) | Expr::Wide(..) => (0, u32::MAX),
        Expr::Not(_) | Expr::Bin(BinOp::Eq | BinOp::Lt, ..) => (0, 1),
        Expr::Shift(_, _, k) if *k >= 32 => (0, 0),
        Expr::Shift(ShiftOp::Right, a, k) => {
            let (la, ha) = expr_range(a, known);
            (la >> *k, ha >> *k)
        }
        Expr::Shift(ShiftOp::Left, ..) => (0, possible_bits_known(e, known)),
        Expr::Bin(BinOp::And, a, b) => {
            let (_, ha) = expr_range(a, known);
            let (_, hb) = expr_range(b, known);
            let mask = possible_bits_known(a, known) & possible_bits_known(b, known);
            (0, ha.min(hb).min(mask))
        }
        Expr::Bin(BinOp::Or | BinOp::Xor, a, b) => (
            0,
            possible_bits_known(a, known) | possible_bits_known(b, known),
        ),
        Expr::Bin(BinOp::Add, a, b) => {
            let (la, ha) = expr_range(a, known);
            let (lb, hb) = expr_range(b, known);
            match ha.checked_add(hb) {
                Some(hi) => (la + lb, hi),
                None => (0, u32::MAX),
            }
        }
        Expr::Bin(BinOp::Sub, a, b) => {
            let (la, ha) = expr_range(a, known);
            let (lb, hb) = expr_range(b, known);
            if la >= hb {
                (la - hb, ha - lb)
            } else {
                (0, u32::MAX)
            }
        }
        Expr::Bin(BinOp::Mul, a, b) => {
            let (la, ha) = expr_range(a, known);
            let (lb, hb) = expr_range(b, known);
            match ha.checked_mul(hb) {
                Some(hi) => (la * lb, hi),
                None => (0, u32::MAX),
            }
        }
        Expr::Bin(..) => (0, u32::MAX),
    }
}

/// Lower one `Instr::Mem` (`x <=> m[addr]` or `x ^= m[addr]`) in `ctx`.
pub(super) fn lower_mem(
    w: &mut Walk<'_>,
    p: &Proc,
    op: MemOp,
    dst: Value,
    x: usize,
    addr: &Expr,
    ctx: &mut Ctx,
) -> Result<(), MapError> {
    let vars = w.m.vars.len();
    let msize = w.msize;
    let (lo, hi) = expr_range(addr, &ctx.state.known);
    if lo == hi {
        let Ok(k_idx) = usize::try_from(lo) else {
            return Err(assert(p));
        };
        if k_idx >= msize {
            return Err(assert(p));
        }
        let mem_slot = vars + k_idx;
        let mem_cell = mem_slot + 1;
        match op {
            MemOp::Exch => {
                w.sites.swap(&mut ctx.code, x + 1, mem_cell, ctx.guard)?;
                ctx.steps.push(Step::Swap {
                    a: x + 1,
                    b: mem_cell,
                });
                ctx.state.step_swap(x, mem_slot, ctx.steps.len());
                ctx.writes.all[x] = true;
                ctx.writes.all[mem_slot] = true;
            }
            MemOp::Xor => {
                let (sx, rx) = w.sites.home[x];
                let rhs = Expr::Val(Value(mem_cell as u32));
                w.sites
                    .update(&mut ctx.code, sx, rx, UpdateOp::Xor, &rhs, ctx.guard)?;
                ctx.steps.push(Step::Update {
                    op: UpdateOp::Xor,
                    d: x + 1,
                    e: rhs.clone(),
                });
                ctx.state
                    .step_update(x, UpdateOp::Xor, &rhs, ctx.steps.len());
                ctx.writes.all[x] = true;
            }
        }
        ctx.vals.insert(dst, x);
        return Ok(());
    }
    if usize::try_from(hi).ok().is_none_or(|h| h >= msize) {
        return Err(assert(p));
    }
    if msize > MAX_DYN_MEM {
        return Err(MapError::Unsupported(Unsupported::Memory));
    }
    let (sx, rx) = w.sites.home[x];
    for k in lo..=hi {
        let eq = if k == 0 {
            Expr::Not(Box::new(addr.clone()))
        } else {
            Expr::Bin(BinOp::Eq, Box::new(addr.clone()), Box::new(Expr::Lit(k)))
        };
        let mem_cell = vars + k as usize + 1;
        w.with_guard(&mut ctx.code, &eq, ctx.guard, |w, g, code| match op {
            MemOp::Exch => w.sites.swap(code, x + 1, mem_cell, Some(g)),
            MemOp::Xor => {
                let rhs = Expr::Val(Value(mem_cell as u32));
                w.sites.update(code, sx, rx, UpdateOp::Xor, &rhs, Some(g))
            }
        })?;
    }
    ctx.steps.push(Step::MemDyn {
        op,
        d: x + 1,
        addr: addr.clone(),
        lo,
        hi,
        base: vars + 1,
    });
    ctx.state.step_mem_dyn(x, op, vars, lo, hi, ctx.steps.len());
    ctx.writes.all[x] = true;
    if op == MemOp::Exch {
        for k in lo..=hi {
            ctx.writes.all[vars + k as usize] = true;
        }
    }
    ctx.vals.insert(dst, x);
    Ok(())
}

/// Does callee `proc_idx` (or any callee it reaches) contain a non-literal
/// `Instr::Mem`?
fn callee_has_non_lit_mem(m: &Module, proc_idx: usize, seen: &mut [bool]) -> bool {
    if seen[proc_idx] {
        return false;
    }
    seen[proc_idx] = true;
    for block in &m.procs[proc_idx].blocks {
        for instr in &block.body {
            match instr {
                Instr::Mem { addr, .. } if !matches!(addr, Expr::Lit(_)) => return true,
                Instr::Call { proc, .. } if callee_has_non_lit_mem(m, *proc, seen) => return true,
                _ => {}
            }
        }
    }
    false
}

/// Collected loop-body facts for [`loop_needs_unroll`].
struct MemScan {
    written: Vec<bool>,
    addr_vars: Vec<usize>,
    has_call: bool,
    callee_non_lit: bool,
}

/// Scan `items` tracking SSA values in `vals` to gather variables written by
/// the loop, variables read by non-literal `Instr::Mem` addresses, and whether
/// any callee contains a non-literal `Instr::Mem`.
fn scan_mem_items(
    m: &Module,
    p: &Proc,
    items: &[Item],
    vals: &mut Vals,
    scan: &mut MemScan,
) -> Result<(), MapError> {
    for item in items {
        match item {
            Item::Link { out, into } => {
                in_order(p, out, vals)?;
                define(into, vals);
            }
            Item::Instr(instr) => match instr {
                Instr::Update { dst, src, .. } | Instr::Flag { dst, src, .. } => {
                    let v = vals.remove(src).ok_or_else(|| order(p))?;
                    vals.insert(*dst, v);
                    scan.written[v] = true;
                }
                Instr::Swap { dst, src } => {
                    let a = vals.remove(&src.0).ok_or_else(|| order(p))?;
                    let b = vals.remove(&src.1).ok_or_else(|| order(p))?;
                    vals.insert(dst.0, a);
                    vals.insert(dst.1, b);
                    scan.written[a] = true;
                    scan.written[b] = true;
                }
                Instr::Mem { dst, src, addr, .. } => {
                    let v = vals.remove(src).ok_or_else(|| order(p))?;
                    if !matches!(addr, Expr::Lit(_)) {
                        addr.each_value(&mut |val| {
                            if let Some(&var) = vals.get(&val) {
                                scan.addr_vars.push(var);
                            }
                        });
                    }
                    vals.insert(*dst, v);
                    scan.written[v] = true;
                }
                Instr::Call {
                    proc,
                    args,
                    results,
                    ..
                } => {
                    in_order(p, args, vals)?;
                    define(results, vals);
                    scan.has_call = true;
                    let mut seen = vec![false; m.procs.len()];
                    if callee_has_non_lit_mem(m, *proc, &mut seen) {
                        scan.callee_non_lit = true;
                    }
                }
            },
            Item::If(x) => {
                in_order(p, x.out, vals)?;
                for arm in &x.arms {
                    define(arm.head, vals);
                    scan_mem_items(m, p, &arm.items, vals, scan)?;
                    in_order(p, arm.tail, vals)?;
                }
                define(x.join, vals);
            }
            Item::Loop(lp) => {
                in_order(p, lp.enter, vals)?;
                define(lp.head, vals);
                scan_mem_items(m, p, &lp.body, vals, scan)?;
                in_order(p, lp.exit, vals)?;
                define(lp.ret.head, vals);
                scan_mem_items(m, p, &lp.ret.items, vals, scan)?;
                in_order(p, lp.ret.tail, vals)?;
                define(lp.after, vals);
            }
        }
    }
    Ok(())
}

/// Should counted loop `lp` be unrolled so its memory accesses fold to
/// constants on each iteration?
pub(super) fn loop_needs_unroll(
    m: &Module,
    p: &Proc,
    lp: &Loop,
    plan: &Plan,
    msize: usize,
) -> Result<bool, MapError> {
    if msize == 0 {
        return Ok(false);
    }
    let vars = m.vars.len();
    let mut scan = MemScan {
        written: vec![false; vars],
        addr_vars: Vec::new(),
        has_call: false,
        callee_non_lit: false,
    };
    scan.written[plan.entry_var] = true;
    scan.written[plan.exit_var] = true;
    let mut vals = Vals::new();
    define(lp.head, &mut vals);
    scan_mem_items(m, p, &lp.body, &mut vals, &mut scan)?;
    in_order(p, lp.exit, &mut vals)?;
    Ok(scan.callee_non_lit
        || (scan.has_call && !scan.addr_vars.is_empty())
        || scan.addr_vars.iter().any(|&v| scan.written[v]))
}

/// Unroll counted loop `lp` for `plan.trips` iterations directly into `ctx`,
/// keeping per-iteration constant state so `base + i` folds to constants and
/// `bounds(e, N)` proves statically.
pub(super) fn unroll_loop(
    w: &mut Walk<'_>,
    p: &Proc,
    lp: &Loop,
    plan: &Plan,
    ctx: &mut Ctx,
) -> Result<(), MapError> {
    let total = w.total();
    for iter in 0..plan.trips {
        define(lp.head, &mut ctx.vals);
        let saved_writes = std::mem::replace(&mut ctx.writes, Writes::new(total));
        let res = w.items(p, &lp.body, ctx);
        let body_writes = std::mem::replace(&mut ctx.writes, saved_writes);
        res?;
        if plan.has_ret && body_writes.all[plan.entry_var] {
            return Err(control(p));
        }
        if !plan.has_ret && (body_writes.calls[plan.entry_var] || body_writes.calls[plan.exit_var])
        {
            return Err(control(p));
        }
        ctx.writes.merge(&body_writes);
        in_order(p, lp.exit, &mut ctx.vals)?;
        if plan.has_ret && iter + 1 < plan.trips {
            define(lp.ret.head, &mut ctx.vals);
            w.items(p, &lp.ret.items, ctx)?;
            in_order(p, lp.ret.tail, &mut ctx.vals)?;
        }
    }
    for &(v, end) in &plan.post {
        if ctx.state.known[v] != Some(end) {
            return Err(control(p));
        }
    }
    define(lp.after, &mut ctx.vals);
    Ok(())
}
