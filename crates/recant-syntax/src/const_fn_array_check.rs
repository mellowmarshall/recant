use crate::const_expr::{ConstExpr, ConstValue};
use crate::const_fn::invalid;
use crate::const_fn_check::{ExprType, Locals, expr, value_type};
use crate::const_fn_eval::Evaluator;
use crate::const_fn_records::placeholder;
use crate::structs::StructLayout;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) fn index(
    value: &ConstExpr,
    length: Option<usize>,
    layout: &StructLayout,
    locals: &Locals,
    span: Span,
) -> Result<(), Diagnostic> {
    if (!locals.deferred || locals.generic_instance)
        && let Some(value) = locals.constant(value, layout)
    {
        let n = crate::const_fn_scalar::integer(&value, span)?;
        if n < 0 || length.is_some_and(|len| n >= len as i128) {
            return Err(invalid(span, "constant index out of bounds"));
        }
    }
    Ok(())
}

pub(crate) fn comprehension(
    value: &ConstExpr,
    layout: &StructLayout,
    locals: &Locals,
    depth: usize,
) -> Result<ExprType, Diagnostic> {
    let ConstExpr::Comprehension(name, lo, hi, inclusive, mods, value, span) = value else {
        unreachable!()
    };
    if locals.contains_key(&name.text) {
        return Err(invalid(name.span, "comprehension shadows a binding"));
    }
    let lo_ty = expr(lo, layout, locals, depth)?;
    let hi_ty = expr(hi, layout, locals, depth)?;
    let cursor = crate::const_fn_types::range_type(&lo_ty, &hi_ty, *span)?;
    if let Some(stride) = &mods.stride {
        if crate::strided_range::reads_local(stride, &|n| locals.contains_key(n)) {
            return Err(invalid(*span, "step_by stride must not depend on locals"));
        }
        expr(stride, layout, locals, depth)?;
    }
    if let Some(length) = crate::const_fn_generic_types::symbolic(hi, layout) {
        if !matches!(locals.constant(lo, layout), Some(ConstValue::Word(0)))
            || *inclusive
            || mods.stride.is_some()
        {
            return Err(invalid(
                *span,
                "symbolic comprehension requires 0..N without a stride",
            ));
        }
        let mut inner = locals.clone();
        inner.insert(name.text.clone(), (cursor, false));
        let element = placeholder(expr(value, layout, &inner, depth)?, *span)?;
        return Ok(ExprType::Aggregate(ConstValue::SymbolicArray(
            std::sync::Arc::new(element),
            length,
        )));
    }
    let stride = mods.stride(layout, *span)?;
    let mut evaluator = Evaluator::new(layout);
    let lo = locals
        .constant(lo, layout)
        .ok_or_else(|| invalid(*span, "comprehension bound must have a constant value"))?;
    let hi = locals
        .constant(hi, layout)
        .ok_or_else(|| invalid(*span, "comprehension bound must have a constant value"))?;
    let (start, end, _) =
        evaluator.range(&ConstExpr::Lit(lo), &ConstExpr::Lit(hi), *inclusive, *span)?;
    let count = mods.sequence(start, end, stride).count;
    if !(1..=1024).contains(&count) {
        return Err(invalid(
            *span,
            "constant comprehension requires 1..=1024 elements",
        ));
    }
    let mut inner = locals.clone();
    inner.insert(name.text.clone(), (cursor, false));
    let element = placeholder(expr(value, layout, &inner, depth)?, *span)?;
    if crate::const_fn_array_ops::leaves(&element).saturating_mul(count as usize) > 1024 {
        return Err(invalid(*span, "constant array exceeds 1024 scalar leaves"));
    }
    Ok(value_type(&ConstValue::RecordArray(
        vec![element; count as usize].into(),
    )))
}
