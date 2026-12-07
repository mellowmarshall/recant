use crate::const_expr::ConstValue;
use crate::const_fn::{Statement, invalid};
use crate::const_fn_check::{ExprType, Locals, block, expr, value_type};
use crate::const_fn_records::placeholder;
use crate::const_value_expr::Branch;
use crate::structs::StructLayout;
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) fn branch(
    branch: &Branch,
    layout: &StructLayout,
    locals: &Locals,
    depth: usize,
) -> Result<ExprType, Diagnostic> {
    let span = branch.span();
    match branch {
        Branch::If(condition, yes, no, _) => {
            crate::const_fn_types::check_condition(&expr(condition, layout, locals, depth)?, span)?;
            unify(
                value_block(yes, layout, locals, depth)?,
                value_block(no, layout, locals, depth)?,
                span,
            )
        }
        Branch::Match(value, arms, _) => {
            let scalar = match expr(value, layout, locals, depth)? {
                ExprType::Scalar(ty) => ty,
                ExprType::UntypedInt => locals
                    .constant(value, layout)
                    .map(|v| crate::const_fn_match::scalar(&v, span))
                    .transpose()?
                    .unwrap_or(ScalarType::U32),
                _ => return Err(invalid(span, "match requires a scalar scrutinee")),
            };
            if !locals.inference {
                crate::const_fn_match::intervals(
                    arms,
                    scalar,
                    &mut crate::const_fn_eval::Evaluator::new(layout),
                    span,
                )?;
            }
            let mut result = None;
            for arm in arms {
                let ty = value_block(&arm.body, layout, locals, depth)?;
                result = Some(match result {
                    Some(previous) => unify(previous, ty, span)?,
                    None => ty,
                });
            }
            result.ok_or_else(|| invalid(span, "match value expression requires an arm"))
        }
    }
}

fn value_block(
    body: &[Statement],
    layout: &StructLayout,
    locals: &Locals,
    depth: usize,
) -> Result<ExprType, Diagnostic> {
    let Some((Statement::Return(value, _), prefix)) = body.split_last() else {
        return Err(invalid(
            Span::default(),
            "value branch requires a tail expression",
        ));
    };
    let mut inner = locals.clone();
    inner.deferred = true;
    block(prefix, &ExprType::Unknown, layout, &mut inner, false)?;
    expr(value, layout, &inner, depth)
}

pub(crate) fn unify(a: ExprType, b: ExprType, span: Span) -> Result<ExprType, Diagnostic> {
    match (a, b) {
        (ExprType::Unknown, ty) | (ty, ExprType::Unknown) => Ok(ty),
        (ExprType::UntypedInt, ty @ ExprType::Scalar(_))
        | (ty @ ExprType::Scalar(_), ExprType::UntypedInt) => Ok(ty),
        (ExprType::Aggregate(a), ExprType::Aggregate(b)) => {
            Ok(ExprType::Aggregate(unify_value(a, b, span)?))
        }
        (a, b) if a == b => Ok(a),
        _ => Err(invalid(span, "value branch type mismatch")),
    }
}

fn unify_value(a: ConstValue, b: ConstValue, span: Span) -> Result<ConstValue, Diagnostic> {
    match (a, b) {
        (ConstValue::SymbolicArray(a, al), ConstValue::SymbolicArray(b, bl)) if al == bl => {
            Ok(ConstValue::SymbolicArray(
                std::sync::Arc::new(unify_value((*a).clone(), (*b).clone(), span)?),
                al,
            ))
        }
        (ConstValue::Record(ak, af), ConstValue::Record(bk, bf))
            if (ak == bk
                || ak.is_empty() && bk.starts_with('(')
                || bk.is_empty() && ak.starts_with('('))
                && af.len() == bf.len() =>
        {
            let fields = af
                .iter()
                .map(|(name, a)| {
                    let b = bf
                        .iter()
                        .find(|(n, _)| n == name)
                        .ok_or_else(|| invalid(span, "value branch field mismatch"))?;
                    Ok((name.clone(), unify_value(a.clone(), b.1.clone(), span)?))
                })
                .collect::<Result<Vec<_>, Diagnostic>>()?;
            Ok(ConstValue::Record(
                if ak.is_empty() { bk } else { ak },
                fields.into(),
            ))
        }
        (
            a @ (ConstValue::Array(..) | ConstValue::RecordArray(_)),
            b @ (ConstValue::Array(..) | ConstValue::RecordArray(_)),
        ) => {
            let a = crate::const_record_reads::elements(&a, span)?;
            let b = crate::const_record_reads::elements(&b, span)?;
            if a.len() != b.len() {
                return Err(invalid(span, "value branch array length mismatch"));
            }
            Ok(ConstValue::RecordArray(
                a.into_iter()
                    .zip(b)
                    .map(|(a, b)| unify_value(a, b, span))
                    .collect::<Result<Vec<_>, _>>()?
                    .into(),
            ))
        }
        (
            ConstValue::SymbolicArray(..)
            | ConstValue::Record(..)
            | ConstValue::Array(..)
            | ConstValue::RecordArray(_),
            _,
        )
        | (
            _,
            ConstValue::SymbolicArray(..)
            | ConstValue::Record(..)
            | ConstValue::Array(..)
            | ConstValue::RecordArray(_),
        ) => Err(invalid(span, "value branch structural type mismatch")),
        (a, b) => placeholder(unify(value_type(&a), value_type(&b), span)?, span),
    }
}
