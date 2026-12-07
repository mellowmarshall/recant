use crate::const_enum_types::{
    bare, build, field_shape, is_enum, owner_key, pack, split, unit_like, unknown, variant,
};
use crate::const_expr::{ConstExpr, ConstValue};
use crate::const_fn::invalid;
use crate::const_fn_eval::Evaluator;
use crate::enums::{Field, VariantFields};
use crate::grammar::Rule;
use crate::structs::StructLayout;
use crate::types::ScalarType;
use recant_ast::ast::Name;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

impl Evaluator<'_> {
    pub(crate) fn unit_variant(&self, ty: &Name, name: &Name) -> Option<ConstValue> {
        let found = variant(self.layout, &ty.text, &name.text)?;
        matches!(found.variant.fields, VariantFields::Unit)
            .then(|| ConstValue::Tag(found.key, found.tag))
    }

    pub(crate) fn unit_name(&self, name: &Name) -> Option<ConstValue> {
        let (ty, member) = split(&name.text)?;
        variant(self.layout, ty, member)
            .filter(|found| matches!(found.variant.fields, VariantFields::Unit))
            .map(|found| ConstValue::Tag(found.key, found.tag))
    }

    pub(crate) fn variant_call(
        &mut self,
        name: &Name,
        args: &[ConstExpr],
    ) -> Option<Result<ConstValue, Diagnostic>> {
        let layout = self.layout;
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
            let mut words = Vec::new();
            for (field, arg) in fields.iter().zip(args) {
                self.payload(field, arg, &mut words, name.span)?;
            }
            build(layout, &found.key, found.tag, &words)
                .ok_or_else(|| invalid(name.span, "invalid enum payload"))
        })())
    }

    pub(crate) fn variant_record(
        &mut self,
        owner: &Name,
        values: &[(Name, ConstExpr)],
        base: Option<&ConstExpr>,
        span: Span,
    ) -> Option<Result<ConstValue, Diagnostic>> {
        let layout = self.layout;
        let (ty, member) = split(&owner.text)?;
        owner_key(layout, ty)?;
        Some((|| {
            let found =
                variant(layout, ty, member).ok_or_else(|| unknown(ty, member, owner.span))?;
            let fields = record_fields(&found.variant.fields, member, owner.span)?;
            if base.is_some() {
                return Err(invalid(span, "an enum variant has no `..base` update"));
            }
            let mut words = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for (name, value) in values {
                let field = fields
                    .iter()
                    .find(|(field, _)| field == &name.text)
                    .filter(|_| seen.insert(&name.text))
                    .ok_or_else(|| invalid(name.span, "duplicate or unknown variant field"))?;
                self.payload(&field.1, value, &mut words, span)?;
            }
            if let Some((missing, _)) = fields.iter().find(|(field, _)| !seen.contains(field)) {
                return Err(invalid(span, format!("missing variant field `{missing}`")));
            }
            build(layout, &found.key, found.tag, &words)
                .ok_or_else(|| invalid(span, "invalid enum payload"))
        })())
    }

    fn payload(
        &mut self,
        field: &Field,
        value: &ConstExpr,
        words: &mut Vec<u32>,
        span: Span,
    ) -> Result<(), Diagnostic> {
        let shape = field_shape(field, self.layout, span)?;
        let value = self.record_value(&shape, value, span)?;
        let mut packed = Vec::new();
        if !pack(&value, &mut packed) {
            return Err(invalid(span, "invalid enum payload"));
        }
        let end = field.offset + packed.len();
        if words.len() < end {
            words.resize(end, 0);
        }
        words[field.offset..end].copy_from_slice(&packed);
        Ok(())
    }
}

pub(crate) fn record_fields<'a>(
    fields: &'a VariantFields,
    member: &str,
    span: Span,
) -> Result<&'a [(String, Field)], Diagnostic> {
    match fields {
        VariantFields::Record(fields) => Ok(fields),
        VariantFields::Unit => Err(invalid(
            span,
            format!("unit variant `{member}` takes no fields"),
        )),
        VariantFields::Tuple(_) => Err(invalid(
            span,
            format!("tuple variant `{member}` requires its payload in parentheses"),
        )),
    }
}

pub(crate) fn is_variant_literal(expr: &ConstExpr, layout: &StructLayout) -> bool {
    matches!(expr, ConstExpr::Record(Some(owner), ..)
        if split(&owner.text).is_some_and(|(ty, _)| owner_key(layout, ty).is_some()))
}

pub(crate) fn mismatch(key: &str, value: &ConstValue, span: Span) -> Diagnostic {
    match value {
        ConstValue::Record(actual, _) | ConstValue::Tag(actual, _) if is_enum(actual) => invalid(
            span,
            format!(
                "mismatched enum types: expected `{}`, found `{}`",
                bare(key),
                bare(actual)
            ),
        ),
        _ => invalid(
            span,
            format!(
                "expected a value of enum `{}`; a payload variant requires its payload",
                bare(key)
            ),
        ),
    }
}

pub(crate) fn equal(
    op: Rule,
    a: &ConstValue,
    b: &ConstValue,
    span: Span,
) -> Option<Result<ConstValue, Diagnostic>> {
    let value = |v: &ConstValue| matches!(v, ConstValue::Record(key, _) if is_enum(key));
    if !value(a) && !value(b) {
        return match (a, b) {
            (ConstValue::Tag(x, _), ConstValue::Tag(y, _))
                if x != y && crate::const_enum_check::comparison(op) =>
            {
                Some(Err(crate::const_enum_check::different(x, y, span)))
            }
            _ => None,
        };
    }
    if !matches!(op, Rule::Equal | Rule::NotEqual) {
        return Some(Err(invalid(span, "enum values support only `==` and `!=`")));
    }
    let same = match (a, b) {
        (ConstValue::Record(x, _), ConstValue::Record(y, _)) if x == y => a == b,
        (record @ ConstValue::Record(key, fields), ConstValue::Tag(owner, tag))
        | (ConstValue::Tag(owner, tag), record @ ConstValue::Record(key, fields))
            if key == owner =>
        {
            *record == unit_like(key, fields, *tag)
        }
        (ConstValue::Record(key, _), other) | (other, ConstValue::Record(key, _))
            if is_enum(key) =>
        {
            return Some(Err(compare(key, other, span)));
        }
        _ => return None,
    };
    Some(Ok(ConstValue::Scalar(
        ScalarType::Bool,
        u64::from(same == (op == Rule::Equal)),
    )))
}

fn compare(key: &str, other: &ConstValue, span: Span) -> Diagnostic {
    match other {
        ConstValue::Record(actual, _) | ConstValue::Tag(actual, _) if is_enum(actual) => {
            crate::const_enum_check::different(key, actual, span)
        }
        _ => invalid(
            span,
            format!(
                "cannot compare a value of enum `{}` with a non-enum value",
                bare(key)
            ),
        ),
    }
}
