use crate::const_expr::{ConstExpr, ConstValue};
use crate::const_fn::{Function, Statement, invalid};
use crate::const_fn_scalar::scalar_type;
use crate::grammar::Rule;
use crate::structs::StructLayout;
use crate::types::ScalarType;
use recant_ast::ast::Name;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq)]
enum ExprType {
    UntypedInt,
    Scalar(ScalarType),
    Array(ScalarType, usize),
    Bytes,
    Unknown,
}

type Locals = HashMap<String, (ExprType, bool)>;

pub(crate) fn function(function: &Function, layout: &StructLayout) -> Result<(), Diagnostic> {
    let mut locals = Locals::new();
    for (name, alias) in &function.params {
        let ty = scalar_type(alias, layout, name.span)?;
        locals.insert(name.text.clone(), (ExprType::Scalar(ty), false));
    }
    let result = scalar_type(&function.result, layout, function.name.span)?;
    let returns = block(&function.body, result, layout, &mut locals)?;
    if !returns {
        return Err(invalid(
            function.name.span,
            "const fn may reach its end without returning a value",
        ));
    }
    Ok(())
}

fn block(
    body: &[Statement],
    result: ScalarType,
    layout: &StructLayout,
    locals: &mut Locals,
) -> Result<bool, Diagnostic> {
    let mut returns = false;
    for statement in body {
        match statement {
            Statement::Let(name, mutable, annotation, value) => {
                let value_ty = expr(value, layout, locals, 0)?;
                let bound = if let Some(alias) = annotation {
                    let ty = scalar_type(alias, layout, name.span)?;
                    expect_scalar(ty, &value_ty, name.span)?;
                    ExprType::Scalar(ty)
                } else {
                    value_ty
                };
                locals.insert(name.text.clone(), (bound, *mutable));
            }
            Statement::Assign(name, op, value) => {
                let Some((target_ty, mutable)) = locals.get(&name.text).cloned() else {
                    return Err(invalid(
                        name.span,
                        "assignment requires a mutable const fn local",
                    ));
                };
                if !mutable {
                    return Err(invalid(
                        name.span,
                        "assignment requires a mutable const fn local",
                    ));
                }
                let value_ty = expr(value, layout, locals, 0)?;
                let next_ty = match op {
                    Rule::AddAssign | Rule::SubtractAssign | Rule::XorAssign => {
                        let bin_op = match op {
                            Rule::AddAssign => Rule::Plus,
                            Rule::SubtractAssign => Rule::Minus,
                            _ => Rule::Xor,
                        };
                        let combined = check_binary(bin_op, &target_ty, &value_ty, name.span)?;
                        if let ExprType::Scalar(ty) = target_ty {
                            expect_scalar(ty, &combined, name.span)?;
                            ExprType::Scalar(ty)
                        } else {
                            combined
                        }
                    }
                    _ => {
                        if let ExprType::Scalar(ty) = target_ty {
                            expect_scalar(ty, &value_ty, name.span)?;
                            ExprType::Scalar(ty)
                        } else {
                            require_scalar(&value_ty, name.span)?;
                            value_ty
                        }
                    }
                };
                locals.insert(name.text.clone(), (next_ty, true));
            }
            Statement::If(cond, yes, no, span) => {
                let cond_ty = expr(cond, layout, locals, 0)?;
                check_condition(&cond_ty, *span)?;
                let mut yes_locals = locals.clone();
                let mut no_locals = locals.clone();
                let yes_returns = block(yes, result, layout, &mut yes_locals)?;
                let no_returns = block(no, result, layout, &mut no_locals)?;
                merge_locals(locals, &yes_locals, *span)?;
                merge_locals(locals, &no_locals, *span)?;
                returns |= yes_returns && no_returns;
            }
            Statement::For(name, lo, hi, _, body) => {
                let lo_ty = expr(lo, layout, locals, 0)?;
                let hi_ty = expr(hi, layout, locals, 0)?;
                let cursor_ty = range_type(&lo_ty, &hi_ty, name.span)?;
                let mut inner = locals.clone();
                inner.insert(name.text.clone(), (cursor_ty, false));
                let _ = block(body, result, layout, &mut inner)?;
                merge_locals(locals, &inner, name.span)?;
            }
            Statement::Return(value, span) => {
                let ty = expr(value, layout, locals, 0)?;
                expect_scalar(result, &ty, *span)?;
                returns = true;
            }
        }
    }
    Ok(returns)
}

