//! Counted fixed-bound reversible loops (slice 7): structural recognition,
//! overflow-free trip-count verification, and lowering onto repeated chunks.
//!
//! Two counted loop forms map (any other loop fails closed with `Control`
//! before assertions are checked):
//! - **Return-stepped** ([`Form::Return`], `for i = lo to hi` and standalone
//!   `from i == lo do b loop i ±= step until i == hi`): `step != 0`, `b` does
//!   not write `i`, `lo..hi` advances without 32-bit wraparound with
//!   `(hi - lo) % step == 0`, and `N = |hi - lo| / step + 1` in `1..=MAX_TRIPS`.
//! - **Body-stepped** ([`Form::Body`], lifted in-place loops): empty return
//!   part, entry `k == lo_k`, exit `i == hi`, `i` and `k` each stepped once at
//!   top level by constant `±= step` (`step != 0`), proved `lo_i`, and
//!   overflow-free `N = |hi - lo_i| / step` in `1..=MAX_TRIPS`.

use super::clean::Step;
use super::error::MapError;
use super::mem;
use super::region::{Arm, Item, Loop};
use super::state::{State, eq_const};
use super::walk::{Ctx, Vals, Walk, assert, control, define, in_order, on_link, order};
use recant_mir::ir::{Dir, Expr, Instr, Proc, UpdateOp};

/// The most iterations one counted loop may run (matches the lifter's
/// `trips::MAX_PASSES`).
pub(super) const MAX_TRIPS: u32 = 1 << 16;

/// Whether a counter steps upward (`+=`) or downward (`-=`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StepDir {
    Add,
    Sub,
}

/// One constant counter step (`step != 0`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct StepOp {
    pub(super) dir: StepDir,
    pub(super) step: u32,
}

/// A structurally valid counted loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Form {
    /// `from idx == lo do b loop idx ±= step until idx == hi` (`trips >= 1`).
    Return {
        idx: usize,
        lo: u32,
        hi: u32,
        trips: u32,
    },
    /// `from entry == entry_lo do (...; exit ±= step; ...) loop skip until exit == exit_hi`.
    Body {
        entry_var: usize,
        entry_lo: u32,
        entry_op: StepOp,
        exit_var: usize,
        exit_hi: u32,
        exit_op: StepOp,
    },
}

/// Trip count for a return-stepped loop (`lo` to `hi` inclusive, no wraparound).
pub(super) fn trips_return(lo: u32, hi: u32, op: StepOp) -> Option<u32> {
    if op.step == 0 {
        return None;
    }
    let diff = match op.dir {
        StepDir::Add => hi.checked_sub(lo)?,
        StepDir::Sub => lo.checked_sub(hi)?,
    };
    if !diff.is_multiple_of(op.step) {
        return None;
    }
    let trips = (diff / op.step).checked_add(1)?;
    (trips <= MAX_TRIPS).then_some(trips)
}

/// Trip count for a body-stepped loop (`lo` to `hi`, step runs before exit test,
/// `trips >= 1`, no wraparound).
pub(super) fn trips_body(lo: u32, hi: u32, op: StepOp) -> Option<u32> {
    if op.step == 0 {
        return None;
    }
    let diff = match op.dir {
        StepDir::Add => hi.checked_sub(lo)?,
        StepDir::Sub => lo.checked_sub(hi)?,
    };
    if diff == 0 || !diff.is_multiple_of(op.step) {
        return None;
    }
    let trips = diff / op.step;
    (trips <= MAX_TRIPS).then_some(trips)
}

/// Advance `lo` by `op` `trips` times without 32-bit overflow or underflow.
pub(super) fn advance(lo: u32, op: StepOp, trips: u32) -> Option<u32> {
    if op.step == 0 {
        return None;
    }
    let delta = u32::try_from(u64::from(op.step).checked_mul(u64::from(trips))?).ok()?;
    match op.dir {
        StepDir::Add => lo.checked_add(delta),
        StepDir::Sub => lo.checked_sub(delta),
    }
}

/// A constant `+= step` or `-= step` (`step != 0`) update operator.
fn step_of(op: UpdateOp, e: &Expr) -> Option<StepOp> {
    let Expr::Lit(step) = *e else {
        return None;
    };
    if step == 0 {
        return None;
    }
    let dir = match op {
        UpdateOp::Add => StepDir::Add,
        UpdateOp::Sub => StepDir::Sub,
        _ => return None,
    };
    Some(StepOp { dir, step })
}

