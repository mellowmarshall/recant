use crate::const_enum_types::is_enum;
use crate::const_expr::{ConstExpr, ConstValue};
use crate::const_fn::invalid;
use crate::const_fn_check::{ExprType, Locals, expr, value_type};
use crate::const_record_types::{Shape, named, shape};
use crate::structs::StructLayout;
use crate::type_alias::Alias;
use crate::types::ScalarType;
use recant_ast::ast::Name;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) fn signature(
    alias: &Alias,
    layout: &StructLayout,
    span: Span,
) -> Result<ExprType, Diagnostic> {
    if alias.secret {
        return Err(invalid(span, "secret constant types are unsupported"));
    }
    let shape = shape(&alias.kind, layout, span, 0)?;
    if shape.leaves() > 1024 {
        return Err(invalid(span, "constant record exceeds 1024 scalar leaves"));
    }
    Ok(value_type(&skeleton(&shape)))
}

pub(crate) fn shape_type(shape: &Shape) -> ExprType {
    value_type(&skeleton(shape))
}

fn skeleton(shape: &Shape) -> ConstValue {
    match shape {
        Shape::SymbolicArray(element, length) => {
            ConstValue::SymbolicArray(std::sync::Arc::new(skeleton(element)), length.clone())
        }
        Shape::Scalar(ty) => ConstValue::Scalar(*ty, 0),
        Shape::Record(key, fields) => ConstValue::Record(
            key.clone(),
            fields
                .iter()
                .map(|(n, s)| (n.clone(), skeleton(s)))
                .collect(),
        ),
        Shape::Array(element, n) => ConstValue::RecordArray(vec![skeleton(element); *n].into()),
    }
}

pub(crate) fn placeholder(ty: ExprType, span: Span) -> Result<ConstValue, Diagnostic> {
    match ty {
        ExprType::Aggregate(v) => Ok(v),
        ExprType::Scalar(t) => Ok(ConstValue::Scalar(t, 0)),
        ExprType::UntypedInt | ExprType::Unknown => Ok(ConstValue::Word(0)),
        ExprType::Tag(key) => Ok(ConstValue::Tag(key, 0)),
        _ => Err(invalid(span, "unsupported constant literal element")),
    }
}

pub(crate) fn member(ty: ExprType, span: Span) -> Result<ConstValue, Diagnostic> {
    match ty {
        ExprType::Bytes => Ok(ConstValue::Bytes([].into())),
        ty => placeholder(ty, span),
    }
}

pub(crate) fn byte_items(value: &ConstValue) -> Option<Vec<u64>> {
    match value {
        ConstValue::Array(ScalarType::U8, words, dims) if dims.len() == 1 => Some(words.to_vec()),
        ConstValue::RecordArray(items) => items
            .iter()
            .map(|item| match item {
                ConstValue::Scalar(ScalarType::U8, bits) => Some(*bits),
                _ => None,
            })
            .collect(),
        _ => None,
    }
}

pub(crate) fn byte_array(bytes: &[u8]) -> ConstValue {
    ConstValue::Array(
        ScalarType::U8,
        bytes.iter().map(|b| u64::from(*b)).collect(),
        vec![bytes.len() as u32],
    )
}

