use crate::const_expr::{ConstExpr, ConstValue};
use crate::const_fn::{MAX_CONST_STEPS, Statement, invalid};
use crate::const_fn_scalar::{self as scalar, coerce, integer, parts};
use crate::structs::StructLayout;
use crate::types::ScalarType;
use recant_ast::ast::Name;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};

pub(crate) enum Control {
    Next,
    Break,
    Continue,
    Return(ConstValue),
}

pub(crate) struct Evaluator<'a> {
    pub(crate) layout: &'a StructLayout,
    pub(crate) locals: HashMap<String, (ConstValue, bool)>,
    pub(crate) type_calls: HashSet<String>,
    pub(crate) type_probe: bool,
    pub(crate) steps: usize,
    pub(crate) depth: usize,
    pub(crate) nesting: usize,
    pub(crate) resolving: HashSet<String>,
}

impl<'a> Evaluator<'a> {
    pub(crate) fn new(layout: &'a StructLayout) -> Self {
        Self {
            layout,
            locals: HashMap::new(),
            type_calls: HashSet::new(),
            type_probe: false,
            steps: 0,
            depth: 0,
            nesting: 0,
            resolving: HashSet::new(),
        }
    }

    pub(crate) fn step(&mut self, span: Span) -> Result<(), Diagnostic> {
        self.steps += 1;
        if self.steps > MAX_CONST_STEPS {
            Err(invalid(span, "MAX_CONST_STEPS (100000) exceeded"))
        } else {
            Ok(())
        }
    }

    pub(crate) fn bind(
        &mut self,
        name: &Name,
        value: ConstValue,
        mutable: bool,
    ) -> Result<(), Diagnostic> {
        if name.text == "m" || self.locals.contains_key(&name.text) {
            return Err(invalid(name.span, "duplicate or shadowed constant binding"));
        }
        self.locals.insert(name.text.clone(), (value, mutable));
        Ok(())
    }

    pub(crate) fn expr(&mut self, expr: &ConstExpr) -> Result<ConstValue, Diagnostic> {
        if self.nesting >= crate::engine::MAX_DEPTH {
            return Err(invalid(
                Span::default(),
                "MAX_DEPTH exceeded in constant expression",
            ));
        }
        self.nesting += 1;
        let value = self.inner(expr);
        self.nesting -= 1;
        value
    }