fn merge_locals(outer: &mut Locals, branch: &Locals, span: Span) -> Result<(), Diagnostic> {
    for (name, (outer_ty, mutable)) in outer.iter_mut() {
        if !*mutable {
            continue;
        }
        let Some((branch_ty, _)) = branch.get(name) else {
            continue;
        };
        match (&*outer_ty, branch_ty) {
            (ExprType::UntypedInt, ExprType::Scalar(ty)) => {
                *outer_ty = ExprType::Scalar(*ty);
            }
            (ExprType::Scalar(a), ExprType::Scalar(b))
                if a != b && *a != ScalarType::Word && *b != ScalarType::Word =>
            {
                return Err(invalid(span, "const fn scalar type mismatch"));
            }
            _ => {}
        }
    }
    Ok(())
}

fn expr(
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
    let next = depth + 1;
    match value {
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
        ConstExpr::Name(name) => resolve_name(name, layout, locals),
        ConstExpr::Call(name, args) => {
            let Some(function) = layout.const_fns.get(&name.text) else {
                return Err(invalid(
                    name.span,
                    "constant expressions can call only const fn",
                ));
            };
            if args.len() != function.params.len() {
                return Err(invalid(name.span, "const fn arity mismatch"));
            }
            let fn_layout = function.environment.as_deref().unwrap_or(layout);
            for (arg, (_, param_alias)) in args.iter().zip(&function.params) {
                let param_ty = scalar_type(param_alias, fn_layout, name.span)?;
                let arg_ty = expr(arg, layout, locals, next)?;
                expect_scalar(param_ty, &arg_ty, name.span)?;
            }
            Ok(ExprType::Scalar(scalar_type(
                &function.result,
                fn_layout,
                name.span,
            )?))
        }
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
            let ty = scalar_type(alias, layout, *span)?;
            expect_scalar(ty, &inner_ty, *span)?;
            Ok(ExprType::Scalar(ty))
        }
        ConstExpr::ByteIndex(array, index, span) => {
            let arr_ty = expr(array, layout, locals, next)?;
            let idx_ty = expr(index, layout, locals, next)?;
            require_scalar(&idx_ty, *span)?;
            match arr_ty {
                ExprType::Array(elem, 1) => Ok(ExprType::Scalar(elem)),
                ExprType::Array(elem, rank) => Ok(ExprType::Array(elem, rank - 1)),
                ExprType::Bytes => Ok(ExprType::UntypedInt),
                ExprType::Unknown => Ok(ExprType::Unknown),
                ExprType::Scalar(_) | ExprType::UntypedInt => {
                    Err(invalid(*span, "constant index requires a constant array"))
                }
            }
        }
        ConstExpr::ByteLength(inner, span) => match expr(inner, layout, locals, next)? {
            ExprType::Bytes | ExprType::Array(..) | ExprType::Unknown => Ok(ExprType::UntypedInt),
            ExprType::Scalar(_) | ExprType::UntypedInt => {
                Err(invalid(*span, "len requires a constant array"))
            }
        },
        ConstExpr::ArrayLength(path, indices, span) => {
            for index in indices {
                let idx_ty = expr(index, layout, locals, next)?;
                require_scalar(&idx_ty, *span)?;
            }
            if path.len() == 1
                && (layout.consts.contains_key(&path[0].text)
                    || layout.bad_consts.contains(&path[0].text))
            {
                let mut current = resolve_name(&path[0], layout, locals)?;
                for _ in indices {
                    current = match current {
                        ExprType::Array(elem, 1) => ExprType::Scalar(elem),
                        ExprType::Array(elem, rank) => ExprType::Array(elem, rank - 1),
                        ExprType::Bytes => ExprType::UntypedInt,
                        ExprType::Unknown => ExprType::Unknown,
                        ExprType::Scalar(_) | ExprType::UntypedInt => {
                            return Err(invalid(*span, "constant index out of bounds"));
                        }
                    };
                }
                return match current {
                    ExprType::Array(..) | ExprType::Bytes | ExprType::Unknown => {
                        Ok(ExprType::UntypedInt)
                    }
                    ExprType::Scalar(_) | ExprType::UntypedInt => {
                        Err(invalid(*span, "len requires a constant array"))
                    }
                };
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
            } else if crate::enums::tag(layout, ty, variant).is_some() {
                Ok(ExprType::UntypedInt)
            } else {
                Err(invalid(variant.span, "unknown constant or variant"))
            }
        }
        ConstExpr::Array(_, _, span) | ConstExpr::Comprehension(.., span) => {
            Err(invalid(*span, "constant array requires an array type"))
        }
        ConstExpr::NotConst(span, what) => Err(invalid(*span, format!("{what} is not constant"))),
    }
}