/// What a loop's return part `r` contains.
enum RetKind {
    Empty,
    Step(usize, StepOp),
    Other,
}

/// Classify a loop's return part `r` (also checking value order).
fn scan_ret(p: &Proc, ret: &Arm) -> Result<RetKind, MapError> {
    let mut vals = Vals::new();
    define(ret.head, &mut vals);
    let mut found: Option<(usize, StepOp)> = None;
    let mut other = false;
    for item in &ret.items {
        match item {
            Item::Link { out, into } => {
                in_order(p, out, &mut vals)?;
                define(into, &mut vals);
            }
            Item::Instr(Instr::Update { op, dst, src, e }) => {
                let Some(v) = vals.remove(src) else {
                    return Err(order(p));
                };
                vals.insert(*dst, v);
                match step_of(*op, e) {
                    Some(so) if found.is_none() => found = Some((v, so)),
                    _ => other = true,
                }
            }
            _ => other = true,
        }
    }
    if other {
        return Ok(RetKind::Other);
    }
    in_order(p, ret.tail, &mut vals)?;
    Ok(match found {
        None => RetKind::Empty,
        Some((v, so)) => RetKind::Step(v, so),
    })
}

/// Syntactic writes inside a loop body (calls are checked separately on walk).
struct BodyInfo {
    top_steps: Vec<Vec<Option<StepOp>>>,
    other_writes: Vec<bool>,
}

/// Record every direct write in `items` (at `top` level vs inside nested
/// regions), tracking SSA values in `vals`.
fn scan_items(
    p: &Proc,
    items: &[Item],
    vals: &mut Vals,
    top: bool,
    info: &mut BodyInfo,
) -> Result<(), MapError> {
    for item in items {
        match item {
            Item::Link { out, into } => {
                in_order(p, out, vals)?;
                define(into, vals);
            }
            Item::Instr(instr) => match instr {
                Instr::Update { op, dst, src, e } => {
                    let Some(v) = vals.remove(src) else {
                        return Err(order(p));
                    };
                    vals.insert(*dst, v);
                    if top {
                        info.top_steps[v].push(step_of(*op, e));
                    } else {
                        info.other_writes[v] = true;
                    }
                }
                Instr::Swap { dst, src } => {
                    let (Some(a), Some(b)) = (vals.remove(&src.0), vals.remove(&src.1)) else {
                        return Err(order(p));
                    };
                    vals.insert(dst.0, a);
                    vals.insert(dst.1, b);
                    info.other_writes[a] = true;
                    info.other_writes[b] = true;
                }
                Instr::Mem { dst, src, .. } | Instr::Flag { dst, src, .. } => {
                    let Some(v) = vals.remove(src) else {
                        return Err(order(p));
                    };
                    vals.insert(*dst, v);
                    info.other_writes[v] = true;
                }
                Instr::Call { args, results, .. } => {
                    in_order(p, args, vals)?;
                    define(results, vals);
                }
            },
            Item::If(x) => {
                in_order(p, x.out, vals)?;
                for arm in &x.arms {
                    define(arm.head, vals);
                    scan_items(p, &arm.items, vals, false, info)?;
                    in_order(p, arm.tail, vals)?;
                }
                define(x.join, vals);
            }
            Item::Loop(lp) => {
                in_order(p, lp.enter, vals)?;
                define(lp.head, vals);
                scan_items(p, &lp.body, vals, false, info)?;
                in_order(p, lp.exit, vals)?;
                define(lp.ret.head, vals);
                scan_items(p, &lp.ret.items, vals, false, info)?;
                in_order(p, lp.ret.tail, vals)?;
                define(lp.after, vals);
            }
        }
    }
    Ok(())
}

/// Does `info` show exactly one top-level constant step on `v` and no other
/// direct write?
fn single_step(info: &BodyInfo, v: usize) -> Option<StepOp> {
    if info.other_writes[v] || info.top_steps[v].len() != 1 {
        return None;
    }
    info.top_steps[v][0]
}