    fn inner(&mut self, expr: &ConstExpr) -> Result<ConstValue, Diagnostic> {
        use ConstExpr::*;
        match expr {
            Branch(branch) => self.value_branch(branch),
            Field(value, name) => {
                let value = self.expr(value).map_err(|mut error| {
                    error.span = error.span.to(name.span);
                    error
                })?;
                crate::const_records::field(&value, name)
            }
            Record(owner, fields, base, span) => {
                self.record_literal(owner, fields, base.as_deref(), *span)
            }
            Lit(value) => Ok(value.clone()),
            Boolean(name, value) => {
                if self.locals.contains_key(&name.text)
                    || self.layout.consts.contains_key(&name.text)
                    || self.layout.const_exprs.contains_key(&name.text)
                {
                    self.name(name)
                } else {
                    Ok(ConstValue::Scalar(ScalarType::Bool, u64::from(*value)))
                }
            }
            Name(name) => self.name(name),
            Call(name, const_args, args) => self.call(name, const_args.as_deref(), args),
            Unary(op, span, a) => scalar::unary(*op, self.expr(a)?, *span),
            Bin(op, span, a, b) => {
                let a = self.expr(a)?;
                let b = self.expr(b)?;
                scalar::binary(*op, a, b, *span)
            }
            Cast(ty, expr, span) => {
                let value = self.cast_operand(expr)?;
                let (source, bits) = parts(&value, *span)?;
                let source = source.unwrap_or(match value {
                    ConstValue::Integer(_) => ScalarType::I64,
                    ConstValue::Wide(_) => ScalarType::U64,
                    _ => ScalarType::Word,
                });
                Ok(ConstValue::Scalar(
                    *ty,
                    crate::casts::convert_bits(bits, source, *ty),
                ))
            }
            Typed(ty, value, span) => self.typed(ty, value, *span),
            Array(values, repeat, span) => self.array_literal(values, repeat.as_deref(), *span),
            Comprehension(..) => self.comprehension(expr),
            ByteIndex(array, index, span) => {
                let array = self.expr(array)?;
                let index = usize::try_from(integer(&self.expr(index)?, *span)?)
                    .map_err(|_| invalid(*span, "constant index out of bounds"))?;
                match array {
                    ConstValue::Array(ty, words, dims) if index < dims[0] as usize => {
                        let stride = words.len() / dims[0] as usize;
                        let start = index * stride;
                        Ok(if dims.len() == 1 {
                            ConstValue::Scalar(ty, words[start])
                        } else {
                            ConstValue::Array(
                                ty,
                                words[start..start + stride].into(),
                                dims[1..].to_vec(),
                            )
                        })
                    }
                    ConstValue::RecordArray(values) if index < values.len() => {
                        Ok(values[index].clone())
                    }
                    ConstValue::Bytes(bytes) if index < bytes.len() => {
                        Ok(ConstValue::Word(u32::from(bytes[index])))
                    }
                    _ => Err(invalid(*span, "constant index out of bounds")),
                }
            }
            ByteLength(value, span) => match self.expr(value)? {
                ConstValue::RecordArray(values) => Ok(ConstValue::Word(values.len() as u32)),
                ConstValue::Bytes(bytes) => Ok(ConstValue::Word(bytes.len() as u32)),
                ConstValue::Array(_, _, dims) => Ok(ConstValue::Word(dims[0])),
                _ => Err(invalid(*span, "len requires a constant array")),
            },
            ArrayLength(path, indices, span) => {
                if self.locals.contains_key(&path[0].text)
                    || self.layout.const_exprs.contains_key(&path[0].text)
                    || self.layout.consts.contains_key(&path[0].text)
                {
                    let mut value = self.name(&path[0])?;
                    for field in &path[1..] {
                        value = crate::const_records::field(&value, field)?;
                    }
                    for index in indices {
                        value = self.expr(&ByteIndex(
                            Box::new(Lit(value)),
                            Box::new(index.clone()),
                            *span,
                        ))?;
                    }
                    return match value {
                        ConstValue::Array(_, _, dims) => Ok(ConstValue::Word(dims[0])),
                        ConstValue::RecordArray(values) => {
                            Ok(ConstValue::Word(values.len() as u32))
                        }
                        ConstValue::Bytes(bytes) => Ok(ConstValue::Word(bytes.len() as u32)),
                        _ => Err(invalid(*span, "len requires a constant array")),
                    };
                }
                let mut errors = Vec::new();
                crate::array_len::evaluate(self.layout, path, indices.len(), *span, &mut errors)
                    .ok_or_else(|| {
                        errors
                            .into_iter()
                            .next()
                            .unwrap_or_else(|| invalid(*span, "invalid constant length"))
                    })
            }
            Variant(ty, name)
                if !self.layout.consts.contains_key(&format!(
                    "{}::{}",
                    crate::const_enum_types::bare(&ty.text),
                    name.text
                )) && let Some(tag) = self.unit_variant(ty, name) =>
            {
                Ok(tag)
            }
            Variant(..) => {
                let mut errors = Vec::new();
                expr.eval_legacy(self.layout, &mut errors)
                    .ok_or_else(|| invalid(Span::default(), "unknown constant or variant"))
            }
            NotConst(span, what) => Err(invalid(*span, format!("{what} is not constant"))),
        }
    }

    fn cast_operand(&mut self, expr: &ConstExpr) -> Result<ConstValue, Diagnostic> {
        match expr {
            ConstExpr::Unary(op, span, inner) => {
                let value = self.cast_operand(inner)?;
                let (ty, bits) = parts(&value, *span)?;
                scalar::unary(
                    *op,
                    if ty.is_none() {
                        ConstValue::Wide(bits)
                    } else {
                        value
                    },
                    *span,
                )
            }
            ConstExpr::Bin(op, span, left, right) => {
                let left = self.cast_operand(left)?;
                let right = self.cast_operand(right)?;
                let (lt, lb) = parts(&left, *span)?;
                let (rt, rb) = parts(&right, *span)?;
                if lt.is_none() && rt.is_none() {
                    scalar::binary(*op, ConstValue::Wide(lb), ConstValue::Wide(rb), *span)
                } else {
                    scalar::binary(*op, left, right, *span)
                }
            }
            _ => self.expr(expr),
        }
    }

    fn name(&mut self, name: &Name) -> Result<ConstValue, Diagnostic> {
        if let Some((value, _)) = self.locals.get(&name.text) {
            return Ok(value.clone());
        }
        if let Some(value) = self.layout.consts.get(&name.text) {
            return Ok(value.clone());
        }
        let Some(expr) = self.layout.const_exprs.get(&name.text) else {
            return self
                .unit_name(name)
                .ok_or_else(|| invalid(name.span, "argument or value is not constant"));
        };
        if !self.resolving.insert(name.text.clone()) {
            return Err(invalid(name.span, "cyclic const and const fn dependency"));
        }
        self.step(name.span)?;
        let locals = std::mem::take(&mut self.locals);
        let result = self.expr(expr);
        self.locals = locals;
        self.resolving.remove(&name.text);
        result
    }

    pub(crate) fn block(&mut self, body: &[Statement]) -> Result<Control, Diagnostic> {
        let before: HashSet<_> = self.locals.keys().cloned().collect();
        for statement in body {
            let control = self.statement(statement)?;
            if !matches!(control, Control::Next) {
                self.locals.retain(|name, _| before.contains(name));
                return Ok(control);
            }
        }
        self.locals.retain(|name, _| before.contains(name));
        Ok(Control::Next)
    }

