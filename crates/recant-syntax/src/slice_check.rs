//! Static rules of slice arguments (spec/lang/README.md, Slices): a slice
//! parameter takes a one-dimensional array or slice of its element type; a
//! fixed-length parameter does not take a slice; two slice arguments of one
//! array do not overlap when their bounds are constants (`R-WF-012`); and
//! the call does not write a word that a bound reads, because the call
//! computes the bounds again after it returns.

use crate::arrays::{Param, ParamKind};
use crate::params::{Arg, RawProc, VarKind};
use crate::structs::StructLayout;
use crate::types::ScalarType;
use recant_ast::ast::{Expr, ExprKind};
use recant_ast::diag::{Code, Diagnostic};
use std::collections::HashSet;

/// Check `arg` against slice parameter `param` of element type `want`.
pub(crate) fn arg_kind(
    param: &Param,
    want: ScalarType,
    arg: &Arg,
    callee: &str,
    errors: &mut Vec<Diagnostic>,
) -> bool {
    let (code, msg) = match &arg.kind {
        VarKind::GlobalArray(0, _) | VarKind::ArrayParam(0, _) => return false,
        VarKind::GlobalArray(..) | VarKind::ArrayParam(..) if arg.dims.len() > 1 => (
            Code::ArraySize,
            format!(
                "argument `{}` has shape {:?}; slice parameter `{}` of `{callee}` takes a one-dimensional array",
                arg.source, arg.dims, param.name.text
            ),
        ),
        VarKind::GlobalArray(_, got) | VarKind::ArrayParam(_, got) | VarKind::SliceParam(got)
            if *got != want =>
        {
            (
                Code::TypeMismatch,
                format!(
                    "argument `{}` has elements of type `{}`, expected `[{}]` for parameter `{}` of `{callee}`",
                    arg.source,
                    got.name(),
                    want.name(),
                    param.name.text
                ),
            )
        }
        VarKind::GlobalArray(..) | VarKind::ArrayParam(..) | VarKind::SliceParam(_) => {
            return true;
        }
        VarKind::Free | VarKind::Invalid => return false,
        _ => (
            Code::ArrayKind,
            format!(
                "argument `{}` is not an array, expected `[{}]` for slice parameter `{}` of `{callee}`",
                arg.source,
                want.name(),
                param.name.text
            ),
        ),
    };
    errors.push(Diagnostic::new(code, arg.name.span, msg));
    false
}

/// Refuse slice `arg` for a parameter that is not a slice, or a slice
/// argument `a[lo..hi]` for one.
pub(crate) fn not_slice(param: &Param, arg: &Arg, callee: &str, errors: &mut Vec<Diagnostic>) {
    let (code, what) = match param.kind {
        ParamKind::Array { .. } => (Code::ArraySize, "a fixed-length array"),
        ParamKind::Struct { .. } => (Code::StructKind, "a struct"),
        _ => (Code::ArrayKind, "a scalar variable"),
    };
    let had = if arg.range.is_some() {
        "a slice argument"
    } else {
        "a slice of run-time length"
    };
    errors.push(Diagnostic::new(
        code,
        arg.name.span,
        format!(
            "argument `{}` is {had}, but parameter `{}` of `{callee}` takes {what}",
            arg.source, param.name.text
        ),
    ));
}

/// Whether slice argument `k` shares its array with an earlier slice
/// argument (they are checked by [`overlaps`], not as one word by L2).
pub(crate) fn repeated(args: &[Arg], k: usize) -> bool {
    let Some(arg) = args.get(k).filter(|a| a.range.is_some()) else {
        return false;
    };
    (args[..k].iter()).any(|a| a.range.is_some() && a.name.text == arg.name.text)
}

/// Whether the ranges of slice arguments `a` and `b` of one array may
/// overlap: `None` when a bound is not a constant (the call checks it when
/// it runs), and never when both parameters are shared (L2).
pub(crate) fn overlap(a: (&Arg, &Param), b: (&Arg, &Param)) -> Option<bool> {
    if a.1.borrow.shared() && b.1.borrow.shared() {
        return Some(false);
    }
    let constant = |arg: &Arg| {
        let [lo, hi] = arg.range.as_deref()?;
        match (&lo.kind, &hi.kind) {
            (ExprKind::Lit(lo), ExprKind::Lit(hi)) => Some((*lo, *hi)),
            _ => None,
        }
    };
    let ((lo1, hi1), (lo2, hi2)) = (constant(a.0)?, constant(b.0)?);
    Some(lo1 < hi1 && lo2 < hi2 && lo2 < hi1 && lo1 < hi2)
}

/// The call-level rules of the slice arguments of one call of `callee`.
pub(crate) fn check_call(
    args: &[Arg],
    callee: &RawProc,
    writes: &[bool],
    global_writes: &HashSet<String>,
    structs: &StructLayout,
    errors: &mut Vec<Diagnostic>,
) {
    let proc = &callee.name.text;
    for (k, arg) in args.iter().enumerate() {
        let Some(range) = &arg.range else {
            continue;
        };
        for (prev, param) in args[..k].iter().zip(&callee.params) {
            let same = prev.range.is_some() && prev.name.text == arg.name.text;
            if same && overlap((prev, param), (arg, &callee.params[k])) == Some(true) {
                errors.push(Diagnostic::new(
                    Code::AliasedArgument,
                    arg.name.span,
                    format!(
                        "argument `{}` overlaps earlier argument `{}` in call to `{proc}` (L2 aliasing)",
                        arg.source, prev.source
                    ),
                ));
            }
        }
        let mut reads = Vec::new();
        range.iter().for_each(|e| vars(e, &mut reads));
        let written = |word: &String| {
            global_writes.contains(word)
                || (args.iter().zip(writes))
                    .any(|(other, &w)| w && structs.arg_footprint(other).contains(word))
        };
        if let Some(word) = reads.iter().find(|w| written(w)) {
            errors.push(Diagnostic::new(
                Code::AliasedArgument,
                arg.name.span,
                format!(
                    "a bound of argument `{}` reads `{word}`, which `{proc}` writes; copy it into a `local` (L2 aliasing)",
                    arg.source
                ),
            ));
        }
    }
}

fn vars(e: &Expr, out: &mut Vec<String>) {
    match &e.kind {
        ExprKind::Lit(_) => {}
        ExprKind::Var(x) => out.push(x.text.clone()),
        ExprKind::Bin(_, a, b) => {
            vars(a, out);
            vars(b, out);
        }
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => vars(a, out),
        ExprKind::Wide(_, args) => args.iter().for_each(|a| vars(a, out)),
    }
}
