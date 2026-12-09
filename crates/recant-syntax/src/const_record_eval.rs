use crate::const_enum_eval::is_variant_literal;
use crate::const_enum_types::is_enum;
use crate::const_expr::{ConstExpr, ConstValue};
use crate::const_fn::invalid;
use crate::const_fn_eval::Evaluator;
use crate::const_fn_scalar::{coerce, integer};
use crate::const_record_types::{Shape, named, shape};
use crate::type_alias::Alias;
use crate::types::ScalarType;
use recant_ast::ast::Name;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

impl Evaluator<'_> {
    pub(crate) fn coerce_shape(
        &mut self,
        shape: &Shape,
        value: ConstValue,
        span: Span,
    ) -> Result<ConstValue, Diagnostic> {
        if let Shape::Scalar(ty) = shape {
            return coerce(*ty, value, span);
        }
        self.record_value(shape, &ConstExpr::Lit(value), span)
    }

    pub(crate) fn record_literal(
        &mut self,
        owner: &Option<Name>,
        fields: &[(Name, ConstExpr)],
        base: Option<&ConstExpr>,
        span: Span,
    ) -> Result<ConstValue, Diagnostic> {
        if let Some(owner) = owner {
            if let Some(result) = self.variant_record(owner, fields, base, span) {
                return result;
            }
            let shape = named(&owner.text, self.layout, owner.span, 0)?;
            if matches!(&shape, Shape::Record(key, _) if is_enum(key)) {
                return Err(crate::const_enum_types::not_a_struct(
                    &owner.text,
                    owner.span,
                ));
            }
            return self.record_value(
                &shape,
                &ConstExpr::Record(
                    Some(owner.clone()),
                    fields.to_vec(),
                    base.cloned().map(Box::new),
                    span,
                ),
                span,
            );
        }
        let values = fields
            .iter()
            .map(|(name, value)| Ok((name.text.clone(), self.expr(value)?)))
            .collect::<Result<Vec<_>, Diagnostic>>()?;
        Ok(ConstValue::Record(String::new(), values.into()))
    }

    pub(crate) fn typed_record(
        &mut self,
        alias: &Alias,
        expr: &ConstExpr,
        span: Span,
    ) -> Result<ConstValue, Diagnostic> {
        if alias.secret {
            return Err(invalid(span, "secret constant types are unsupported"));
        }
        let shape = shape(&alias.kind, self.layout, span, 0)?;
        if shape.leaves() > 1024 {
            return Err(invalid(span, "constant record exceeds 1024 scalar leaves"));
        }
        self.record_value(&shape, expr, span)
    }

    pub(crate) fn record_value(
        &mut self,
        shape: &Shape,
        expr: &ConstExpr,
        span: Span,
    ) -> Result<ConstValue, Diagnostic> {
        self.step(span)?;
        if let Shape::Scalar(ty) = shape {
            let value = self.expr(expr)?;
            let value = if let ConstValue::Scalar(ScalarType::Word, bits) = value {
                ConstValue::Word(bits as u32)
            } else {
                value
            };
            return coerce(*ty, value, span);
        }
        match (shape, expr) {
            (Shape::Record(key, fields), ConstExpr::Record(owner, values, base, at))
                if !is_enum(key) && !is_variant_literal(expr, self.layout) =>
            {
                if let Some(owner) = owner {
                    let Shape::Record(actual, _) = named(&owner.text, self.layout, owner.span, 0)?
                    else {
                        return Err(invalid(*at, "expected a record type"));
                    };
                    if actual != *key || key.starts_with('(') {
                        return Err(invalid(*at, "constant record type mismatch"));
                    }
                } else if !key.starts_with('(') {
                    return Err(invalid(*at, "tuple initializer requires a tuple type"));
                }
                let mut seen = std::collections::HashSet::new();
                for (name, _) in values {
                    if !seen.insert(&name.text) || !fields.iter().any(|(f, _)| f == &name.text) {
                        return Err(invalid(name.span, "duplicate or unknown constant field"));
                    }
                }
                let inherited = base
                    .as_deref()
                    .map(|base| {
                        let value = self.expr(base)?;
                        self.coerce_record(shape, value, *at)
                    })
                    .transpose()?;
                let mut out = Vec::new();
                for (name, ty) in fields {
                    let value =
                        if let Some((_, value)) = values.iter().find(|(f, _)| &f.text == name) {
                            self.record_value(ty, value, *at)?
                        } else if let Some(ConstValue::Record(_, values)) = &inherited {
                            values
                                .iter()
                                .find(|(f, _)| f == name)
                                .ok_or_else(|| invalid(*at, "missing constant field"))?
                                .1
                                .clone()
                        } else {
                            return Err(invalid(*at, "missing constant field"));
                        };
                    out.push((name.clone(), value));
                }
                Ok(ConstValue::Record(key.clone(), out.into()))
            }
            (Shape::Array(element, len), ConstExpr::Array(values, repeat, at)) => {
                let count = if let Some(repeat) = repeat {
                    integer(&self.expr(repeat)?, *at)?
                } else {
                    values.len() as i128
                };
                if count != *len as i128 {
                    return Err(invalid(*at, "constant array length mismatch"));
                }
                let mut out = Vec::new();
                for i in 0..*len {
                    out.push(self.record_value(
                        element,
                        &values[if repeat.is_some() { 0 } else { i }],
                        *at,
                    )?);
                }
                Ok(pack_array(shape, out))
            }
            (Shape::Array(element, len), ConstExpr::Comprehension(iteration, value)) => {
                let at = iteration.span;
                let items = self.items(iteration)?;
                if items.count() == 0 || items.count() != *len as i128 {
                    return Err(invalid(at, "constant comprehension length mismatch"));
                }
                let mut out = Vec::new();
                for index in 0..items.count() {
                    let bound = self.bind_item(&iteration.pattern, &items.at(index))?;
                    let item = self.record_value(element, value, at);
                    self.unbind(bound);
                    out.push(item?);
                }
                Ok(pack_array(shape, out))
            }
            _ => {
                let value = self.expr(expr)?;
                self.coerce_record(shape, value, span)
            }
        }
    }
    fn coerce_record(
        &mut self,
        shape: &Shape,
        value: ConstValue,
        span: Span,
    ) -> Result<ConstValue, Diagnostic> {
        match (shape, value) {
            (Shape::Record(key, fields), ConstValue::Record(actual, values))
                if (key == &actual || key.starts_with('(') && actual.is_empty())
                    && fields.len() == values.len() =>
            {
                let mut out = Vec::new();
                for (name, ty) in fields {
                    let (_, value) = values
                        .iter()
                        .find(|(n, _)| n == name)
                        .ok_or_else(|| invalid(span, "missing constant field"))?;
                    out.push((
                        name.clone(),
                        self.record_value(ty, &ConstExpr::Lit(value.clone()), span)?,
                    ));
                }
                Ok(ConstValue::Record(key.clone(), out.into()))
            }
            (Shape::Record(key, _), ConstValue::Tag(owner, tag)) if key == &owner => {
                crate::const_enum_types::build(self.layout, key, tag, &[])
                    .ok_or_else(|| invalid(span, "invalid enum value"))
            }
            (Shape::Record(key, _), value) if is_enum(key) => {
                Err(crate::const_enum_eval::mismatch(key, &value, span))
            }
            (
                Shape::Array(element, len),
                value @ (ConstValue::RecordArray(_) | ConstValue::Array(..)),
            ) => {
                let values = crate::const_record_reads::elements(&value, span)?;
                if values.len() != *len {
                    return Err(invalid(span, "constant array length mismatch"));
                }
                let values = values
                    .into_iter()
                    .map(|v| self.record_value(element, &ConstExpr::Lit(v), span))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(pack_array(shape, values))
            }
            (Shape::Array(element, len), ConstValue::Bytes(bytes))
                if **element == Shape::Scalar(ScalarType::U8) =>
            {
                if bytes.len() != *len {
                    return Err(invalid(span, "constant array length mismatch"));
                }
                Ok(crate::const_fn_records::byte_array(&bytes))
            }
            _ => Err(invalid(span, "constant structural type mismatch")),
        }
    }
}

fn pack_array(shape: &Shape, values: Vec<ConstValue>) -> ConstValue {
    if let Some((ty, dims)) = shape.scalar_dims() {
        let mut words = Vec::new();
        for value in values {
            match value {
                ConstValue::Scalar(_, bits) => words.push(bits),
                ConstValue::Array(_, inner, _) => words.extend(inner.iter().copied()),
                _ => unreachable!(),
            }
        }
        ConstValue::Array(ty, words.into(), dims)
    } else {
        ConstValue::RecordArray(values.into())
    }
}