    fn statement(&mut self, stmt: &Statement) -> Result<Control, Diagnostic> {
        self.step(match stmt {
            Statement::Assert(assertion) => assertion.span,
            Statement::Return(_, span)
            | Statement::While(_, _, span)
            | Statement::Break(span)
            | Statement::Continue(span) => *span,
            _ => Span::default(),
        })?;
        match stmt {
            Statement::Assert(assertion) => assertion.evaluate(self, "const fn assert failed")?,
            Statement::Break(_) => return Ok(Control::Break),
            Statement::Continue(_) => return Ok(Control::Continue),
            Statement::While(cond, body, span) => loop {
                self.step(*span)?;
                let value = self.expr(cond)?;
                let (_, bits) = parts(&value, *span)?;
                if bits == 0 {
                    break;
                }
                match self.block(body)? {
                    Control::Break => break,
                    Control::Return(value) => return Ok(Control::Return(value)),
                    Control::Next | Control::Continue => {}
                }
            },
            Statement::Return(expr, _) => {
                return self.expr(expr).map(Control::Return);
            }
            Statement::Let(pattern, ty, expr) => {
                let value = if let Some(ty) = ty {
                    self.typed(ty, expr, pattern.span())?
                } else {
                    self.expr(expr)?
                };
                pattern.values(&value, self.layout, &mut |name, mutable, value| {
                    self.bind(name, value, mutable)
                })?;
            }
            Statement::Assign(name, path, op, expr) => self.assign(name, path, *op, expr)?,
            Statement::Match(expr, arms, span) => {
                let value = self.expr(expr)?;
                if let Some((arm, bound)) = self.enum_arm(arms, &value, *span)? {
                    let result = self.block(&arm.body);
                    self.unbind(bound);
                    return result;
                }
                let ty = crate::const_fn_match::scalar(&value, *span)?;
                let intervals = crate::const_fn_match::intervals(arms, ty, self, *span)?;
                let value = integer(&value, *span)?;
                for (arm, ranges) in arms.iter().zip(intervals) {
                    self.step(*span)?;
                    if ranges.is_empty()
                        || ranges.iter().any(|&(lo, hi)| lo <= value && value <= hi)
                    {
                        return self.block(&arm.body);
                    }
                }
            }
            Statement::If(cond, yes, no, span) => {
                let value = self.expr(cond)?;
                let (ty, bits) = parts(&value, *span)?;
                if ty.is_some_and(|t| t != ScalarType::Bool && t != ScalarType::Word) {
                    return Err(invalid(*span, "condition requires bool or word"));
                }
                return self.block(if bits == 0 { no } else { yes });
            }
            Statement::For(name, lo, hi, inclusive, mods, body) => {
                let (start, end, ty) = self.range(lo, hi, *inclusive, name.span)?;
                if self.locals.contains_key(&name.text) {
                    return Err(invalid(name.span, "loop variable shadows a binding"));
                }
                let sequence = mods.sequence(start, end, self.stride(mods, name.span)?);
                for index in 0..sequence.count {
                    let cursor = sequence.at(index);
                    self.step(name.span)?;
                    self.bind(name, self.cursor(ty, cursor), false)?;
                    let result = self.block(body)?;
                    self.locals.remove(&name.text);
                    match result {
                        Control::Break => break,
                        Control::Return(value) => return Ok(Control::Return(value)),
                        Control::Next | Control::Continue => {}
                    }
                }
            }
        }
        Ok(Control::Next)
    }

    pub(crate) fn range(
        &mut self,
        lo: &ConstExpr,
        hi: &ConstExpr,
        inclusive: bool,
        span: Span,
    ) -> Result<(i128, i128, Option<ScalarType>), Diagnostic> {
        let lo = self.expr(lo)?;
        let hi = self.expr(hi)?;
        let (ta, _) = parts(&lo, span)?;
        let (tb, _) = parts(&hi, span)?;
        let ty = ta.or(tb);
        let lo = if let Some(t) = ty {
            coerce(t, lo, span)?
        } else {
            lo
        };
        let hi = if let Some(t) = ty {
            coerce(t, hi, span)?
        } else {
            hi
        };
        Ok((
            integer(&lo, span)?,
            integer(&hi, span)?
                .checked_add(i128::from(inclusive))
                .ok_or_else(|| invalid(span, "constant range overflow"))?,
            ty,
        ))
    }

    pub(crate) fn cursor(&self, ty: Option<ScalarType>, value: i128) -> ConstValue {
        match ty {
            Some(t) => ConstValue::Scalar(
                t,
                if t.is_wide() {
                    value as u64
                } else {
                    value as u32 as u64
                },
            ),
            None if value < 0 => ConstValue::Integer(value),
            None if value > i128::from(u32::MAX) => ConstValue::Wide(value as u64),
            None => ConstValue::Word(value as u32),
        }
    }
}
