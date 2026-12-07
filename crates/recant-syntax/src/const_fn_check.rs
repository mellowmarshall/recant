use crate::const_expr::{ConstExpr, ConstValue};
use crate::const_fn::{Function, Statement, invalid};
pub(crate) use crate::const_fn_bindings::Locals;
use crate::const_fn_bindings::merge_locals;
use crate::const_fn_records::{expect, signature};
use crate::const_fn_types::{
    check_binary, check_condition, check_unary, range_type, require_scalar,
};
use crate::structs::StructLayout;
use crate::types::ScalarType;
use recant_ast::ast::Name;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ExprType {
    Aggregate(ConstValue),
    Tag(String),
    UntypedInt,
    Scalar(ScalarType),
    Bytes,
    Unknown,
}

pub(crate) fn function(function: &Function, layout: &StructLayout) -> Result<(), Diagnostic> {
    let layout = crate::const_fn_generics::declaration_layout(function, layout);
    function_in(function, &layout, &Locals::new())
}

pub(crate) fn function_in(
    function: &Function,
    layout: &StructLayout,
    caller: &Locals,
) -> Result<(), Diagnostic> {
    let mut locals = Locals::new();
    locals.generic_instance = !function.const_params.is_empty();
    locals.type_calls = caller.type_calls.clone();
    locals.type_calls.insert(function.name.text.clone());
    for name in &function.const_params {
        locals.insert(
            name.text.clone(),
            (ExprType::Scalar(ScalarType::U32), false),
        );
    }
    for (name, alias) in &function.params {
        let ty = signature(alias, layout, name.span)?;
        locals.insert(
            name.text.clone(),
            (ty, name.text == "self" && function.receiver == Some(true)),
        );
    }
    let result = signature(&function.result, layout, function.name.span)?;
    let returns = block(&function.body, &result, layout, &mut locals, false)?;
    if !returns {
        return Err(invalid(
            function.name.span,
            "const fn may reach its end without returning a value",
        ));
    }
    Ok(())
}

