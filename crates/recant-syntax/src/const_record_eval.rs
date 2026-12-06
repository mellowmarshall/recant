use crate::const_expr::{ConstExpr, ConstValue};
use crate::const_fn::invalid;
use crate::const_fn_eval::Evaluator;
use crate::const_fn_scalar::{coerce, integer};
use crate::read::Reader;
use crate::structs::{FieldKind, StructLayout};
use crate::type_alias::{Alias, AliasKind};
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

#[derive(Clone)]
enum Shape {
    Scalar(ScalarType),
    Array(Box<Shape>, usize),
    Record(String, Vec<(String, Shape)>),
}

impl Shape {
    fn leaves(&self) -> usize {
        match self {
            Self::Scalar(_) => 1,
            Self::Array(element, len) => element.leaves().saturating_mul(*len),
            Self::Record(_, fields) => fields
                .iter()
                .fold(0usize, |n, (_, s)| n.saturating_add(s.leaves())),
        }
    }

    fn matches(&self, value: &ConstValue) -> bool {
        match (self, value) {
            (Self::Scalar(a), ConstValue::Scalar(b, _)) => a == b,
            (Self::Record(a, _), ConstValue::Record(b, _)) => a == b,
            (Self::Array(element, n), ConstValue::RecordArray(values)) => {
                *n == values.len() && values.iter().all(|v| element.matches(v))
            }
            (Self::Array(_, _), ConstValue::Array(ty, _, dims)) => self
                .scalar_dims()
                .is_some_and(|(t, d)| t == *ty && d == *dims),
            _ => false,
        }
    }

    fn scalar_dims(&self) -> Option<(ScalarType, Vec<u32>)> {
        let mut current = self;
        let mut dims = Vec::new();
        while let Self::Array(element, n) = current {
            dims.push(*n as u32);
            current = element;
        }
        if let Self::Scalar(ty) = current {
            Some((*ty, dims))
        } else {
            None
        }
    }
}

fn named(name: &str, layout: &StructLayout, span: Span, depth: usize) -> Result<Shape, Diagnostic> {
    if depth > 32 {
        return Err(invalid(span, "constant type nesting exceeds 32"));
    }
    if let Some(alias) = layout.aliases.get(name) {
        return shape(&alias.kind, layout, span, depth + 1);
    }
    let key = layout.record_key(name, true).into_owned();
    let def = layout
        .types
        .get(&key)
        .ok_or_else(|| invalid(span, "unknown constant record type"))?;
    if def.variants.is_some() {
        return Err(invalid(span, "constant enum records are unsupported"));
    }
    let fields = def
        .fields
        .iter()
        .map(|f| {
            let value = match &f.kind {
                FieldKind::Scalar(ty) => Shape::Scalar(*ty),
                FieldKind::Struct { type_name } => named(type_name, layout, span, depth + 1)?,
                FieldKind::Array { elem_ty, dims, .. } => {
                    dims.iter().rev().fold(Shape::Scalar(*elem_ty), |s, n| {
                        Shape::Array(Box::new(s), *n as usize)
                    })
                }
                FieldKind::Invalid => return Err(invalid(span, "invalid constant field type")),
            };
            Ok((f.name.clone(), value))
        })
        .collect::<Result<Vec<_>, Diagnostic>>()?;
    Ok(Shape::Record(key, fields))
}

fn shape(
    kind: &AliasKind,
    layout: &StructLayout,
    span: Span,
    depth: usize,
) -> Result<Shape, Diagnostic> {
    if depth > 32 {
        return Err(invalid(span, "constant type nesting exceeds 32"));
    }
    match kind {
        AliasKind::Scalar(rule) => ScalarType::from_rule(*rule)
            .map(Shape::Scalar)
            .ok_or_else(|| invalid(span, "invalid constant scalar type")),
        AliasKind::Named(name, _) => named(name, layout, span, depth + 1),
        AliasKind::Array(element, length) => {
            let mut tokens = Vec::new();
            let node = length.insert(&mut tokens, span);
            let word = Reader::new(&tokens).const_word(&node)?;
            let mut errors = Vec::new();
            let n = crate::structs::resolve_const(&word, layout, &mut errors)
                .ok_or_else(|| invalid(span, "invalid constant array length"))?;
            if n == 0 || n > 1024 {
                return Err(invalid(
                    span,
                    "constant array requires 1..=1024 scalar leaves",
                ));
            }
            let element = shape(element, layout, span, depth + 1)?;
            if element.leaves().saturating_mul(n as usize) > 1024 {
                return Err(invalid(span, "constant array exceeds 1024 scalar leaves"));
            }
            Ok(Shape::Array(Box::new(element), n as usize))
        }
    }
}

impl Evaluator<'_> {
    pub(crate) fn typed_record(
        &mut self,
        alias: &Alias,
        expr: &ConstExpr,
        span: Span,
    ) -> Result<ConstValue, Diagnostic> {
        let shape = shape(&alias.kind, self.layout, span, 0)?;
        if shape.leaves() > 1024 {
            return Err(invalid(span, "constant record exceeds 1024 scalar leaves"));
        }
        self.record_value(&shape, expr, span)
    }

    fn record_value(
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
            (Shape::Record(key, fields), ConstExpr::Record(owner, values, at)) => {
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
                if fields.len() != values.len() {
                    return Err(invalid(*at, "constant record field count mismatch"));
                }
                let mut seen = std::collections::HashSet::new();
                for (name, _) in values {
                    if !seen.insert(&name.text) || !fields.iter().any(|(f, _)| f == &name.text) {
                        return Err(invalid(name.span, "duplicate or unknown constant field"));
                    }
                }
                let mut out = Vec::new();
                for (name, ty) in fields {
                    let value = &values
                        .iter()
                        .find(|(f, _)| &f.text == name)
                        .ok_or_else(|| invalid(*at, "missing constant field"))?
                        .1;
                    out.push((name.clone(), self.record_value(ty, value, *at)?));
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
            (
                Shape::Array(element, len),
                ConstExpr::Comprehension(name, lo, hi, inclusive, mods, value, at),
            ) => {
                let (start, end, ty) = self.range(lo, hi, *inclusive, *at)?;
                let sequence = mods.sequence(start, end, self.stride(mods, *at)?);
                if sequence.count == 0 || sequence.count != *len as i128 {
                    return Err(invalid(*at, "constant comprehension length mismatch"));
                }
                let mut out = Vec::new();
                for index in 0..sequence.count {
                    let cursor = sequence.at(index);
                    self.bind(name, self.cursor(ty, cursor), false)?;
                    out.push(self.record_value(element, value, *at)?);
                    self.locals.remove(&name.text);
                }
                Ok(pack_array(shape, out))
            }
            _ => {
                let value = self.expr(expr)?;
                if shape.matches(&value) {
                    Ok(value)
                } else {
                    Err(invalid(span, "constant structural type mismatch"))
                }
            }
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