pub(crate) fn expect(target: &ExprType, actual: &ExprType, span: Span) -> Result<(), Diagnostic> {
    if *actual == ExprType::Unknown {
        return Ok(());
    }
    match (target, actual) {
        (ExprType::Scalar(t), a) => crate::const_fn_types::expect_scalar(*t, a, span),
        (ExprType::Tag(tag), ExprType::Aggregate(ConstValue::Record(key, _))) if tag == key => {
            Ok(())
        }
        (ExprType::UntypedInt | ExprType::Tag(_), ExprType::Scalar(ScalarType::Bool)) => {
            Err(invalid(span, "constant scalar type mismatch"))
        }
        (ExprType::UntypedInt | ExprType::Tag(_), a) => {
            crate::const_fn_types::require_scalar(a, span)
        }
        (ExprType::Aggregate(ConstValue::Record(key, _)), ExprType::Tag(tag)) if key == tag => {
            Ok(())
        }
        (ExprType::Aggregate(ConstValue::Record(key, _)), actual)
            if is_enum(key)
                && !matches!(actual, ExprType::Aggregate(ConstValue::Record(k, _)) if k == key) =>
        {
            Err(crate::const_enum_check::mismatch(key, actual, span))
        }
        (ExprType::Aggregate(a), ExprType::Aggregate(b)) => expect_value(a, b, span),
        (ExprType::Aggregate(a), ExprType::Bytes) | (ExprType::Bytes, ExprType::Aggregate(a))
            if byte_items(a).is_some() =>
        {
            Ok(())
        }
        _ if target == actual => Ok(()),
        _ => Err(invalid(span, "constant structural type mismatch")),
    }
}

fn expect_value(target: &ConstValue, actual: &ConstValue, span: Span) -> Result<(), Diagnostic> {
    match (target, actual) {
        (ConstValue::SymbolicArray(a, al), ConstValue::SymbolicArray(b, bl))
            if al.is_none() || bl.is_none() || al == bl =>
        {
            expect_value(a, b, span)
        }
        (
            ConstValue::RecordArray(_) | ConstValue::Array(..),
            ConstValue::SymbolicArray(b, None),
        ) => {
            let a = crate::const_record_reads::elements(target, span)?;
            if a.is_empty() {
                return Err(invalid(span, "empty constant array"));
            }
            for item in &a {
                expect_value(item, b, span)?;
            }
            Ok(())
        }
        (
            ConstValue::SymbolicArray(a, None),
            ConstValue::RecordArray(_) | ConstValue::Array(..),
        ) => {
            let b = crate::const_record_reads::elements(actual, span)?;
            if b.is_empty() {
                return Err(invalid(span, "empty constant array"));
            }
            for item in &b {
                expect_value(a, item, span)?;
            }
            Ok(())
        }
        (ConstValue::Record(a, af), ConstValue::Record(b, bf))
            if (a == b
                || a.starts_with('(') && (b.is_empty() || b.starts_with('('))
                || a.is_empty() && b.starts_with('('))
                && af.len() == bf.len() =>
        {
            for (name, ty) in af.iter() {
                let (_, value) = bf
                    .iter()
                    .find(|(n, _)| n == name)
                    .ok_or_else(|| invalid(span, "unknown constant field"))?;
                expect_value(ty, value, span)?;
            }
            Ok(())
        }
        (
            ConstValue::RecordArray(_) | ConstValue::Array(..),
            ConstValue::RecordArray(_) | ConstValue::Array(..),
        ) => {
            let a = crate::const_record_reads::elements(target, span)?;
            let b = crate::const_record_reads::elements(actual, span)?;
            if a.len() != b.len() {
                return Err(invalid(span, "constant array length mismatch"));
            }
            for (a, b) in a.iter().zip(&b) {
                expect_value(a, b, span)?;
            }
            Ok(())
        }
        (ConstValue::RecordArray(_) | ConstValue::Array(..), ConstValue::Bytes(_))
            if byte_items(target).is_some() =>
        {
            Ok(())
        }
        (ConstValue::Record(key, _), actual) if is_enum(key) => {
            expect(&value_type(target), &value_type(actual), span)
        }
        (
            ConstValue::SymbolicArray(..)
            | ConstValue::Record(..)
            | ConstValue::RecordArray(..)
            | ConstValue::Array(..),
            _,
        ) => Err(invalid(span, "constant structural type mismatch")),
        _ => expect(&value_type(target), &value_type(actual), span),
    }
}

