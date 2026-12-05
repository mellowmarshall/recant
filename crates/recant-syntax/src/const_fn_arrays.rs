use crate::const_expr::{ConstExpr, ConstValue};
use crate::const_fn::invalid;
use crate::const_fn_eval::Evaluator;
use crate::const_fn_scalar::{coerce, integer, parts, scalar_type};
use crate::read::Reader;
use crate::structs::ConstWord;
use crate::type_alias::{Alias, AliasKind};
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

impl ConstExpr {
    pub(crate) fn is_closed(&self, layout: &crate::structs::StructLayout) -> bool {
        match self {
            Self::Name(name) => {
                layout.consts.contains_key(&name.text)
                    || layout.const_exprs.contains_key(&name.text)
            }
            Self::Record(_, fields, _) => fields.iter().all(|(_, e)| e.is_closed(layout)),
            Self::Field(e, _) => e.is_closed(layout),
            Self::Call(_, args) => args.iter().all(|e| e.is_closed(layout)),
            Self::NotConst(..) => false,
            Self::Typed(_, e, _)
            | Self::Cast(_, e, _)
            | Self::Unary(_, _, e)
            | Self::ByteLength(e, _) => e.is_closed(layout),
            Self::Bin(_, _, a, b) | Self::ByteIndex(a, b, _) => {
                a.is_closed(layout) && b.is_closed(layout)
            }
            Self::ArrayLength(_, indices, _) => indices.iter().all(|e| e.is_closed(layout)),
            Self::Array(..) | Self::Comprehension(..) => false,
            _ => true,
        }
    }

    pub(crate) fn needs_evaluator(&self) -> bool {
        match self {
            Self::Call(..)
            | Self::Comprehension(..)
            | Self::Record(..)
            | Self::Field(..)
            | Self::ArrayLength(..) => true,
            Self::Typed(_, inner, _)
            | Self::Cast(_, inner, _)
            | Self::Unary(_, _, inner)
            | Self::ByteLength(inner, _) => inner.needs_evaluator(),
            Self::Array(values, repeat, _) => values
                .iter()
                .chain(repeat.as_deref())
                .any(Self::needs_evaluator),
            Self::Bin(_, _, a, b) | Self::ByteIndex(a, b, _) => {
                a.needs_evaluator() || b.needs_evaluator()
            }
            _ => false,
        }
    }
}

impl Evaluator<'_> {
    pub(crate) fn typed(
        &mut self,
        alias: &Alias,
        expr: &ConstExpr,
        span: Span,
    ) -> Result<ConstValue, Diagnostic> {
        if crate::const_records::contains_record(alias, self.layout) {
            return self.typed_record(alias, expr, span);
        }
        let mut kind = &alias.kind;
        let mut dims = Vec::new();
        loop {
            match kind {
                AliasKind::Named(name, _) => {
                    kind = &self
                        .layout
                        .aliases
                        .get(name)
                        .ok_or_else(|| invalid(span, "unknown constant type"))?
                        .kind;
                }
                AliasKind::Array(element, length) => {
                    let mut tokens = Vec::new();
                    let node = length.insert(&mut tokens, span);
                    let word = Reader::new(&tokens).const_word(&node)?;
                    let expr = match word {
                        ConstWord::Lit(v, _) => ConstExpr::Lit(ConstValue::Word(v)),
                        ConstWord::Ident(n) => ConstExpr::Name(n),
                        ConstWord::Expr(e, _) => e,
                        _ => return Err(invalid(span, "invalid constant dimension")),
                    };
                    let size = integer(&self.expr(&expr)?, span)?;
                    if !(1..=1024).contains(&size) {
                        return Err(invalid(span, "constant array axis must be in 1..=1024"));
                    }
                    dims.push(size as u32);
                    if dims
                        .iter()
                        .try_fold(1u32, |a, b| a.checked_mul(*b))
                        .is_none_or(|n| n > 1024)
                    {
                        return Err(invalid(span, "constant array exceeds 1024 elements"));
                    }
                    kind = element;
                }
                AliasKind::Scalar(_) => break,
            }
        }
        let ty = scalar_type(
            &Alias {
                kind: kind.clone(),
                secret: alias.secret,
            },
            self.layout,
            span,
        )?;
        if dims.is_empty() {
            return coerce(ty, self.expr(expr)?, span);
        }
        let mut words = Vec::new();
        self.flatten(ty, expr, &dims, span, &mut words)?;
        Ok(ConstValue::Array(ty, words.into(), dims))
    }

    fn flatten(
        &mut self,
        ty: ScalarType,
        expr: &ConstExpr,
        dims: &[u32],
        span: Span,
        words: &mut Vec<u64>,
    ) -> Result<(), Diagnostic> {
        if dims.is_empty() {
            self.step(span)?;
            let value = coerce(ty, self.expr(expr)?, span)?;
            words.push(parts(&value, span)?.1);
            return Ok(());
        }
        match expr {
            ConstExpr::Comprehension(name, lo, hi, inclusive, mods, value, at) => {
                let (start, end, cursor_ty) = self.range(lo, hi, *inclusive, *at)?;
                let sequence = mods.sequence(start, end, self.stride(mods, *at)?);
                let count = sequence.count;
                if count <= 0 || count > 1024 || count != i128::from(dims[0]) {
                    return Err(invalid(
                        *at,
                        "comprehension must be nonempty, match its axis, and have at most 1024 elements",
                    ));
                }
                for index in 0..sequence.count {
                    let cursor = sequence.at(index);
                    self.step(*at)?;
                    self.bind(name, self.cursor(cursor_ty, cursor), false)?;
                    self.flatten(ty, value, &dims[1..], *at, words)?;
                    self.locals.remove(&name.text);
                }
            }
            ConstExpr::Array(values, repeat, at) => {
                let count = if let Some(repeat) = repeat {
                    integer(&self.expr(repeat)?, *at)?
                } else {
                    values.len() as i128
                };
                if count != i128::from(dims[0]) {
                    return Err(invalid(*at, "constant array axis length mismatch"));
                }
                for i in 0..count as usize {
                    self.step(*at)?;
                    self.flatten(
                        ty,
                        &values[if repeat.is_some() { 0 } else { i }],
                        &dims[1..],
                        *at,
                        words,
                    )?;
                }
            }
            _ => return Err(invalid(span, "expected constant array initializer")),
        }
        Ok(())
    }
}