pub(crate) fn block(
    body: &[Statement],
    result: &ExprType,
    layout: &StructLayout,
    locals: &mut Locals,
    in_loop: bool,
) -> Result<bool, Diagnostic> {
    let mut returns = false;
    for statement in body {
        match statement {
            Statement::Assert(assertion) => {
                let ty = expr(&assertion.condition, layout, locals, 0)?;
                check_condition(&ty, assertion.span)?;
            }
            Statement::Let(pattern, annotation, value) => {
                let mut bindings = std::collections::HashSet::new();
                pattern.names(&mut |name| {
                    if name.text == "m"
                        || locals.contains_key(&name.text)
                        || !bindings.insert(name.text.clone())
                    {
                        Err(invalid(name.span, "duplicate or shadowed constant binding"))
                    } else {
                        Ok(())
                    }
                })?;
                let span = pattern.span();
                let value_ty = expr(value, layout, locals, 0)?;
                let bound = if let Some(alias) = annotation {
                    let ty = signature(alias, layout, span)?;
                    expect(&ty, &value_ty, span)?;
                    ty
                } else {
                    value_ty
                };
                let known = locals.constant(value, layout);
                pattern.check(bound.clone(), layout, locals)?;
                if let Some(value) = known {
                    let value = if bound == ExprType::Bytes {
                        value
                    } else {
                        crate::const_fn_records::assign_value(
                            &crate::const_fn_records::placeholder(bound, span)?,
                            value,
                            span,
                        )?
                    };
                    pattern.values(&value, layout, &mut |name, _, value| {
                        locals.remember_value(name, value);
                        Ok(())
                    })?;
                }
            }
            Statement::Assign(name, path, op, value) => {
                locals.forget(&name.text);
                let Some((root_ty, true)) = locals.get(&name.text).cloned() else {
                    return Err(invalid(
                        name.span,
                        "assignment requires a mutable const fn local",
                    ));
                };
                let target = expr(
                    &crate::const_fn_array_ops::access_expr(name, path),
                    layout,
                    locals,
                    0,
                )?;
                let value_ty = expr(value, layout, locals, 0)?;
                let next = match crate::const_assignment_ops::binary(*op) {
                    Some(op) => check_binary(op, &target, &value_ty, name.span)?,
                    None => value_ty,
                };
                expect(&target, &next, name.span)?;
                let next = crate::const_fn_records::refine(target.clone(), next, name.span)?;
                if path.is_empty() && matches!(target, ExprType::UntypedInt | ExprType::Tag(_)) {
                    locals.insert(name.text.clone(), (next, true));
                } else if let ExprType::Aggregate(mut root) = root_ty {
                    let path = path
                        .iter()
                        .map(|access| match access {
                            crate::const_fn::Access::Field(field) => (Some(field.clone()), 0),
                            crate::const_fn::Access::Index(_, _) => (None, 0),
                        })
                        .collect::<Vec<_>>();
                    crate::const_fn_array_ops::replace(
                        &mut root,
                        &path,
                        crate::const_fn_records::placeholder(next, name.span)?,
                        name.span,
                    )?;
                    locals.insert(name.text.clone(), (ExprType::Aggregate(root), true));
                }
            }
            Statement::Match(value, arms, span) => {
                let ty = expr(value, layout, locals, 0)?;
                crate::const_enum_match::tag_arms(arms, &ty, layout)?;
                let scalar = match &ty {
                    ExprType::Scalar(t) => *t,
                    ExprType::UntypedInt | ExprType::Tag(_) => locals
                        .constant(value, layout)
                        .map(|v| crate::const_fn_match::scalar(&v, *span))
                        .transpose()?
                        .unwrap_or(ScalarType::U32),
                    _ if crate::const_enum_check::scrutinee(&ty).is_some() => ScalarType::U32,
                    _ => return Err(invalid(*span, "match requires a scalar scrutinee")),
                };
                let inner = if let Some(key) = crate::const_enum_check::scrutinee(&ty) {
                    crate::const_enum_match::arm_locals(arms, key, layout, locals, *span)?
                } else {
                    let mut evaluator = crate::const_fn_eval::Evaluator::new(layout);
                    crate::const_fn_match::intervals(arms, scalar, &mut evaluator, *span)?;
                    vec![locals.clone(); arms.len()]
                };
                let mut all_return = true;
                for (arm, mut inner) in arms.iter().zip(inner) {
                    all_return &= block(&arm.body, result, layout, &mut inner, in_loop)?;
                    merge_locals(locals, &inner, *span)?;
                }
                returns |= all_return;
            }
            Statement::If(cond, yes, no, span) => {
                let cond_ty = expr(cond, layout, locals, 0)?;
                check_condition(&cond_ty, *span)?;
                let mut yes_locals = locals.clone();
                let mut no_locals = locals.clone();
                let yes_returns = block(yes, result, layout, &mut yes_locals, in_loop)?;
                let no_returns = block(no, result, layout, &mut no_locals, in_loop)?;
                merge_locals(locals, &yes_locals, *span)?;
                merge_locals(locals, &no_locals, *span)?;
                returns |= yes_returns && no_returns;
            }
            Statement::For(name, lo, hi, _, mods, body) => {
                if name.text == "m" || locals.contains_key(&name.text) {
                    return Err(invalid(
                        name.span,
                        "duplicate, shadowed, or reserved const fn binding",
                    ));
                }
                locals.forget_mutable();
                if let Some(stride) = &mods.stride {
                    if crate::strided_range::reads_local(stride, &|name| locals.contains_key(name))
                    {
                        return Err(invalid(
                            name.span,
                            "step_by stride must not depend on const fn locals or parameters",
                        ));
                    }
                    let ty = expr(stride, layout, locals, 0)?;
                    let _ = range_type(&ty, &ty, name.span)?;
                    mods.stride(layout, name.span)?;
                }
                let lo_ty = expr(lo, layout, locals, 0)?;
                let hi_ty = expr(hi, layout, locals, 0)?;
                let cursor_ty = range_type(&lo_ty, &hi_ty, name.span)?;
                if mods.stride.is_some() && cursor_ty == ExprType::Scalar(ScalarType::Bool) {
                    return Err(invalid(name.span, "strided range requires integer bounds"));
                }
                let mut inner = locals.clone();
                inner.insert(name.text.clone(), (cursor_ty, false));
                let _ = block(body, result, layout, &mut inner, true)?;
                merge_locals(locals, &inner, name.span)?;
            }
            Statement::While(cond, body, span) => {
                locals.forget_mutable();
                let cond_ty = expr(cond, layout, locals, 0)?;
                check_condition(&cond_ty, *span)?;
                let mut inner = locals.clone();
                let _ = block(body, result, layout, &mut inner, true)?;
                merge_locals(locals, &inner, *span)?;
            }
            Statement::Break(span) | Statement::Continue(span) => {
                if !in_loop {
                    return Err(invalid(
                        *span,
                        "break and continue require an enclosing loop",
                    ));
                }
            }
            Statement::Return(value, span) => {
                let ty = expr(value, layout, locals, 0)?;
                expect(result, &ty, *span)?;
                returns = true;
            }
        }
    }
    Ok(returns)
}