fn value_type(value: &ConstValue) -> ExprType {
    match value {
        ConstValue::Integer(_) | ConstValue::Word(_) | ConstValue::Wide(_) => ExprType::UntypedInt,
        ConstValue::Scalar(ty, _) => ExprType::Scalar(*ty),
        ConstValue::Bytes(_) => ExprType::Bytes,
        ConstValue::Array(ty, _, dims) => ExprType::Array(*ty, dims.len()),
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
    if layout.bad_consts.contains(&name.text) {
        return Ok(ExprType::Unknown);
    }
    Err(invalid(
        name.span,
        format!("`{}` is not a constant or local in const fn", name.text),
    ))
}

fn require_scalar(ty: &ExprType, span: Span) -> Result<(), Diagnostic> {
    match ty {
        ExprType::Unknown | ExprType::UntypedInt | ExprType::Scalar(_) => Ok(()),
        ExprType::Array(..) | ExprType::Bytes => Err(invalid(span, "expected a constant scalar")),
    }
}

fn expect_scalar(target: ScalarType, actual: &ExprType, span: Span) -> Result<(), Diagnostic> {
    match actual {
        ExprType::Unknown | ExprType::UntypedInt => Ok(()),
        ExprType::Scalar(source) if *source == target || *source == ScalarType::Word => Ok(()),
        ExprType::Scalar(_) => Err(invalid(span, "const fn scalar type mismatch")),
        ExprType::Array(..) | ExprType::Bytes => Err(invalid(span, "expected a constant scalar")),
    }
}

fn check_condition(ty: &ExprType, span: Span) -> Result<(), Diagnostic> {
    match ty {
        ExprType::Unknown
        | ExprType::UntypedInt
        | ExprType::Scalar(ScalarType::Bool | ScalarType::Word) => Ok(()),
        _ => Err(invalid(span, "condition requires bool or word")),
    }
}

fn range_type(lo: &ExprType, hi: &ExprType, span: Span) -> Result<ExprType, Diagnostic> {
    require_scalar(lo, span)?;
    require_scalar(hi, span)?;
    match (lo, hi) {
        (ExprType::Unknown, _) | (_, ExprType::Unknown) => Ok(ExprType::Unknown),
        (ExprType::Scalar(a), ExprType::Scalar(b)) => {
            if a != b && *a != ScalarType::Word && *b != ScalarType::Word {
                Err(invalid(span, "const fn scalar type mismatch"))
            } else {
                Ok(ExprType::Scalar(*a))
            }
        }
        (ExprType::Scalar(a), ExprType::UntypedInt) => Ok(ExprType::Scalar(*a)),
        (ExprType::UntypedInt, ExprType::Scalar(b)) => Ok(ExprType::Scalar(*b)),
        _ => Ok(ExprType::UntypedInt),
    }
}

fn check_unary(op: Rule, ty: &ExprType, span: Span) -> Result<ExprType, Diagnostic> {
    require_scalar(ty, span)?;
    if *ty == ExprType::Unknown {
        return Ok(if op == Rule::Not {
            ExprType::Scalar(ScalarType::Bool)
        } else {
            ExprType::Unknown
        });
    }
    let scalar = match ty {
        ExprType::Scalar(t) => Some(*t),
        _ => None,
    };
    if op == Rule::Not {
        if scalar.is_some_and(|t| t != ScalarType::Bool && t != ScalarType::Word) {
            return Err(invalid(span, "logical negation requires bool or word"));
        }
        return Ok(ExprType::Scalar(ScalarType::Bool));
    }
    if scalar == Some(ScalarType::Bool) {
        return Err(invalid(span, "arithmetic on bool"));
    }
    if op == Rule::Minus && scalar.is_some_and(ScalarType::is_unsigned) {
        return Err(invalid(span, "negation requires a signed scalar or word"));
    }
    if op == Rule::Complement && scalar.is_some_and(|t| !t.is_wide() && !t.allows_complement()) {
        return Err(invalid(
            span,
            "complement is not valid for this scalar type",
        ));
    }
    Ok(ty.clone())
}

fn check_binary(op: Rule, a: &ExprType, b: &ExprType, span: Span) -> Result<ExprType, Diagnostic> {
    use crate::types::ScalarType;
    use Rule::*;
    require_scalar(a, span)?;
    require_scalar(b, span)?;
    let predicate = matches!(
        op,
        Equal
            | NotEqual
            | Less
            | LessEqual
            | Greater
            | GreaterEqual
            | SignedLess
            | SignedLessEqual
            | SignedGreater
            | SignedGreaterEqual
            | LogicalAnd
            | LogicalOr
    );
    if *a == ExprType::Unknown || *b == ExprType::Unknown {
        return Ok(if predicate {
            ExprType::Scalar(ScalarType::Bool)
        } else {
            ExprType::Unknown
        });
    }
    let ta = match a {
        ExprType::Scalar(t) => Some(*t),
        _ => None,
    };
    let tb = match b {
        ExprType::Scalar(t) => Some(*t),
        _ => None,
    };
    let shift = matches!(op, ShiftLeft | ShiftRight | ArithmeticShiftRight);
    if shift && tb == Some(ScalarType::Bool) {
        return Err(invalid(span, "shift count must be an integer"));
    }
    let ty = if shift { ta } else { ta.or(tb) };
    if let (Some(a), Some(b)) = (ta, tb)
        && a != b
        && a != ScalarType::Word
        && b != ScalarType::Word
        && !shift
    {
        return Err(invalid(span, "constant operand type mismatch"));
    }
    if ty == Some(ScalarType::Bool)
        && !matches!(
            op,
            Equal | NotEqual | LogicalAnd | LogicalOr | And | Or | Xor
        )
    {
        return Err(invalid(span, "invalid operation on bool"));
    }
    let signed = matches!(
        op,
        SignedDivide
            | SignedRemainder
            | SignedLess
            | SignedLessEqual
            | SignedGreater
            | SignedGreaterEqual
            | ArithmeticShiftRight
    );
    if signed && ty.is_some_and(|t| t.is_unsigned() || t == ScalarType::Bool) {
        return Err(invalid(span, "signed operator requires a signed scalar"));
    }
    if matches!(
        op,
        Divide | Remainder | Less | LessEqual | Greater | GreaterEqual | ShiftRight
    ) && ty.is_some_and(ScalarType::is_signed)
    {
        return Err(invalid(span, "use the signed operator for a signed scalar"));
    }
    if matches!(op, LogicalAnd | LogicalOr)
        && ty.is_some_and(|t| t != ScalarType::Bool && t != ScalarType::Word)
    {
        return Err(invalid(span, "logical operators require bool or word"));
    }
    if predicate {
        return Ok(ExprType::Scalar(ScalarType::Bool));
    }
    Ok(match ty {
        Some(t) => ExprType::Scalar(t),
        None => ExprType::UntypedInt,
    })
}
