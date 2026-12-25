//! Static verification of omitted `fi` exit assertions on `if` statements
//! (`if c then t [else f] fi`, issue #1053).
//!
//! When an `if` omits its trailing exit assertion `d`, the front end reuses
//! the entry condition `c` (`fi c`) with zero extra ancillae, provided no
//! variable or struct field read by `c` is modified directly or transitively
//! by either branch. If a branch modifies a variable read by `c`, this pass
//! reports [`Code::IfConditionWrite`] (`R-WF-026`, Law L1).

mod check;
mod graph;
mod writes;

use crate::params::{RawProc, RawStmt};
use crate::structs::StructLayout;
use recant_ast::ast::{Expr, Name};
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) use writes::WriteTable;

pub(crate) fn resolve_withs(
    procs: &mut [RawProc],
    from: usize,
    structs: &StructLayout,
    slots: &mut Vec<Name>,
    anchor: Option<&dyn Fn(usize) -> Span>,
    report: &mut dyn FnMut(usize, Diagnostic),
) -> Option<WriteTable> {
    if !procs
        .iter()
        .skip(from)
        .any(|p| crate::branch_tokens::has_pending(&p.body))
    {
        return None;
    }
    let needs_writes = procs
        .iter()
        .skip(from)
        .any(|p| has_pending_setup_omitted_fi(&p.body, false));
    let mut table = needs_writes.then(|| WriteTable::build(procs, structs));
    let mut invalidated = !needs_writes;
    let slots_before_all = slots.len();
    for (i, proc) in procs.iter_mut().enumerate().skip(from) {
        if !crate::branch_tokens::has_pending(&proc.body) {
            continue;
        }
        if !invalidated
            && let Some(t) = table.as_ref()
            && !pending_lets_covered(&proc.body, i, t)
        {
            invalidated = true;
        }
        let before = slots.len();
        let mut proc_reported = false;
        let mut mutates = |c: &Expr, t: &[RawStmt], f: &[RawStmt], _span| {
            table
                .as_mut()
                .expect("write table built when with setup has omitted fi")
                .condition_mutated(c, t, f, i, structs)
        };
        crate::branch_tokens::resolve(proc, slots, &mut mutates, &mut |d| {
            proc_reported = true;
            report(i, d);
        });
        if proc_reported {
            invalidated = true;
        }
        if let Some(span_of) = anchor {
            let root = span_of(i);
            for slot in &mut slots[before..] {
                slot.span = root;
            }
        }
    }
    if slots.len() != slots_before_all || invalidated {
        None
    } else {
        table
    }
}

pub(crate) fn check_from(
    procs: &[RawProc],
    check_from: usize,
    structs: &StructLayout,
    mut cached: Option<WriteTable>,
    errors: &mut Vec<Diagnostic>,
) {
    for (i, p) in procs.iter().enumerate().skip(check_from) {
        if !has_checked_if(&p.body) {
            continue;
        }
        let table = cached.get_or_insert_with(|| WriteTable::build(procs, structs));
        table.check_proc_body(&p.body, i, structs, errors);
    }
}

pub(crate) fn check_imported(
    procs: &[RawProc],
    structs: &StructLayout,
    mut cached: Option<WriteTable>,
) -> Vec<(usize, Diagnostic)> {
    let mut out = Vec::new();
    for (i, p) in procs.iter().enumerate() {
        if !has_checked_if(&p.body) {
            continue;
        }
        let table = cached.get_or_insert_with(|| WriteTable::build(procs, structs));
        let mut proc_errs = Vec::new();
        table.check_proc_body(&p.body, i, structs, &mut proc_errs);
        for d in proc_errs {
            out.push((i, d));
        }
    }
    out
}

fn has_pending_setup_omitted_fi(body: &[RawStmt], in_setup: bool) -> bool {
    body.iter().any(|s| match s {
        RawStmt::PendingWith(w) => {
            has_pending_setup_omitted_fi(&w.block.setup, true)
                || has_pending_setup_omitted_fi(&w.block.body, in_setup)
        }
        RawStmt::If { t, f, d, .. } => {
            (in_setup && d.is_none())
                || has_pending_setup_omitted_fi(t, in_setup)
                || has_pending_setup_omitted_fi(f, in_setup)
        }
        RawStmt::Loop { b, r, counted, .. } => {
            has_pending_setup_omitted_fi(b, in_setup && counted.is_some())
                || has_pending_setup_omitted_fi(r, false)
        }
        RawStmt::Core(_) | RawStmt::Call { .. } | RawStmt::ArrayAccess { .. } => false,
    })
}

fn has_checked_if(body: &[RawStmt]) -> bool {
    for s in body {
        match s {
            RawStmt::If { for_bounds, d, .. } if *for_bounds || d.is_none() => return true,
            RawStmt::If { t, f, .. } => {
                if has_checked_if(t) || has_checked_if(f) {
                    return true;
                }
            }
            RawStmt::Loop { b, r, .. } => {
                if has_checked_if(b) || has_checked_if(r) {
                    return true;
                }
            }
            RawStmt::Core(_) | RawStmt::Call { .. } | RawStmt::ArrayAccess { .. } => {}
            RawStmt::PendingWith(_) => unreachable!("with already resolved"),
        }
    }
    false
}

fn pending_lets_covered(body: &[RawStmt], proc_idx: usize, table: &WriteTable) -> bool {
    body.iter().all(|s| match s {
        RawStmt::PendingWith(w) => {
            w.lets
                .iter()
                .all(|x| table.proc_writes_global(proc_idx, &x.text))
                && pending_lets_covered(&w.block.setup, proc_idx, table)
                && pending_lets_covered(&w.block.body, proc_idx, table)
        }
        RawStmt::If { t, f, .. } => {
            pending_lets_covered(t, proc_idx, table) && pending_lets_covered(f, proc_idx, table)
        }
        RawStmt::Loop { b, r, .. } => {
            pending_lets_covered(b, proc_idx, table) && pending_lets_covered(r, proc_idx, table)
        }
        RawStmt::Core(_) | RawStmt::Call { .. } | RawStmt::ArrayAccess { .. } => true,
    })
}
