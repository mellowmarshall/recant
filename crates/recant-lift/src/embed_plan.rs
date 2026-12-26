//! The lifter's attempts at one function (`crate::embed`): the plan of
//! the loops it unrolls, the outermost first, the store loops `keep` kept
//! as loops (`crate::store_loop`), then the walks, each loop that is not
//! in place unrolled in turn.

use super::{Lifted, MAX_UNROLLED, MAX_UNROLLED_WIDE, OUT, RULES, Stats, invert};
use crate::bound;
use crate::cfg::Cfg;
use crate::consume::Contract;
use crate::error::Error;
use crate::llvm::Function;
use crate::position::Positions;
use crate::pure::fresh_update_op;
use crate::unroll::{self, Unrolled};
use crate::walk::{RetVal, Role, Walk, ident, update};
use recant_ast::ast::{Name, Procedure, Program, Stmt, StmtKind};
use recant_ast::check::MAIN;
use recant_ast::span::Span;
use recant_mir::lower::lower;
use recant_mir::wf;
use std::collections::BTreeSet;

/// An attempt's failure: the error, and whether it is the size limit.
pub(super) type Failed = (Error, bool);

/// Lift `f`, unrolling every loop of more than one block but the store
/// loops at `keep`.
pub(super) fn attempt(
    f: &Function,
    keep: &BTreeSet<String>,
    (pos, callees): (&Positions, &[crate::scall::Callee]),
    most: Contract,
    guarded: bool,
    ranges: &crate::bound_facts::Ranges,
    counted: &[Unrolled],
) -> Result<Lifted, Failed> {
    let other = |e: Error| (e, false);
    let large = |e: Error| (e, true);
    let mut plan = counted.to_vec();
    let mut g = f.clone();
    for u in counted {
        let lp = unroll::find(&g, &u.block).map_err(other)?;
        g = unroll::unroll(&g, &lp, u.times).map_err(other)?;
        sized(&g, &f.name).map_err(large)?;
    }
    while let Some(lp) = unroll::outermost(&g, keep).map_err(other)? {
        let block = g.blocks[lp.header].label.clone();
        let (times, steps) = bound::bound(&g, &lp, ranges).ok_or_else(|| {
            other(Error::Unstructured {
                func: f.name.clone(),
                msg: format!(
                    "a loop of more than one block (`%{}` jumps back to `%{block}`) with no trip-count bound the lifter can state ({RULES})",
                    unroll::latch_label(&g, &lp)
                ),
            })
        })?;
        g = unroll::unroll(&g, &lp, times).map_err(other)?;
        sized(&g, &f.name).map_err(large)?;
        plan.push(Unrolled {
            block,
            times,
            steps,
        });
    }
    let mut applied = plan.len();
    loop {
        for u in &plan[applied..] {
            let lp = unroll::find(&g, &u.block).map_err(other)?;
            g = unroll::unroll(&g, &lp, u.times).map_err(other)?;
        }
        applied = plan.len();
        // the instructions of each attempt, unrolled, charged once
        // (recant-meter, scripts/ship/tiers.md); an attempt past the size
        // limit lifts nothing
        let insts = sized(&g, &f.name).map_err(large)?;
        recant_meter::charge(recant_meter::Unit::Lift, insts as u64);
        let walk = |preserve: bool, down: Option<(String, String)>| {
            build(
                (pos, callees),
                &g,
                plan.clone(),
                most,
                (preserve, down, guarded, !counted.is_empty()),
                keep,
                ranges,
            )
        };
        let (e, at) = match walk(false, None) {
            // (erased here when the first walk changed no input:
            // `crc32::checksum`'s slice loop then counts down)
            Ok((l, false)) => return Ok(countdown(l, insts, |d| walk(false, Some(d)))),
            // the walk again with the inputs kept (`crate::erase`), charged
            // once more; any failure keeps the first walk's `inv(C)`
            Ok((l, true)) => {
                recant_meter::charge(recant_meter::Unit::Lift, insts as u64);
                return Ok(match walk(true, None) {
                    Ok((kept, _)) if kept.erased => countdown(kept, insts, |d| walk(true, Some(d))),
                    _ => l,
                });
            }
            Err(failed) => failed,
        };
        let (Error::NotInPlace { func, line, msg }, Some(b)) = (&e, at) else {
            return Err(other(e));
        };
        // the loop that failed, and every other copy of its LLVM block
        // that is a loop not yet unrolled: the copies are one loop renamed,
        // so each would fail in place alike
        let base = unroll::original(&g.blocks[b].label).to_string();
        let mut found = false;
        for lp in unroll::loops(&g).map_err(other)? {
            let block = g.blocks[lp.header].label.clone();
            if unroll::original(&block) != base || plan.iter().any(|u| u.block == block) {
                continue;
            }
            let Some((times, steps)) = bound::bound(&g, &lp, ranges) else {
                return Err(other(Error::NotInPlace {
                    func: func.clone(),
                    line: *line,
                    msg: format!(
                        "{msg}, and it has no trip-count bound the lifter can state ({RULES})"
                    ),
                }));
            };
            found = true;
            plan.push(Unrolled {
                block,
                times,
                steps,
            });
        }
        if !found {
            return Err(other(Error::NotInPlace {
                func: func.clone(),
                line: *line,
                msg: format!(
                    "{msg}, and it has no trip-count bound the lifter can state ({RULES})"
                ),
            }));
        }
    }
}

