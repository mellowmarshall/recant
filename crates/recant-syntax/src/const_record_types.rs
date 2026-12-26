use crate::const_fn::invalid;
use crate::read::Reader;
use crate::structs::{FieldKind, StructLayout};
use crate::type_alias::AliasKind;
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    Scalar(ScalarType),
    SymbolicArray(Box<Shape>, Option<String>),
    Array(Box<Shape>, usize),
    Record(String, Vec<(String, Shape)>),
}

impl Shape {
    pub(crate) fn leaves(&self) -> usize {
        match self {
            Self::Scalar(_) => 1,
            Self::SymbolicArray(element, _) => element.leaves(),
            Self::Array(element, len) => element.leaves().saturating_mul(*len),
            Self::Record(_, fields) => fields
                .iter()
                .fold(0usize, |n, (_, s)| n.saturating_add(s.leaves())),
        }
    }

    pub(crate) fn scalar_dims(&self) -> Option<(ScalarType, Vec<u32>)> {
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

pub(crate) fn named(
    name: &str,
    layout: &StructLayout,
    span: Span,
    depth: usize,
) -> Result<Shape, Diagnostic> {
    if depth > 32 {
        return Err(invalid(span, "constant type nesting exceeds 32"));
    }
    if let Some((element, _)) = crate::record_arrays::parts(name) {
        let len = crate::record_arrays::length(layout, name, span, &mut Vec::new())
            .ok_or_else(|| invalid(span, "invalid constant record array length"))?;
        return Ok(Shape::Array(
            Box::new(named(element, layout, span, depth + 1)?),
            len as usize,
        ));
    }
    if let Some(fields) = layout.generic_records.get(name) {
        let fields = fields
            .iter()
            .map(|(name, alias)| {
                if alias.secret {
                    return Err(invalid(span, "secret constant fields are unsupported"));
                }
                Ok((name.clone(), shape(&alias.kind, layout, span, depth + 1)?))
            })
            .collect::<Result<Vec<_>, Diagnostic>>()?;
        return Ok(Shape::Record(name.to_owned(), fields));
    }
    if let Some(alias) = layout.aliases.get(name) {
        if alias.secret {
            return Err(invalid(span, "secret constant types are unsupported"));
        }
        return shape(&alias.kind, layout, span, depth + 1);
    }
    if name.starts_with('(') && !layout.generic_consts.is_empty() {
        return crate::const_fn_generic_types::tuple_shape(name, layout, span, depth);
    }
    if name.starts_with('(') && !layout.tuple_keys.contains_key(name) {
        let mut resolved = layout.clone();
        let mut errors = Vec::new();
        crate::tuples::ensure(
            &mut resolved,
            &recant_ast::ast::Name {
                text: name.into(),
                span,
            },
            &mut errors,
        );
        if let Some(error) = errors.into_iter().next() {
            return Err(invalid(error.span, error.message));
        }
        return named(name, &resolved, span, depth + 1);
    }
    let key = layout.record_key(name, true).into_owned();
    let def = layout
        .types
        .get(&key)
        .ok_or_else(|| invalid(span, "unknown constant record type"))?;
    let fields = def
        .fields
        .iter()
        .map(|f| {
            if f.secret {
                return Err(invalid(span, "secret constant fields are unsupported"));
            }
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

pub(crate) fn shape(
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
            if let Some(length) = crate::const_fn_generic_types::symbolic(
                &Reader::new(&tokens).const_expr(&node)?,
                layout,
            ) {
                return Ok(Shape::SymbolicArray(
                    Box::new(shape(element, layout, span, depth + 1)?),
                    length,
                ));
            }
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
        AliasKind::Simd(..) => Err(invalid(
            span,
            "simd types are not supported in const values",
        )),
    }
}