pub(crate) fn literal(
    owner: &Option<Name>,
    fields: &[(Name, ConstExpr)],
    base: Option<&ConstExpr>,
    span: Span,
    layout: &StructLayout,
    locals: &Locals,
    depth: usize,
) -> Result<ExprType, Diagnostic> {
    if let Some(owner) = owner
        && let Some(result) =
            crate::const_enum_check::record(owner, fields, base, span, layout, locals, depth)
    {
        return result;
    }
    let mut seen = std::collections::HashSet::new();
    let mut values = Vec::new();
    for (name, value) in fields {
        if !seen.insert(&name.text) {
            return Err(invalid(name.span, "duplicate constant field"));
        }
        values.push((
            name.text.clone(),
            member(expr(value, layout, locals, depth)?, span)?,
        ));
    }
    let value = ConstValue::Record(String::new(), values.into());
    if let Some(owner) = owner {
        let expected = skeleton(&named(&owner.text, layout, owner.span, 0)?);
        let ConstValue::Record(key, _) = &expected else {
            return Err(invalid(span, "expected a struct type"));
        };
        if is_enum(key) {
            return Err(crate::const_enum_types::not_a_struct(key, owner.span));
        }
        let ConstValue::Record(_, fields) = value else {
            unreachable!()
        };
        let mut fields = fields.to_vec();
        if let Some(base) = base {
            let actual = placeholder(expr(base, layout, locals, depth)?, span)?;
            expect_value(&expected, &actual, span)?;
            let ConstValue::Record(_, inherited) = actual else {
                return Err(invalid(span, "struct update requires a struct value"));
            };
            for (name, value) in inherited.iter() {
                if !fields.iter().any(|(f, _)| f == name) {
                    fields.push((name.clone(), value.clone()));
                }
            }
        }
        let actual = ConstValue::Record(key.clone(), fields.into());
        expect_value(&expected, &actual, span)?;
        Ok(value_type(&expected))
    } else {
        Ok(value_type(&value))
    }
}

pub(crate) fn array(
    values: &[ConstExpr],
    repeat: Option<&ConstExpr>,
    span: Span,
    layout: &StructLayout,
    locals: &Locals,
    depth: usize,
) -> Result<ExprType, Diagnostic> {
    let values = values
        .iter()
        .map(|v| member(expr(v, layout, locals, depth)?, span))
        .collect::<Result<Vec<_>, _>>()?;
    let values = if let Some(repeat) = repeat {
        let ty = expr(repeat, layout, locals, depth)?;
        crate::const_fn_types::expect_scalar(crate::types::ScalarType::U32, &ty, span)?;
        if let Some(length) = crate::const_fn_generic_types::symbolic(repeat, layout) {
            return Ok(ExprType::Aggregate(ConstValue::SymbolicArray(
                std::sync::Arc::new(values[0].clone()),
                length,
            )));
        }
        let n = locals
            .constant(repeat, layout)
            .and_then(|v| v.word())
            .filter(|n| *n > 0 && *n <= 1024)
            .ok_or_else(|| invalid(span, "invalid constant array length"))?;
        if crate::const_fn_array_ops::leaves(&values[0]).saturating_mul(n as usize) > 1024 {
            return Err(invalid(span, "constant array exceeds 1024 scalar leaves"));
        }
        vec![values[0].clone(); n as usize]
    } else {
        values
    };
    Ok(value_type(&crate::const_fn_array_ops::checked_array(
        values, span,
    )?))
}

