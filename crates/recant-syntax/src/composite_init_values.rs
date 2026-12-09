use crate::composite_init::{Shape, mismatch};
use crate::const_expr::ConstValue;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::read::{Reader, kids};
use crate::read_expr::Value;
use crate::types::ExprType;
use recant_ast::ast::{Expr, MemOp, Name};
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

impl Reader<'_> {
    pub(crate) fn init_values(&self, shape: &Shape, node: &Cst) -> Result<Vec<Value>, Diagnostic> {
        let node = if node.rule == Rule::ConstArrayValue {
            &node.kids[0]
        } else {
            node
        };
        let span = self.span(node);
        match (shape, node.rule) {
            (Shape::Scalar(leaf, _), Rule::Expression) => {
                if let Ok(expr) = self.const_expr(node)
                    && literal_number(&expr)
                {
                    let locals = self.locals.borrow();
                    let value =
                        crate::const_fn_eval::Evaluator::new(&locals.structs).expr(&expr)?;
                    let ConstValue::Scalar(ty, bits) =
                        crate::const_fn_scalar::coerce(leaf.ty, value, span)?
                    else {
                        unreachable!()
                    };
                    return Ok(vec![crate::const_array_lut::scalar(ty, bits, span)]);
                }
                Ok(vec![self.read_value_atoms(
                    node,
                    leaf.ty.is_wide().then_some(leaf.ty),
                    &|atom| {
                        if atom.rule != Rule::Place {
                            return None;
                        }
                        let path = self.place(atom).ok()?;
                        let [name] = path.as_slice() else {
                            return None;
                        };
                        matches!(name.text.as_str(), "true" | "false").then(|| {
                            crate::const_array_lut::scalar(
                                crate::types::ScalarType::Bool,
                                u64::from(name.text == "true"),
                                self.span(atom),
                            )
                        })
                    },
                )?])
            }
            (Shape::Record(ty, _), Rule::Expression | Rule::ConstRecordLiteral)
                if crate::const_enum_types::is_enum(ty) =>
            {
                if node.rule == Rule::Expression
                    && let Some(selection) = self.composite_selection(node, true)?
                {
                    return self.init_constants(shape, &selection.values, &selection.index, span);
                }
                let expr = self.const_value_expr(node)?;
                let value = {
                    let locals = self.locals.borrow();
                    let target = crate::const_record_types::named(ty, &locals.structs, span, 0)?;
                    crate::const_fn_eval::Evaluator::new(&locals.structs)
                        .record_value(&target, &expr, span)
                };
                let value = match value {
                    Ok(value) => value,
                    Err(_) if expr.is_place() => {
                        let source = self.init_shape(node)?;
                        return self.init_copy(shape, &source, span);
                    }
                    Err(error) => return Err(error),
                };
                self.init_constants(shape, &[value], &crate::wide64::lit(0, span), span)
            }
            (Shape::Record(ty, fields), Rule::ConstRecordLiteral | Rule::ConstTupleLiteral) => {
                if !kids(node, Rule::ConstRecordUpdate).is_empty()
                    || kids(node, Rule::ConstRecordField)
                        .iter()
                        .any(|field| field.end == field.start + 1)
                {
                    let expr = self.const_value_expr(node)?;
                    let locals = self.locals.borrow();
                    let value =
                        crate::const_fn_eval::Evaluator::new(&locals.structs).expr(&expr)?;
                    return self.init_constants(
                        shape,
                        &[value],
                        &crate::wide64::lit(0, span),
                        span,
                    );
                }
                let tuple = node.rule == Rule::ConstTupleLiteral;
                if tuple != ty.starts_with('(') {
                    return Err(mismatch(span));
                }
                if !tuple {
                    let name = self.name(kids(node, Rule::Identifier)[0])?;
                    if self
                        .locals
                        .borrow()
                        .structs
                        .record_key(&name.text, false)
                        .as_ref()
                        != ty
                    {
                        return Err(mismatch(span));
                    }
                }
                let values = if tuple {
                    kids(node, Rule::ConstArrayValue)
                        .into_iter()
                        .enumerate()
                        .map(|(i, v)| Ok((i.to_string(), v)))
                        .collect::<Result<Vec<_>, Diagnostic>>()?
                } else {
                    kids(node, Rule::ConstRecordField)
                        .into_iter()
                        .map(|field| {
                            Ok((
                                self.name(kids(field, Rule::Identifier)[0])?.text,
                                kids(field, Rule::ConstArrayValue)[0],
                            ))
                        })
                        .collect::<Result<Vec<_>, Diagnostic>>()?
                };
                if values.len() != fields.len()
                    || values
                        .iter()
                        .enumerate()
                        .any(|(i, (name, _))| values[..i].iter().any(|(other, _)| other == name))
                {
                    return Err(mismatch(span));
                }
                let mut out = Vec::new();
                for (name, child) in fields {
                    let value = values
                        .iter()
                        .find(|(n, _)| n == name)
                        .ok_or_else(|| mismatch(span))?
                        .1;
                    out.extend(self.init_values(child, value)?);
                }
                Ok(out)
            }
            (Shape::Array(elements), Rule::ConstArrayLiteral) => {
                let values = kids(node, Rule::ConstArrayValue);
                let repeat = kids(node, Rule::Expression);
                if !kids(node, Rule::ConstComprehension).is_empty() {
                    return Err(mismatch(span));
                }
                if let Some(count) = repeat.first() {
                    let expr = self.const_expr(count)?;
                    let count = crate::const_word::evaluate(
                        &expr,
                        self.span(count),
                        &self.locals.borrow().structs,
                        &mut Vec::new(),
                    )
                    .ok_or_else(|| mismatch(span))?;
                    if count as usize != elements.len() || values.len() != 1 {
                        return Err(mismatch(span));
                    }
                } else if values.len() != elements.len() {
                    return Err(mismatch(span));
                }
                let mut out = Vec::new();
                for (i, child) in elements.iter().enumerate() {
                    out.extend(
                        self.init_values(child, values[if repeat.is_empty() { i } else { 0 }])?,
                    );
                }
                Ok(out)
            }
            (_, Rule::Expression) => {
                if let Some(selection) = self.composite_selection(node, true)? {
                    self.init_constants(shape, &selection.values, &selection.index, span)
                } else {
                    let source = self.init_shape(node)?;
                    self.init_copy(shape, &source, span)
                }
            }
            _ => Err(mismatch(span)),
        }
    }

    fn init_constants(
        &self,
        shape: &Shape,
        values: &[ConstValue],
        index: &Expr,
        span: Span,
    ) -> Result<Vec<Value>, Diagnostic> {
        match shape {
            Shape::Scalar(leaf, _) => {
                let words = values
                    .iter()
                    .map(|v| match v {
                        ConstValue::Scalar(ty, bits) if *ty == leaf.ty => Ok(*bits),
                        _ => Err(mismatch(span)),
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(vec![self.const_lookup(
                    leaf.ty,
                    &words,
                    index.clone(),
                    span,
                )?])
            }
            Shape::Record(ty, fields) => {
                if values
                    .iter()
                    .any(|v| !matches!(v, ConstValue::Record(name, _) if name == ty))
                {
                    return Err(mismatch(span));
                }
                let mut out = Vec::new();
                for (name, child) in fields {
                    let field = Name {
                        text: name.clone(),
                        span,
                    };
                    let values = values
                        .iter()
                        .map(|v| crate::const_records::leaf(v, &field))
                        .collect::<Result<Vec<_>, _>>()?;
                    out.extend(self.init_constants(child, &values, index, span)?);
                }
                Ok(out)
            }
            Shape::Array(elements) => {
                let arrays = values
                    .iter()
                    .map(|v| crate::const_record_reads::elements(v, span))
                    .collect::<Result<Vec<_>, _>>()?;
                if arrays.iter().any(|a| a.len() != elements.len()) {
                    return Err(mismatch(span));
                }
                let mut out = Vec::new();
                for (i, child) in elements.iter().enumerate() {
                    let values = arrays.iter().map(|a| a[i].clone()).collect::<Vec<_>>();
                    out.extend(self.init_constants(child, &values, index, span)?);
                }
                Ok(out)
            }
        }
    }

    fn init_copy(
        &self,
        target: &Shape,
        source: &Shape,
        span: Span,
    ) -> Result<Vec<Value>, Diagnostic> {
        match (target, source) {
            (Shape::Scalar(a, _), Shape::Scalar(b, index)) if a.ty == b.ty => {
                let taint = {
                    let locals = self.locals.borrow();
                    locals.is_secret(&b.words[0].text).then(|| Name {
                        text: locals.shown(&b.words[0].text),
                        span: b.words[0].span,
                    })
                };
                let words = if let Some(index) = index {
                    let words = self.bulk_scratch(b, span);
                    self.array_reads
                        .borrow_mut()
                        .extend(crate::bulk_ops::access(
                            MemOp::Xor,
                            &words,
                            b,
                            index.clone(),
                            span,
                        )?);
                    words
                } else {
                    b.words.clone()
                };
                let mut words = words.iter().map(crate::wide64::var).collect::<Vec<_>>();
                Ok(vec![if b.ty.is_wide() {
                    Value::wide(words.try_into().expect("wide lanes"), b.ty, taint, false)
                } else {
                    Value::word(words.remove(0), ExprType::Known(b.ty), taint)
                }])
            }
            (Shape::Record(a, fields), Shape::Record(b, sources))
                if a == b && fields.len() == sources.len() =>
            {
                let mut out = Vec::new();
                for ((_, a), (_, b)) in fields.iter().zip(sources) {
                    out.extend(self.init_copy(a, b, span)?);
                }
                Ok(out)
            }
            (Shape::Array(a), Shape::Array(b)) if a.len() == b.len() => {
                let mut out = Vec::new();
                for (a, b) in a.iter().zip(b) {
                    out.extend(self.init_copy(a, b, span)?);
                }
                Ok(out)
            }
            _ => Err(mismatch(span)),
        }
    }
}

impl crate::const_expr::ConstExpr {
    fn is_place(&self) -> bool {
        match self {
            Self::Name(_) => true,
            Self::Field(value, _) | Self::ByteIndex(value, _, _) => value.is_place(),
            _ => false,
        }
    }
}

fn literal_number(expr: &crate::const_expr::ConstExpr) -> bool {
    use crate::const_expr::ConstExpr;
    match expr {
        ConstExpr::Lit(ConstValue::Word(_) | ConstValue::Wide(_)) => true,
        ConstExpr::Unary(Rule::Minus, _, inner) => literal_number(inner),
        _ => false,
    }
}
