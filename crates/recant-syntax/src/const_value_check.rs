use crate::const_expr::ConstValue;
use crate::const_fn::{Statement, invalid};
use crate::const_fn_check::{ExprType, Locals, block, expr, value_type};
use crate::const_fn_records::member;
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
            let scrutinee = expr(value, layout, locals, depth)?;
            crate::const_enum_match::tag_arms(arms, &scrutinee, layout)?;
            if let Some(key) = crate::const_enum_check::scrutinee(&scrutinee) {
                let inner = crate::const_enum_match::arm_locals(arms, key, layout, locals, span)?;
                let mut result = None;
                for (arm, inner) in arms.iter().zip(&inner) {
                    crate::const_fn_match::check_guard(arm, layout, inner)?;
                    let ty = value_block(&arm.body, layout, inner, depth)?;
                    result = Some(match result {
                        Some(previous) => unify(previous, ty, span)?,
                        None => ty,
                    });
                }
                return result
                    .ok_or_else(|| invalid(span, "match value expression requires an arm"));
            }
            let scalar = match scrutinee {
                ExprType::Scalar(ty) => ty,
                ExprType::UntypedInt | ExprType::Tag(_) => locals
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
                crate::const_fn_match::check_guard(arm, layout, locals)?;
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
        (ExprType::Tag(a), ExprType::Tag(b)) if a != b => Ok(ExprType::UntypedInt),
        (ExprType::Tag(_), ty @ (ExprType::Scalar(_) | ExprType::UntypedInt))
        | (ty @ (ExprType::Scalar(_) | ExprType::UntypedInt), ExprType::Tag(_)) => Ok(ty),
        (ExprType::Tag(tag), ExprType::Aggregate(ConstValue::Record(key, fields)))
        | (ExprType::Aggregate(ConstValue::Record(key, fields)), ExprType::Tag(tag))
            if tag == key =>
        {
            Ok(ExprType::Aggregate(ConstValue::Record(key, fields)))
        }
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
        (ConstValue::SymbolicArray(a, al), ConstValue::SymbolicArray(b, bl))
            if al.is_none() || bl.is_none() || al == bl =>
        {
            Ok(ConstValue::SymbolicArray(
                std::sync::Arc::new(unify_value((*a).clone(), (*b).clone(), span)?),
                al.or(bl),
            ))
        }
        (
            concrete @ (ConstValue::Array(..) | ConstValue::RecordArray(_)),
            ConstValue::SymbolicArray(other, None),
        )
        | (
            ConstValue::SymbolicArray(other, None),
            concrete @ (ConstValue::Array(..) | ConstValue::RecordArray(_)),
        ) => {
            let items = crate::const_record_reads::elements(&concrete, span)?;
            Ok(ConstValue::RecordArray(
                items
                    .into_iter()
                    .map(|item| unify_value(item, (*other).clone(), span))
                    .collect::<Result<Vec<_>, _>>()?
                    .into(),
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
        (ConstValue::Tag(tag, _), ConstValue::Record(key, fields))
        | (ConstValue::Record(key, fields), ConstValue::Tag(tag, _))
            if tag == key =>
        {
            Ok(ConstValue::Record(key, fields))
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
        (a, b) => member(unify(value_type(&a), value_type(&b), span)?, span),
    }
}