pub(crate) fn expr(
    value: &ConstExpr,
    layout: &StructLayout,
    locals: &Locals,
    depth: usize,
) -> Result<ExprType, Diagnostic> {
    if depth >= crate::engine::MAX_DEPTH {
        return Err(invalid(
            Span::default(),
            "MAX_DEPTH exceeded in constant expression",
        ));
    }
    if matches!(
        value,
        ConstExpr::Field(..) | ConstExpr::ByteIndex(..) | ConstExpr::ArrayLength(..)
    ) && !locals.deferred
        && value.is_closed(layout)
        && !crate::strided_range::reads_local(value, &|n| locals.contains_key(n))
    {
        let mut errors = Vec::new();
        return crate::const_fn::evaluate(value, layout, &mut errors)
            .map(|v| value_type(&v))
            .ok_or_else(|| {
                errors
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| invalid(Span::default(), "invalid constant access"))
            });
    }
    let next = depth + 1;
    match value {
        ConstExpr::Branch(branch) => crate::const_value_check::branch(branch, layout, locals, next),
        ConstExpr::Record(owner, fields, base, span) => crate::const_fn_records::literal(
            owner,
            fields,
            base.as_deref(),
            *span,
            layout,
            locals,
            next,
        ),
        ConstExpr::Field(value, name) => match expr(value, layout, locals, next)? {
            ExprType::Aggregate(value) => {
                crate::const_records::field(&value, name).map(|v| value_type(&v))
            }
            ExprType::Unknown => Ok(ExprType::Unknown),
            _ => Err(invalid(
                name.span,
                "field selection requires a constant record",
            )),
        },
        ConstExpr::Lit(v) => Ok(value_type(v)),
        ConstExpr::Boolean(name, _) => {
            if locals.contains_key(&name.text)
                || layout.consts.contains_key(&name.text)
                || layout.bad_consts.contains(&name.text)
            {
                resolve_name(name, layout, locals)
            } else {
                Ok(ExprType::Scalar(ScalarType::Bool))
            }
        }
        ConstExpr::Name(name)
            if !layout.generic_records.is_empty()
                && layout.const_exprs.contains_key(&name.text) =>
        {
            expr(
                &layout.const_exprs[&name.text],
                layout,
                &Locals::new(),
                next,
            )
        }
        ConstExpr::Name(name) => resolve_name(name, layout, locals),
        ConstExpr::Call(name, const_args, args) => crate::const_fn_generics::call_type(
            name,
            const_args.as_deref(),
            args,
            layout,
            locals,
            next,
        ),
        ConstExpr::Unary(op, span, inner) => {
            let inner_ty = expr(inner, layout, locals, next)?;
            check_unary(*op, &inner_ty, *span)
        }
        ConstExpr::Bin(op, span, a, b) => {
            let ta = expr(a, layout, locals, next)?;
            let tb = expr(b, layout, locals, next)?;
            check_binary(*op, &ta, &tb, *span)
        }
        ConstExpr::Cast(ty, inner, span) => {
            let inner_ty = expr(inner, layout, locals, next)?;
            require_scalar(&inner_ty, *span)?;
            Ok(ExprType::Scalar(*ty))
        }
        ConstExpr::Typed(alias, inner, span) => {
            let inner_ty = expr(inner, layout, locals, next)?;
            let ty = signature(alias, layout, *span)?;
            expect(&ty, &inner_ty, *span)?;
            Ok(ty)
        }
        ConstExpr::ByteIndex(array, index, span) => {
            let arr_ty = expr(array, layout, locals, next)?;
            let idx_ty = expr(index, layout, locals, next)?;
            require_scalar(&idx_ty, *span)?;
            if idx_ty == ExprType::Scalar(ScalarType::Bool) {
                return Err(invalid(*span, "constant index requires an integer"));
            }
            match arr_ty {
                ExprType::Aggregate(ConstValue::SymbolicArray(element, _)) => {
                    crate::const_fn_array_check::index(index, None, layout, locals, *span)?;
                    Ok(value_type(&element))
                }
                ExprType::Aggregate(
                    value @ (ConstValue::RecordArray(_) | ConstValue::Array(..)),
                ) => {
                    let values = crate::const_record_reads::elements(&value, *span)?;
                    crate::const_fn_array_check::index(
                        index,
                        Some(values.len()),
                        layout,
                        locals,
                        *span,
                    )?;
                    values
                        .first()
                        .map(value_type)
                        .ok_or_else(|| invalid(*span, "empty constant array"))
                }
                ExprType::Aggregate(_) => Err(invalid(*span, "index requires a constant array")),
                ExprType::Bytes => Ok(ExprType::UntypedInt),
                ExprType::Unknown => Ok(ExprType::Unknown),
                ExprType::Scalar(_) | ExprType::UntypedInt | ExprType::Tag(_) => {
                    Err(invalid(*span, "constant index requires a constant array"))
                }
            }
        }
        ConstExpr::ByteLength(inner, span) => match expr(inner, layout, locals, next)? {
            ExprType::Bytes
            | ExprType::Unknown
            | ExprType::Aggregate(
                ConstValue::Array(..) | ConstValue::RecordArray(_) | ConstValue::SymbolicArray(..),
            ) => Ok(ExprType::UntypedInt),
            ExprType::Aggregate(_)
            | ExprType::Scalar(_)
            | ExprType::UntypedInt
            | ExprType::Tag(_) => Err(invalid(*span, "len requires a constant array")),
        },
        ConstExpr::ArrayLength(path, indices, span) => {
            if locals.contains_key(&path[0].text)
                || layout.consts.contains_key(&path[0].text)
                || layout.bad_consts.contains(&path[0].text)
            {
                let mut value = ConstExpr::Name(path[0].clone());
                for field in &path[1..] {
                    value = ConstExpr::Field(Box::new(value), field.clone());
                }
                for index in indices {
                    value = ConstExpr::ByteIndex(Box::new(value), Box::new(index.clone()), *span);
                }
                return expr(
                    &ConstExpr::ByteLength(Box::new(value), *span),
                    layout,
                    locals,
                    next,
                );
            }
            let mut errors = Vec::new();
            crate::array_len::evaluate(layout, path, indices.len(), *span, &mut errors)
                .map(|_| ExprType::UntypedInt)
                .ok_or_else(|| {
                    errors
                        .into_iter()
                        .next()
                        .unwrap_or_else(|| invalid(*span, "invalid constant length"))
                })
        }
        ConstExpr::Variant(ty, variant) => {
            let key = format!("{}::{}", ty.text.trim_start_matches("enum "), variant.text);
            if let Some(value) = layout.consts.get(&key) {
                Ok(value_type(value))
            } else if !layout.generic_records.is_empty()
                && let Some(value) = layout.const_exprs.get(&key)
            {
                expr(value, layout, &Locals::new(), next)
            } else if let Some(ty) = crate::const_enum_check::bare_variant(layout, ty, variant) {
                Ok(ty)
            } else {
                Err(invalid(variant.span, "unknown constant or variant"))
            }
        }
        ConstExpr::Array(values, repeat, span) => {
            crate::const_fn_records::array(values, repeat.as_deref(), *span, layout, locals, next)
        }
        ConstExpr::Comprehension(..) => {
            crate::const_fn_array_check::comprehension(value, layout, locals, next)
        }
        ConstExpr::NotConst(span, what) => Err(invalid(*span, format!("{what} is not constant"))),
    }
}

