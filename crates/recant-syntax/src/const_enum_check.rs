use crate::const_enum_eval::record_fields;
use crate::const_enum_types::{bare, field_shape, is_enum, owner_key, split, unknown, variant};
use crate::const_expr::{ConstExpr, ConstValue};
use crate::const_fn::invalid;
use crate::const_fn_check::{ExprType, Locals, expr};
use crate::const_fn_records::{expect, shape_type};
use crate::const_record_types::named;
use crate::enums::{Field, VariantFields};
use crate::grammar::Rule;
use crate::structs::StructLayout;
use crate::types::ScalarType;
use recant_ast::ast::Name;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) fn enum_type(
    layout: &StructLayout,
    key: &str,
    span: Span,
) -> Result<ExprType, Diagnostic> {
    Ok(shape_type(&named(key, layout, span, 0)?))
}

pub(crate) fn field_type(
    field: &Field,
    layout: &StructLayout,
    span: Span,
) -> Result<ExprType, Diagnostic> {
    Ok(shape_type(&field_shape(field, layout, span)?))
}

pub(crate) fn bare_variant(layout: &StructLayout, ty: &Name, name: &Name) -> Option<ExprType> {
    let found = variant(layout, &ty.text, &name.text)?;
    Some(if matches!(found.variant.fields, VariantFields::Unit) {
        ExprType::Tag(found.key)
    } else {
        ExprType::UntypedInt
    })
}

pub(crate) fn unit_name(layout: &StructLayout, name: &Name) -> Option<ExprType> {
    let (ty, member) = split(&name.text)?;
    variant(layout, ty, member)
        .filter(|found| matches!(found.variant.fields, VariantFields::Unit))
        .map(|found| ExprType::Tag(found.key))
}

pub(crate) fn call(
    name: &Name,
    args: &[ConstExpr],
    layout: &StructLayout,
    locals: &Locals,
    depth: usize,
) -> Option<Result<ExprType, Diagnostic>> {
    let (owner, member) = split(&name.text)?;
    owner_key(layout, owner)?;
    Some((|| {
        let found =
            variant(layout, owner, member).ok_or_else(|| unknown(owner, member, name.span))?;
        let fields = match &found.variant.fields {
            VariantFields::Tuple(fields) => fields,
            VariantFields::Unit => {
                return Err(invalid(
                    name.span,
                    format!("unit variant `{member}` takes no payload"),
                ));
            }
            VariantFields::Record(_) => {
                return Err(invalid(
                    name.span,
                    format!("record variant `{member}` requires named fields in braces"),
                ));
            }
        };
        if fields.len() != args.len() {
            return Err(invalid(
                name.span,
                format!(
                    "variant `{member}` expects {} payload values, found {}",
                    fields.len(),
                    args.len()
                ),
            ));
        }
        for (field, arg) in fields.iter().zip(args) {
            expect(
                &field_type(field, layout, name.span)?,
                &expr(arg, layout, locals, depth)?,
                name.span,
            )?;
        }
        enum_type(layout, &found.key, name.span)
    })())
}

pub(crate) fn record(
    owner: &Name,
    values: &[(Name, ConstExpr)],
    base: Option<&ConstExpr>,
    span: Span,
    layout: &StructLayout,
    locals: &Locals,
    depth: usize,
) -> Option<Result<ExprType, Diagnostic>> {
    let (ty, member) = split(&owner.text)?;
    owner_key(layout, ty)?;
    Some((|| {
        let found = variant(layout, ty, member).ok_or_else(|| unknown(ty, member, owner.span))?;
        let fields = record_fields(&found.variant.fields, member, owner.span)?;
        if base.is_some() {
            return Err(invalid(span, "an enum variant has no `..base` update"));
        }
        let mut seen = std::collections::HashSet::new();
        for (name, value) in values {
            let field = fields
                .iter()
                .find(|(field, _)| field == &name.text)
                .filter(|_| seen.insert(&name.text))
                .ok_or_else(|| invalid(name.span, "duplicate or unknown variant field"))?;
            expect(
                &field_type(&field.1, layout, span)?,
                &expr(value, layout, locals, depth)?,
                span,
            )?;
        }
        if let Some((missing, _)) = fields.iter().find(|(field, _)| !seen.contains(field)) {
            return Err(invalid(span, format!("missing variant field `{missing}`")));
        }
        enum_type(layout, &found.key, span)
    })())
}

fn enum_key(ty: &ExprType) -> Option<&str> {
    match ty {
        ExprType::Aggregate(ConstValue::Record(key, _)) if is_enum(key) => Some(key),
        _ => None,
    }
}

pub(crate) fn scrutinee(ty: &ExprType) -> Option<&str> {
    enum_key(ty)
}

pub(crate) fn equality(
    op: Rule,
    a: &ExprType,
    b: &ExprType,
    span: Span,
) -> Option<Result<ExprType, Diagnostic>> {
    let (key, other) = match (enum_key(a), enum_key(b)) {
        (Some(key), _) => (key, b),
        (None, Some(key)) => (key, a),
        (None, None) => {
            return match (a, b) {
                (ExprType::Tag(x), ExprType::Tag(y)) if x != y && comparison(op) => {
                    Some(Err(different(x, y, span)))
                }
                _ => None,
            };
        }
    };
    if !matches!(op, Rule::Equal | Rule::NotEqual) {
        return Some(Err(invalid(span, "enum values support only `==` and `!=`")));
    }
    let actual = match other {
        ExprType::Tag(actual) => Some(actual.as_str()),
        ExprType::Unknown => Some(key),
        other => enum_key(other),
    };
    Some(match actual {
        Some(actual) if actual == key => Ok(ExprType::Scalar(ScalarType::Bool)),
        Some(actual) => Err(different(key, actual, span)),
        None => Err(invalid(
            span,
            format!(
                "cannot compare a value of enum `{}` with a non-enum value",
                bare(key)
            ),
        )),
    })
}

pub(crate) fn comparison(op: Rule) -> bool {
    matches!(
        op,
        Rule::Equal
            | Rule::NotEqual
            | Rule::Less
            | Rule::LessEqual
            | Rule::Greater
            | Rule::GreaterEqual
            | Rule::SignedLess
            | Rule::SignedLessEqual
            | Rule::SignedGreater
            | Rule::SignedGreaterEqual
    )
}

pub(crate) fn different(key: &str, actual: &str, span: Span) -> Diagnostic {
    invalid(
        span,
        format!(
            "cannot compare enum `{}` with enum `{}`",
            bare(key),
            bare(actual)
        ),
    )
}

pub(crate) fn mismatch(key: &str, actual: &ExprType, span: Span) -> Diagnostic {
    let found = match actual {
        ExprType::Tag(actual) => Some(actual.as_str()),
        other => enum_key(other),
    };
    match found {
        Some(found) => invalid(
            span,
            format!(
                "mismatched enum types: expected `{}`, found `{}`",
                bare(key),
                bare(found)
            ),
        ),
        None => invalid(
            span,
            format!(
                "expected a value of enum `{}`; a payload variant requires its payload",
                bare(key)
            ),
        ),
    }
}