/// `l` in the countdown form (#787, `crate::inplace`) when it is an erased
/// slice loop: the walk again by `walk` with the loop's counter phi and
/// length, charged once more; any failure keeps `l`.
fn countdown<E>(
    l: Lifted,
    insts: usize,
    walk: impl FnOnce((String, String)) -> Result<(Lifted, bool), E>,
) -> Lifted {
    let form = l.trips.first().and_then(|t| t.passes.as_ref().ok());
    let Some(crate::trips::Form::SliceLen { phi, len, .. }) = form.map(|c| &c.form) else {
        return l;
    };
    if !l.erased {
        return l;
    }
    recant_meter::charge(recant_meter::Unit::Lift, insts as u64);
    match walk((phi.clone(), len.clone())) {
        Ok((down, _)) if down.erased => down,
        _ => l,
    }
}

/// The instructions of the unrolled function `g` (phis and terminators
/// counted), or its refusal past [`MAX_UNROLLED`] ([`MAX_UNROLLED_WIDE`]
/// for a four-word reading).
fn sized(g: &Function, func: &str) -> Result<usize, Error> {
    let insts: usize = g
        .blocks
        .iter()
        .map(|b| b.phis.len() + b.insts.len() + 1)
        .sum();
    let most = if g.wide {
        MAX_UNROLLED_WIDE
    } else {
        MAX_UNROLLED
    };
    if insts > most {
        return Err(Error::Unstructured {
            func: func.to_string(),
            msg: format!(
                "the unrolled function has {insts} instructions, more than the lifter's limit of {most}"
            ),
        });
    }
    Ok(insts)
}

