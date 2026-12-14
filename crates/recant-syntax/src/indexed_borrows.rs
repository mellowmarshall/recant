use crate::arrays::Param;
use crate::borrow;
use crate::params::{Arg, RawProc};
use crate::structs::StructLayout;
use recant_ast::ast::{Expr, ExprKind};
use recant_ast::diag::{Code, Diagnostic};
use std::collections::HashSet;

#[allow(clippy::too_many_arguments)]
pub(crate) fn check(
    args: &[Arg],
    callee: &RawProc,
    caller: &[Param],
    globals: &HashSet<String>,
    writes: &HashSet<String>,
    layout: &StructLayout,
    errors: &mut Vec<Diagnostic>,
) {
    for (i, arg) in args.iter().enumerate() {
        let Some(indexed) = &arg.indexed else {
            continue;
        };
        let mut source = indexed.array.clone();
        source.borrow = arg.borrow;
        borrow::check_mode(
            &source,
            &callee.params[i],
            caller,
            &callee.name.text,
            layout,
            errors,
        );
        if i > 0
            && args[i - 1].indexed.as_ref().is_some_and(|prev| {
                prev.group == indexed.group
                    && callee.params[i - 1].borrow == callee.params[i].borrow
            })
        {
            continue;
        }
        let footprint = layout.arg_footprint(&source);
        let i_shared = arg.borrow.shared() && callee.params[i].borrow.shared();
        let reads = all_index_reads(indexed);
        if footprint.iter().any(|key| globals.contains(key)) {
            errors.push(Diagnostic::new(
                Code::BorrowConflict,
                arg.name.span,
                "indexed argument aliases an array accessed by the callee (L2)",
            ));
        }
        if reads.iter().any(|key| writes.contains(key)) {
            errors.push(Diagnostic::new(
                Code::BorrowConflict,
                arg.name.span,
                "callee writes a variable used by the array index (L2)",
            ));
        }
        if !i_shared && footprint.iter().any(|key| reads.contains(key)) {
            errors.push(Diagnostic::new(
                Code::BorrowConflict,
                arg.name.span,
                "indexed argument mutates an array read by its own index (L2)",
            ));
        }
        let mut alias_conflict = false;
        let mut index_conflict = false;
        for (j, other) in args.iter().enumerate() {
            if i == j
                || other
                    .indexed
                    .as_ref()
                    .is_some_and(|other_idx| other_idx.group == indexed.group)
            {
                continue;
            }
            let other_target = other.indexed.as_ref().map_or(other, |x| &x.array);
            let other_footprint = layout.arg_footprint(other_target);
            let j_shared = other.indexed.as_ref().is_none_or(|_| other.borrow.shared())
                && callee.params[j].borrow.shared();
            let disjoint = other.indexed.as_ref().is_some_and(|other_idx| {
                crate::indexed_disjoint::disjoint(&indexed.index, &other_idx.index)
            });
            if !alias_conflict
                && !(i_shared && j_shared)
                && !disjoint
                && other_footprint.iter().any(|key| footprint.contains(key))
            {
                alias_conflict = true;
                errors.push(Diagnostic::new(
                    Code::BorrowConflict,
                    arg.name.span,
                    "indexed argument aliases another argument from the same array (L2)",
                ));
            }
            if !index_conflict && !j_shared && other_footprint.iter().any(|key| reads.contains(key))
            {
                index_conflict = true;
                errors.push(Diagnostic::new(
                    Code::BorrowConflict,
                    arg.name.span,
                    "array index is shared-borrowed across the call and conflicts with an exclusive argument (L2)",
                ));
            }
        }
    }
}

fn all_index_reads(indexed: &crate::indexed_calls::IndexedBorrow) -> Vec<String> {
    let mut out = indexed.index_reads.clone();
    index_reads(&indexed.index, &mut out);
    out
}

fn index_reads(expr: &Expr, out: &mut Vec<String>) {
    match &expr.kind {
        ExprKind::Var(n) => {
            if !out.contains(&n.text) {
                out.push(n.text.clone());
            }
        }
        ExprKind::Bin(_, a, b) => {
            index_reads(a, out);
            index_reads(b, out);
        }
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => index_reads(a, out),
        ExprKind::Wide(_, args) => args.iter().for_each(|a| index_reads(a, out)),
        ExprKind::Lit(_) => {}
    }
}