/// Classify `lp` structurally as a counted loop (fail-closed with
/// [`MapError::Control`]).
pub(super) fn classify(p: &Proc, lp: &Loop, vars: usize) -> Result<Form, MapError> {
    let entry = on_link(p, lp.entry, lp.head)?;
    let until = on_link(p, lp.until, lp.exit)?;
    let Some((entry_var, entry_lo)) = eq_const(&entry) else {
        return Err(control(p));
    };
    let Some((exit_var, exit_hi)) = eq_const(&until) else {
        return Err(control(p));
    };
    let ret = scan_ret(p, &lp.ret)?;
    let mut info = BodyInfo {
        top_steps: vec![Vec::new(); vars],
        other_writes: vec![false; vars],
    };
    let mut vals = Vals::new();
    define(lp.head, &mut vals);
    scan_items(p, &lp.body, &mut vals, true, &mut info)?;
    in_order(p, lp.exit, &mut vals)?;
    match ret {
        RetKind::Step(rvar, op) => {
            if entry_var != exit_var
                || rvar != entry_var
                || !info.top_steps[entry_var].is_empty()
                || info.other_writes[entry_var]
            {
                return Err(control(p));
            }
            let trips = trips_return(entry_lo, exit_hi, op).ok_or_else(|| control(p))?;
            Ok(Form::Return {
                idx: entry_var,
                lo: entry_lo,
                hi: exit_hi,
                trips,
            })
        }
        RetKind::Empty => {
            let exit_op = single_step(&info, exit_var).ok_or_else(|| control(p))?;
            let entry_op = single_step(&info, entry_var).ok_or_else(|| control(p))?;
            if entry_var == exit_var && trips_body(entry_lo, exit_hi, exit_op).is_none() {
                return Err(control(p));
            }
            Ok(Form::Body {
                entry_var,
                entry_lo,
                entry_op,
                exit_var,
                exit_hi,
                exit_op,
            })
        }
        RetKind::Other => Err(control(p)),
    }
}

/// Validate that every loop in `items` (recursively) is a structurally valid
/// counted loop before runtime-value assertions are checked.
pub(super) fn check_control(p: &Proc, items: &[Item], vars: usize) -> Result<(), MapError> {
    for item in items {
        match item {
            Item::If(x) => {
                check_control(p, &x.arms[0].items, vars)?;
                check_control(p, &x.arms[1].items, vars)?;
            }
            Item::Loop(lp) => {
                classify(p, lp, vars)?;
                check_control(p, &lp.body, vars)?;
                check_control(p, &lp.ret.items, vars)?;
            }
            Item::Instr(_) | Item::Link { .. } => {}
        }
    }
    Ok(())
}

/// Resolved bounds and post-loop constant values for one loop activation.
pub(super) struct Plan {
    pub(super) trips: u32,
    pub(super) entry_var: usize,
    pub(super) exit_var: usize,
    pub(super) post: Vec<(usize, u32)>,
    pub(super) has_ret: bool,
}

/// Prove entry assertions and resolve trip count + post-loop constants.
fn resolve(p: &Proc, form: Form, state: &mut State, steps: &[Step]) -> Result<Plan, MapError> {
    match form {
        Form::Return { idx, lo, hi, trips } => {
            if !state.prove_const(idx, lo, steps) {
                return Err(assert(p));
            }
            Ok(Plan {
                trips,
                entry_var: idx,
                exit_var: idx,
                post: vec![(idx, hi)],
                has_ret: true,
            })
        }
        Form::Body {
            entry_var,
            entry_lo,
            entry_op,
            exit_var,
            exit_hi,
            exit_op,
        } => {
            if !state.prove_const(entry_var, entry_lo, steps) {
                return Err(assert(p));
            }
            let exit_lo = if exit_var == entry_var {
                entry_lo
            } else {
                state.prove_zero(exit_var, steps);
                state.known[exit_var].ok_or_else(|| assert(p))?
            };
            let trips = trips_body(exit_lo, exit_hi, exit_op).ok_or_else(|| control(p))?;
            let entry_end = advance(entry_lo, entry_op, trips).ok_or_else(|| control(p))?;
            let post = if entry_var == exit_var {
                vec![(exit_var, exit_hi)]
            } else {
                vec![(exit_var, exit_hi), (entry_var, entry_end)]
            };
            Ok(Plan {
                trips,
                entry_var,
                exit_var,
                post,
                has_ret: false,
            })
        }
    }
}