pub(crate) fn refine(
    target: ExprType,
    actual: ExprType,
    span: Span,
) -> Result<ExprType, Diagnostic> {
    fn value(target: &mut ConstValue, actual: &ConstValue) {
        match (&mut *target, actual) {
            (ConstValue::Record(_, fields), ConstValue::Record(_, values)) => {
                for (name, field) in std::sync::Arc::make_mut(fields) {
                    if let Some((_, actual)) = values.iter().find(|(n, _)| n == name) {
                        value(field, actual);
                    }
                }
            }
            (ConstValue::RecordArray(fields), ConstValue::RecordArray(values)) => {
                for (field, actual) in std::sync::Arc::make_mut(fields)
                    .iter_mut()
                    .zip(values.iter())
                {
                    value(field, actual);
                }
            }
            (ConstValue::SymbolicArray(target, _), ConstValue::SymbolicArray(actual, _)) => {
                value(std::sync::Arc::make_mut(target), actual);
            }
            (ConstValue::Word(_) | ConstValue::Wide(_) | ConstValue::Integer(_), _) => {
                *target = actual.clone()
            }
            _ => {}
        }
    }
    Ok(match target {
        ExprType::UntypedInt if matches!(actual, ExprType::Tag(_)) => ExprType::UntypedInt,
        ExprType::UntypedInt | ExprType::Tag(_) => actual,
        ExprType::Aggregate(mut v) => {
            value(&mut v, &member(actual, span)?);
            ExprType::Aggregate(v)
        }
        other => other,
    })
}

pub(crate) fn assign_value(
    old: &ConstValue,
    value: ConstValue,
    span: Span,
) -> Result<ConstValue, Diagnostic> {
    match (old, value) {
        (ConstValue::Scalar(ty, _), value) => crate::const_fn_scalar::coerce(*ty, value, span),
        (ConstValue::Record(key, fields), ConstValue::Record(actual, values))
            if (key == &actual
                || key.starts_with('(') && actual.is_empty()
                || key.is_empty() && actual.starts_with('('))
                && fields.len() == values.len() =>
        {
            let out = fields
                .iter()
                .map(|(name, old)| {
                    let (_, value) = values
                        .iter()
                        .find(|(n, _)| n == name)
                        .ok_or_else(|| invalid(span, "missing constant field"))?;
                    Ok((name.clone(), assign_value(old, value.clone(), span)?))
                })
                .collect::<Result<Vec<_>, Diagnostic>>()?;
            Ok(ConstValue::Record(key.clone(), out.into()))
        }
        (old @ (ConstValue::Array(..) | ConstValue::RecordArray(_)), ConstValue::Bytes(bytes)) => {
            let items = byte_items(old)
                .ok_or_else(|| invalid(span, "constant structural type mismatch"))?;
            if items.len() != bytes.len() {
                return Err(invalid(span, "constant array length mismatch"));
            }
            Ok(byte_array(&bytes))
        }
        (old @ (ConstValue::Array(..) | ConstValue::RecordArray(_)), value) => {
            let old_values = crate::const_record_reads::elements(old, span)?;
            let values = crate::const_record_reads::elements(&value, span)?;
            if old_values.len() != values.len() {
                return Err(invalid(span, "constant array length mismatch"));
            }
            let values = old_values
                .iter()
                .zip(values)
                .map(|(old, new)| assign_value(old, new, span))
                .collect::<Result<Vec<_>, _>>()?;
            if let ConstValue::Array(ty, _, dims) = old {
                let mut words = Vec::new();
                for value in values {
                    match value {
                        ConstValue::Scalar(_, bits) => words.push(bits),
                        ConstValue::Array(_, bits, _) => words.extend(bits.iter().copied()),
                        _ => return Err(invalid(span, "constant array element type mismatch")),
                    }
                }
                Ok(ConstValue::Array(*ty, words.into(), dims.clone()))
            } else {
                Ok(ConstValue::RecordArray(values.into()))
            }
        }
        (ConstValue::Record(key, fields), ConstValue::Tag(owner, tag)) if key == &owner => {
            Ok(crate::const_enum_types::unit_like(key, fields, tag))
        }
        (ConstValue::Record(key, _), value) if is_enum(key) => {
            Err(crate::const_enum_eval::mismatch(key, &value, span))
        }
        (ConstValue::Record(..), _) => Err(invalid(span, "constant structural type mismatch")),
        (_, value) => Ok(value),
    }
}