pub(crate) fn value_type(value: &ConstValue) -> ExprType {
    match value {
        ConstValue::SymbolicArray(..)
        | ConstValue::Record(..)
        | ConstValue::RecordArray(..)
        | ConstValue::Array(..) => ExprType::Aggregate(value.clone()),
        ConstValue::Integer(_) | ConstValue::Word(_) | ConstValue::Wide(_) => ExprType::UntypedInt,
        ConstValue::Tag(key, _) => ExprType::Tag(key.clone()),
        ConstValue::Scalar(ty, _) => ExprType::Scalar(*ty),
        ConstValue::Bytes(_) => ExprType::Bytes,
    }
}

fn resolve_name(
    name: &Name,
    layout: &StructLayout,
    locals: &Locals,
) -> Result<ExprType, Diagnostic> {
    if let Some((ty, _)) = locals.get(&name.text) {
        return Ok(ty.clone());
    }
    if let Some(value) = layout.consts.get(&name.text) {
        return Ok(value_type(value));
    }
    if layout.generic_consts.contains_key(&name.text) {
        return Ok(ExprType::Scalar(ScalarType::U32));
    }
    if layout.bad_consts.contains(&name.text) {
        return Ok(ExprType::Unknown);
    }
    if let Some(tag) = crate::const_enum_check::unit_name(layout, name) {
        return Ok(tag);
    }
    Err(invalid(
        name.span,
        format!("`{}` is not a constant or local in const fn", name.text),
    ))
}