impl Walk<'_> {
    /// Select the counted fixed-bound loop `lp` of `p` in `ctx`.
    pub(super) fn loop_item(&mut self, p: &Proc, lp: &Loop, ctx: &mut Ctx) -> Result<(), MapError> {
        let vars = self.m.vars.len();
        let total = self.total();
        let form = classify(p, lp, vars)?;
        in_order(p, lp.enter, &mut ctx.vals)?;
        let plan = resolve(p, form, &mut ctx.state, &ctx.steps)?;
        if mem::loop_needs_unroll(self.m, p, lp, &plan, self.msize)? {
            return mem::unroll_loop(self, p, lp, &plan, ctx);
        }
        let mut body = self.loop_body(p, lp, ctx, &plan)?;
        if plan.has_ret && body.writes.all[plan.entry_var] {
            return Err(control(p));
        }
        if !plan.has_ret && (body.writes.calls[plan.entry_var] || body.writes.calls[plan.exit_var])
        {
            return Err(control(p));
        }
        let mut ret_steps = Vec::new();
        if plan.has_ret && plan.trips > 1 {
            let mut rctx = Ctx::fresh(
                ctx.guard,
                self.code(),
                State::from_known(vec![None; total], self.msize > 0),
                total,
            );
            define(lp.ret.head, &mut rctx.vals);
            self.items(p, &lp.ret.items, &mut rctx)?;
            in_order(p, lp.ret.tail, &mut rctx.vals)?;
            let mut iter = body.code.clone();
            iter.append(&rctx.code, Dir::Forward)?;
            ctx.code.append_repeat(&iter, plan.trips - 1)?;
            ctx.code.append(&body.code, Dir::Forward)?;
            ctx.writes.merge(&rctx.writes);
            ret_steps = rctx.steps;
        } else if plan.has_ret {
            ctx.code.append(&body.code, Dir::Forward)?;
        } else {
            ctx.code.append_repeat(&body.code, plan.trips)?;
        }
        ctx.writes.merge(&body.writes);
        ctx.steps.push(Step::Loop {
            n: plan.trips,
            body: body.steps,
            ret: ret_steps,
        });
        for (v, end) in plan.post {
            body.state.known[v] = Some(end);
        }
        ctx.state.set_known(body.state.known, ctx.steps.len());
        define(lp.after, &mut ctx.vals);
        Ok(())
    }

    /// Select `lp.body` once (`trips == 1`) or to a constant-invariant fixed
    /// point (`trips > 1`, restoring `regs` and `memo` on each narrowing pass).
    fn loop_body(
        &mut self,
        p: &Proc,
        lp: &Loop,
        ctx: &mut Ctx,
        plan: &Plan,
    ) -> Result<Ctx, MapError> {
        let total = self.total();
        if plan.trips == 1 {
            let mut bctx = Ctx::fresh(
                ctx.guard,
                self.code(),
                State::from_known(ctx.state.known.clone(), self.msize > 0),
                total,
            );
            bctx.vals = std::mem::take(&mut ctx.vals);
            define(lp.head, &mut bctx.vals);
            self.items(p, &lp.body, &mut bctx)?;
            in_order(p, lp.exit, &mut bctx.vals)?;
            ctx.vals = std::mem::take(&mut bctx.vals);
            return Ok(bctx);
        }
        let mut inv = ctx.state.known.clone();
        inv[plan.entry_var] = None;
        inv[plan.exit_var] = None;
        let saved_regs = self.sites.regs.clone();
        let saved_memo = self.memo.clone();
        let saved_vals = ctx.vals.clone();
        loop {
            let mut bctx = Ctx::fresh(
                ctx.guard,
                self.code(),
                State::from_known(inv.clone(), self.msize > 0),
                total,
            );
            bctx.vals = saved_vals.clone();
            define(lp.head, &mut bctx.vals);
            self.items(p, &lp.body, &mut bctx)?;
            in_order(p, lp.exit, &mut bctx.vals)?;
            let mut changed = false;
            for v in 0..total {
                if inv[v] == Some(0) {
                    bctx.state.prove_zero(v, &bctx.steps);
                }
                if inv[v].is_some() && bctx.state.known[v] != inv[v] {
                    inv[v] = None;
                    changed = true;
                }
            }
            if !changed {
                ctx.vals = std::mem::take(&mut bctx.vals);
                return Ok(bctx);
            }
            self.sites.regs = saved_regs.clone();
            self.memo = saved_memo.clone();
        }
    }
}
