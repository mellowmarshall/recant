//! Structural recognition and overflow-free trip-count classification for
//! counted fixed-bound reversible loops (slice 7).

use super::error::MapError;
use super::region::{Arm, Item, Loop};
use super::state::eq_const;
use super::walk::{Vals, control, define, in_order, on_link, order};
use recant_mir::ir::{Expr, Instr, Proc, UpdateOp};

/// The most iterations one counted loop may run (matches the lifter's
/// `trips::MAX_PASSES`).
const MAX_TRIPS: u32 = 1 << 16;

/// Whether a counter steps upward (`+=`) or downward (`-=`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StepDir {
    Add,
    Sub,
}

/// One constant counter step (`step != 0`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct StepOp {
    dir: StepDir,
    step: u32,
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

fn steps_between(lo: u32, hi: u32, op: StepOp) -> Option<u32> {
    if op.step == 0 {
        return None;
    }
    let diff = match op.dir {
        StepDir::Add => hi.checked_sub(lo)?,
        StepDir::Sub => lo.checked_sub(hi)?,
    };
    diff.is_multiple_of(op.step).then_some(diff / op.step)
}

/// Trip count for a return-stepped loop (`lo` to `hi` inclusive, no wraparound).
fn trips_return(lo: u32, hi: u32, op: StepOp) -> Option<u32> {
    let trips = steps_between(lo, hi, op)?.checked_add(1)?;
    (trips <= MAX_TRIPS).then_some(trips)
}

/// Trip count for a body-stepped loop (`lo` to `hi`, step runs before exit test,
/// `trips >= 1`, no wraparound).
pub(super) fn trips_body(lo: u32, hi: u32, op: StepOp) -> Option<u32> {
    let trips = steps_between(lo, hi, op)?;
    (1..=MAX_TRIPS).contains(&trips).then_some(trips)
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
                let v = vals.remove(src).ok_or_else(|| order(p))?;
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
                    let v = vals.remove(src).ok_or_else(|| order(p))?;
                    vals.insert(*dst, v);
                    if top {
                        info.top_steps[v].push(step_of(*op, e));
                    } else {
                        info.other_writes[v] = true;
                    }
                }
                Instr::Swap { dst, src } => {
                    let a = vals.remove(&src.0).ok_or_else(|| order(p))?;
                    let b = vals.remove(&src.1).ok_or_else(|| order(p))?;
                    vals.insert(dst.0, a);
                    vals.insert(dst.1, b);
                    info.other_writes[a] = true;
                    info.other_writes[b] = true;
                }
                Instr::Mem { dst, src, .. } | Instr::Flag { dst, src, .. } => {
                    let v = vals.remove(src).ok_or_else(|| order(p))?;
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