fn build(
    (pos, callees): (&Positions, &[crate::scall::Callee]),
    f: &Function,
    unrolled: Vec<Unrolled>,
    most: Contract,
    (preserve, down, guarded, checked_stores): (bool, Option<(String, String)>, bool, bool),
    keep: &BTreeSet<String>,
    ranges: &crate::bound_facts::Ranges,
) -> Result<(Lifted, bool), (Error, Option<usize>)> {
    let (store_loops, back) = crate::store_loop::kept(f, keep).map_err(|e| (e, None))?;
    let cfg = Cfg::looped(f, &back).map_err(|e| (e, None))?;
    let inputs: Vec<String> = f
        .params
        .iter()
        .enumerate()
        .map(|(i, (p, _))| format!("in{i}_{}", ident(p)))
        .collect();
    let mut w = Walk::new(f, cfg, &inputs, guarded);
    w.copies = crate::scall_module::copies(callees);
    w.at = pos;
    w.checked_stores = checked_stores;
    w.preserve_inputs = preserve;
    w.down = down;
    w.store_loops = store_loops;
    w.iterations = unrolled
        .iter()
        .flat_map(|u| {
            (0..u.times).map(move |j| (unroll::copy_label(&u.block, j), (u.block.clone(), j)))
        })
        .collect();
    let mut compute = match &f.memory {
        Some(m) => crate::store::fill(m, &inputs[inputs.len() - m.words.len()..]),
        None => Vec::new(),
    };
    for s in &compute {
        if let StmtKind::Mem { x, .. } = &s.kind {
            w.path.lost(&x.text);
        }
    }
    compute.extend(w.history_fill());
    compute.extend(w.region(0, None).map_err(|e| (e, w.retry.get()))?);
    crate::slice::check_bounds(f).map_err(|e| (e, None))?;
    let ret = w
        .ret
        .take()
        .ok_or_else(|| (Error::Internal("no return".to_string()), None))?;
    let written = f
        .memory
        .as_ref()
        .filter(|m| m.arrays.iter().any(|a| a.shadow.is_some()));
    let consume = match (most, written) {
        (Contract::Consume, None) if callees.is_empty() => {
            crate::consume::outputs(&w, &inputs, &ret)
        }
        _ => None,
    };
    let results = f.rets.len();
    let outs: Vec<String> = match (&consume, results) {
        (Some(_), _) => Vec::new(),
        (None, 1) => vec![OUT.to_string()],
        (None, k) => (0..k).map(|j| format!("{OUT}{j}")).collect(),
    };
    let mut copies = Vec::new();
    if consume.is_none() {
        let n = written.map_or(ret.len(), |m| crate::store::returned(m, ret.len()));
        let mut ret = ret.into_iter();
        for (j, o) in outs.iter().enumerate() {
            let copy =
                written.and_then(|m| j.checked_sub(n).and_then(|j| crate::store::copy(m, j, o)));
            let s = match copy {
                Some(s) => s,
                None => match ret.next().ok_or_else(|| {
                    (
                        Error::Internal("fewer return operands than results".into()),
                        None,
                    )
                })? {
                    RetVal::Expr(expr) => {
                        let op = fresh_update_op(&expr);
                        update(op, o, expr)
                    }
                    RetVal::Load { base, len, idx } => crate::rules::load(o, (base, len), idx),
                },
            };
            copies.push(w.at.place(s, w.ret_line));
        }
    }
    let consuming = consume.is_some();
    let (contract, outputs) = match consume {
        Some(map) => (Contract::Consume, map),
        None => (
            Contract::Copy,
            (0..outs.len()).map(|j| inputs.len() + j).collect(),
        ),
    };
    let name_of = |t: &str| Name {
        text: t.to_string(),
        span: Span::default(),
    };
    let store: Vec<&str> = inputs
        .iter()
        .chain(&outs)
        .map(String::as_str)
        .chain(w.ancillas.iter().map(|(v, _)| v.as_str()))
        .collect();
    let (their, mut procs) = crate::scall_module::procs(callees);
    let all: Vec<&str> = store
        .iter()
        .copied()
        .chain(their.iter().map(String::as_str))
        .collect();
    let headers: Vec<_> = w.tops.iter().map(|t| t.header(&all)).collect();
    let trips = crate::trips::state(f, &headers, ranges);
    let whole = crate::trips::whole(f, &trips);
    let one = crate::erase::eligible(f, w.tops.len(), &trips)
        .filter(|_| unrolled.is_empty() && callees.is_empty());
    let erase = match (consuming, one) {
        (false, Some(trip)) => crate::erase::build(&crate::erase::Input {
            params: f.params.iter().map(|(p, _)| p.clone()).collect(),
            inputs: &inputs,
            outs: &outs,
            ancillas: &w.ancillas,
            compute: &compute,
            copies: &copies,
            trip,
        }),
        _ => None,
    };
    if preserve && erase.is_none() {
        return Err((Error::Internal("no closed-form erase".into()), None));
    }
    let again = !preserve
        && erase.is_none()
        && one.is_some()
        && !consuming
        && crate::erase::writes_input(&compute, &inputs);
    let erased = erase.is_some();
    let uncompute = match (erase, consuming) {
        (Some(e), _) => e,
        (None, false) => invert(&compute).map_err(|e| (Error::Internal(e), None))?,
        (None, true) => Vec::new(),
    };
    let mut body = compute.clone();
    body.extend(copies);
    body.extend(uncompute.iter().cloned());
    let vars: Vec<Name> = all.iter().copied().map(name_of).collect();
    procs.push(Procedure {
        name: Name {
            text: MAIN.to_string(),
            span: pos.line(f.line),
        },
        body,
        span: Span::default(),
    });
    let program = Program {
        vars,
        procs,
        span: Span::default(),
    };
    let module = lower(&program).map_err(|d| (Error::Internal(format!("{d:?}")), None))?;
    if let Err(e) = wf::check(&module) {
        return Err((Error::Internal(format!("{e:?}")), None));
    }
    let count = |r: Role| w.ancillas.iter().filter(|(_, x)| *x == r).count();
    let stats = Stats {
        llvm_instructions: f.instructions,
        ancillas: w.ancillas.len(),
        carried: count(Role::Carried),
        counters: count(Role::Counter),
        compute: updates(&compute),
        uncompute: updates(&uncompute),
        rmir_instructions: module.main.blocks.iter().map(|b| b.body.len()).sum(),
    };
    let mut l = Lifted {
        program,
        module,
        inputs: f.params.iter().map(|(_, w)| (*w).min(32)).collect(),
        outputs,
        out_widths: f.rets.clone(),
        contract,
        erased,
        roles: w.ancillas.iter().map(|(_, r)| *r).collect(),
        headers,
        unrolled,
        trips,
        whole,
        rules: w.rules.clone(),
        values: w
            .var_of
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        panics: f.panics.clone(),
        guarded_panics: guarded,
        slices: f.slices.clone(),
        stats,
        memory: None,
        callees: callees.to_vec(),
    };
    if let Some(m) = f.memory.clone() {
        l.memory = Some(crate::wrap::wrap(&l, m).map_err(|e| (Error::Internal(e), None))?);
    }
    Ok((l, again))
}

fn updates(body: &[Stmt]) -> usize {
    body.iter()
        .map(|s| match &s.kind {
            StmtKind::Update { .. } => 1,
            StmtKind::If { t, f, .. } => updates(t) + updates(f),
            StmtKind::Loop { b, r, .. } => updates(b) + updates(r),
            _ => 0,
        })
        .sum()
}
