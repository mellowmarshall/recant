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
        let footprint = layout.arg_footprint(&source);
        let mut reads = Vec::new();
        index_reads(&indexed.index, &mut reads);
        if footprint.iter().any(|key| globals.contains(key)) {
            errors.push(Diagnostic::new(
                Code::BorrowConflict,
                arg.name.span,
                "indexed record argument aliases an array accessed by the callee (L2)",
            ));
        }
        if reads.iter().any(|key| writes.contains(*key)) {
            errors.push(Diagnostic::new(
                Code::BorrowConflict,
                arg.name.span,
                "callee writes a variable used by the record index (L2)",
            ));
        }
        for (j, other) in args.iter().enumerate() {
            if i == j {
                continue;
            }
            let other = other.indexed.as_ref().map_or(other, |x| &x.array);
            let other_footprint = layout.arg_footprint(other);
            if other_footprint.iter().any(|key| footprint.contains(key)) {
                errors.push(Diagnostic::new(
                    Code::BorrowConflict,
                    arg.name.span,
                    "indexed record argument aliases another argument from the same array (L2)",
                ));
            }
            if !callee.params[j].borrow.shared()
                && other_footprint
                    .iter()
                    .any(|key| reads.contains(&key.as_str()))
            {
                errors.push(Diagnostic::new(Code::BorrowConflict, arg.name.span, "record index is shared-borrowed across the call and conflicts with an exclusive argument (L2)"));
            }
        }
    }
}

fn index_reads<'a>(expr: &'a Expr, out: &mut Vec<&'a str>) {
    match &expr.kind {
        ExprKind::Var(n) => out.push(&n.text),
        ExprKind::Bin(_, a, b) => {
            index_reads(a, out);
            index_reads(b, out);
        }
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => index_reads(a, out),
        ExprKind::Lit(_) => {}
    }
}
