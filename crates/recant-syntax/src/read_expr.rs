use crate::const_expr::ConstValue;
use crate::derived_ops::{self, Derived};
use crate::engine::{Cst, MAX_DEPTH};
use crate::grammar::Rule;
use crate::read::{Reader, kids, leaf, too_deep};
use crate::secret::Taint;
use crate::signed::{self, At};
use crate::typecheck;
use crate::typecheck_cmp;
use crate::types::{ExprType, ScalarType};
use crate::wide64::{self, Pair};
use recant_ast::ast::{BinOp, Expr, ExprKind, ShiftOp};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

#[derive(Clone)]
pub(crate) struct Value {
    pub(crate) lo: Expr,
    pub(crate) hi: Option<Expr>,
    pub(crate) ty: ExprType,
    pub(crate) taint: Taint,
    pub(crate) adaptable: bool,
    pub(crate) narrow_literal: Option<u64>,
    pub(crate) depth: usize,
    pub(crate) enum_type: Option<crate::enum_operands::EnumType>,
}

impl Value {
    pub(crate) fn word(lo: Expr, ty: ExprType, taint: Taint) -> Self {
        Self {
            lo,
            hi: None,
            ty,
            taint,
            adaptable: false,
            narrow_literal: match ty {
                ExprType::Literal(value) => Some(u64::from(value)),
                _ => None,
            },
            depth: 1,
            enum_type: None,
        }
    }

    pub(crate) fn wide([lo, hi]: Pair, ty: ScalarType, taint: Taint, adaptable: bool) -> Self {
        Self {
            lo,
            hi: Some(hi),
            ty: ExprType::Known(ty),
            taint,
            adaptable,
            narrow_literal: None,
            depth: 1,
            enum_type: None,
        }
    }

    pub(crate) fn wide_type(&self) -> Option<ScalarType> {
        match self.ty {
            ExprType::Known(ty) if self.hi.is_some() => Some(ty),
            _ => None,
        }
    }

    pub(crate) fn pair(self) -> Pair {
        let span = self.lo.span;
        [self.lo, self.hi.unwrap_or_else(|| wide64::lit(0, span))]
    }

    pub(crate) fn set_span(&mut self, span: Span) {
        self.lo.span = span;
        if let Some(hi) = &mut self.hi {
            hi.span = span;
        }
    }
}

fn operator(n: &Cst) -> Option<Rule> {
    let rule = leaf(n).rule;
    let known = crate::read_ops::from_rule::<BinOp>(rule).is_some()
        || Derived::from_rule(rule).is_some()
        || matches!(
            rule,
            Rule::Not | Rule::Complement | Rule::HighTimes | Rule::SignedHighTimes
        );
    known.then_some(rule)
}

impl Reader<'_> {
    pub(crate) fn expr_typed(&self, n: &Cst) -> Result<(Expr, ExprType, Taint), Diagnostic> {
        self.narrow(n, self.read_value(n, None)?)
    }

    pub(crate) fn narrow(
        &self,
        n: &Cst,
        value: Value,
    ) -> Result<(Expr, ExprType, Taint), Diagnostic> {
        if value.hi.is_some() {
            return Err(Diagnostic::new(
                Code::TypeMismatch,
                self.span(n),
                "expected a 32-bit value, found a 64-bit value",
            ));
        }
        Ok((value.lo, value.ty, value.taint))
    }

    pub(crate) fn read_value(
        &self,
        n: &Cst,
        wide: Option<ScalarType>,
    ) -> Result<Value, Diagnostic> {
        self.read_value_atoms(n, wide, &|_| None)
    }

    pub(crate) fn read_value_atoms(
        &self,
        n: &Cst,
        wide: Option<ScalarType>,
        atoms: &impl Fn(&Cst) -> Option<Value>,
    ) -> Result<Value, Diagnostic> {
        crate::enum_operands::scalar(self.read_operand(n, wide, atoms)?)
    }

    pub(crate) fn read_operand(
        &self,
        n: &Cst,
        wide: Option<ScalarType>,
        atoms: &impl Fn(&Cst) -> Option<Value>,
    ) -> Result<Value, Diagnostic> {
        let span = self.span(n);
        if matches!(n.rule, Rule::ConstIfExpression | Rule::ConstMatchExpression) {
            return Err(crate::const_fn::invalid(
                span,
                "if and match value expressions require a compile-time context",
            ));
        }
        if n.rule == Rule::Expression
            && !self.locals.borrow().structs.const_fns.is_empty()
            && let Ok(expr) = self.const_expr(n)
            && expr.needs_evaluator()
            && !expr.has_value_branch()
            && expr.is_closed(&self.locals.borrow().structs)
        {
            let mut errors = Vec::new();
            let layout = &self.locals.borrow().structs;
            match expr.eval(layout, &mut errors) {
                Some(value)
                    if crate::enum_operands::tags(layout, std::slice::from_ref(&value))
                        .is_some() => {}
                Some(ConstValue::Scalar(ty, bits)) => {
                    return Ok(crate::const_array_lut::scalar(ty, bits, span));
                }
                Some(ConstValue::Word(bits)) => {
                    return Ok(Value::word(
                        wide64::lit(bits, span),
                        ExprType::Literal(bits),
                        None,
                    ));
                }
                Some(ConstValue::Wide(bits)) => {
                    return Ok(Value::wide(
                        wide64::literal(bits, span),
                        ScalarType::U64,
                        None,
                        true,
                    ));
                }
                _ => {
                    return Err(errors.into_iter().next().unwrap_or_else(|| {
                        crate::const_fn::invalid(span, "invalid constant expression")
                    }));
                }
            }
        }
        if let Some(value) = atoms(n) {
            return Ok(value);
        }
        if n.rule == Rule::Cast && !kids(n, Rule::CastType).is_empty() {
            return self.read_cast(n, atoms);
        }
        if let Some(value) = self.atom(n, span)? {
            return Ok(value);
        }
        match n.rule {
            Rule::LaneOperation => return self.lane_operation(n, atoms, span),
            Rule::DeclassifyValue => return self.declassify_value(n, wide, atoms, span),
            _ => {}
        }
        let parts = n
            .kids
            .iter()
            .filter(|k| operator(k).is_some() || k.rule.terminal().is_none())
            .collect::<Vec<_>>();
        let Some((first, rest)) = parts.split_first() else {
            return Err(self.odd(n));
        };
        if let (Some(op), [operand]) = (operator(first), rest) {
            let a = self.read_value_atoms(operand, wide, atoms)?;
            return self.prefix(op, a, wide, span);
        }
        let mut acc = self.read_operand(first, wide, atoms)?;
        for pair in rest.chunks(2) {
            let [op, rhs] = pair else {
                return Err(self.odd(n));
            };
            let rule = operator(op).ok_or_else(|| self.odd(op))?;
            let hint = if crate::read_ops::from_rule::<BinOp>(rule).is_some_and(BinOp::is_shift) {
                None
            } else {
                acc.wide_type().filter(|_| !acc.adaptable).or(wide)
            };
            let rhs = self.read_operand(rhs, hint, atoms)?;
            let span = acc.lo.span.to(rhs.lo.span);
            crate::enum_operands::compare(rule, &acc, &rhs, span)?;
            let at = At {
                op: self.span(op),
                whole: span,
            };
            acc = self.binary(rule, acc, rhs, wide, at)?;
        }
        acc.set_span(span);
        Ok(acc)
    }

    fn atom(&self, n: &Cst, span: Span) -> Result<Option<Value>, Diagnostic> {
        let literal = |v| Value::word(wide64::lit(v, span), ExprType::Literal(v), None);
        let wide_literal = |v| Value::wide(wide64::literal(v, span), ScalarType::U64, None, true);
        if let Some(value) = self.const_record_scalar(n)? {
            return Ok(Some(value));
        }
        if let Some(value) = self.enum_operand(n)? {
            return Ok(Some(value));
        }
        Ok(Some(match n.rule {
            Rule::ConstCall | Rule::Primary
                if n.rule == Rule::ConstCall || crate::const_postfix::is_postfix(n) =>
            {
                let expr = self.const_expr(n)?;
                if expr.has_value_branch() {
                    return Err(crate::const_fn::invalid(
                        span,
                        "if and match value expressions require a compile-time context",
                    ));
                }
                let mut errors = Vec::new();
                let value = expr.eval(&self.locals.borrow().structs, &mut errors);
                match value {
                    Some(ConstValue::Scalar(ty, value)) => {
                        crate::const_array_lut::scalar(ty, value, span)
                    }
                    Some(ConstValue::Word(value)) => literal(value),
                    Some(ConstValue::Wide(value)) => wide_literal(value),
                    _ => {
                        return Err(errors.into_iter().next().unwrap_or_else(|| {
                            crate::const_fn::invalid(span, "invalid const fn call")
                        }));
                    }
                }
            }
            Rule::Number | Rule::CharacterLiteral => match self.number_value(n)? {
                ConstValue::Word(v) => literal(v),
                ConstValue::Wide(v) => wide_literal(v),
                ConstValue::Record(..)
                | ConstValue::RecordArray(..)
                | ConstValue::SymbolicArray(..)
                | ConstValue::Integer(_)
                | ConstValue::Bytes(_)
                | ConstValue::Scalar(..)
                | ConstValue::Tag(..)
                | ConstValue::Array(..) => {
                    return Err(self.odd(n));
                }
            },
            Rule::VariantTag
                if {
                    let (ty, variant) = self.variant_tag(n)?;
                    self.locals.borrow().structs.consts.contains_key(&format!(
                        "{}::{}",
                        ty.text.trim_start_matches("enum "),
                        variant.text
                    ))
                } =>
            {
                let (ty, variant) = self.variant_tag(n)?;
                let locals = self.locals.borrow();
                match &locals.structs.consts
                    [&format!("{}::{}", ty.text.trim_start_matches("enum "), variant.text)]
                {
                    ConstValue::Word(v) => literal(*v),
                    ConstValue::Wide(v) => wide_literal(*v),
                    ConstValue::Scalar(ty, v) => crate::const_array_lut::scalar(*ty, *v, span),
                    ConstValue::Record(..)
                    | ConstValue::RecordArray(..)
                    | ConstValue::SymbolicArray(..)
                    | ConstValue::Integer(_)
                    | ConstValue::Bytes(_)
                    | ConstValue::Tag(..)
                    | ConstValue::Array(..) => {
                        return Err(self.byte_operand_error(span));
                    }
                }
            }
            Rule::ScalarLimit => {
                let crate::const_expr::ConstExpr::Lit(ConstValue::Scalar(ty, value)) =
                    self.scalar_limit(n)?
                else {
                    return Err(self.odd(n));
                };
                crate::const_array_lut::scalar(ty, value, span)
            }
            Rule::ByteLiteralRead | Rule::ByteLength | Rule::VariantTag => {
                let (expr, ty) = match self.slice_length(n)? {
                    Some(length) => length,
                    None => self.fold_word(n, self.const_expr(n)?)?,
                };
                Value::word(expr, ty, None)
            }
            Rule::ByteStringLiteral => return Err(self.byte_operand_error(span)),
            Rule::Place => {
                if let [name] = self.place(n)?.as_slice()
                    && let Some(value) = self.locals.borrow().structs.consts.get(&name.text)
                {
                    return Ok(Some(match value {
                        ConstValue::Word(v) => literal(*v),
                        ConstValue::Wide(v) => wide_literal(*v),
                        ConstValue::Scalar(ty, v) => crate::const_array_lut::scalar(*ty, *v, span),
                        ConstValue::Record(..)
                        | ConstValue::RecordArray(..)
                        | ConstValue::SymbolicArray(..)
                        | ConstValue::Integer(_)
                        | ConstValue::Bytes(_)
                        | ConstValue::Tag(..)
                        | ConstValue::Array(..) => {
                            return Err(self.byte_operand_error(span));
                        }
                    }));
                }
                let (expr, ty) = self.read_place(n)?;
                let taint =
                    self.place_taint(n, &expr, matches!(ty, ExprType::Known(t) if t.is_wide()))?;
                if let ExprType::Known(ty) = ty
                    && ty.is_wide()
                    && let ExprKind::Var(name) = &expr.kind
                {
                    let pair = self
                        .locals
                        .borrow()
                        .wide_words(name)
                        .each_ref()
                        .map(wide64::var);
                    return Ok(Some(Value::wide(pair, ty, taint, false)));
                }
                Value::word(expr, ty, taint)
            }
            Rule::ArrayRead => {
                let [el] = kids(n, Rule::ArrayElement)[..] else {
                    return Err(self.odd(n));
                };
                if let Some(value) = self.const_array_value(el)? {
                    return Ok(Some(value));
                }
                if let Some(expr) = self.named_byte_index(el, true)? {
                    let (expr, ty) = self.fold_word(n, expr)?;
                    Value::word(expr, ty, None)
                } else if crate::edition::is_modern(self.toks)
                    || !kids(el, Rule::Identifier).is_empty()
                    || kids(el, Rule::Expression).len() > 1
                {
                    return self.record_array_value(el).map(Some);
                } else {
                    Value::word(wide64::lit(0, span), ExprType::Error, None)
                }
            }
            _ => return Ok(None),
        }))
    }

    fn prefix(
        &self,
        op: Rule,
        a: Value,
        hint: Option<ScalarType>,
        span: Span,
    ) -> Result<Value, Diagnostic> {
        if a.hi.is_some()
            || hint.is_some()
                && a.narrow_literal.is_some()
                && matches!(op, Rule::Minus | Rule::Complement)
        {
            return crate::wide_expr::prefix(op, a, hint, span);
        }
        let mut locals = self.locals.borrow_mut();
        let ty = match op {
            Rule::Not => typecheck::check_not(a.ty, span, &mut locals.errors),
            Rule::Minus => typecheck::check_negate(a.ty, span, &mut locals.errors),
            Rule::Complement => typecheck::check_complement(a.ty, span, &mut locals.errors),
            _ => {
                return Err(Diagnostic::new(
                    Code::Syntax,
                    span,
                    "invalid prefix operator",
                ));
            }
        };
        let expr = match op {
            Rule::Not => Expr {
                kind: ExprKind::Not(Box::new(a.lo)),
                span,
            },
            Rule::Minus => derived_ops::negate(
                a.lo,
                At {
                    op: span,
                    whole: span,
                },
            ),
            _ => Expr {
                kind: ExprKind::Bin(
                    BinOp::Xor,
                    Box::new(a.lo),
                    Box::new(wide64::lit(u32::MAX, span)),
                ),
                span,
            },
        };
        let mut out = Value::word(expr, ty, a.taint);
        out.narrow_literal = match op {
            Rule::Minus => a.narrow_literal.map(u64::wrapping_neg),
            Rule::Complement => a.narrow_literal.map(|word| !word),
            _ => None,
        };
        out.depth = a.depth + 1;
        Ok(out)
    }

    fn binary(
        &self,
        rule: Rule,
        a: Value,
        b: Value,
        hint: Option<ScalarType>,
        at: At,
    ) -> Result<Value, Diagnostic> {
        let op = crate::read_ops::from_rule::<BinOp>(rule);
        let depth = a.depth.max(b.depth) + 1;
        if depth > MAX_DEPTH {
            return Err(too_deep(at.op, false));
        }
        if op.is_some_and(BinOp::is_shift) {
            self.locals.borrow_mut().secret_shift(&b.taint);
        }
        if a.hi.is_some()
            || b.hi.is_some()
            || op.is_none() && crate::wide_lane::operation(rule, op).is_some()
            || hint.is_some()
                && a.narrow_literal.is_some()
                && (b.narrow_literal.is_some() || op.is_some_and(BinOp::is_shift))
                && op.is_some_and(|op| !matches!(op, BinOp::Eq | BinOp::Lt) && !op.is_partial())
        {
            let mut out = self.wide_binary((rule, op), a, b, hint, at.whole)?;
            out.depth = depth;
            return Ok(out);
        }
        let span = at.whole;
        let literal = if let (Some(a), Some(b)) = (a.narrow_literal, b.narrow_literal)
            && let Some(ConstValue::Wide(value)) = crate::const_expr::wide_binary(rule, a, b)
        {
            Some(value)
        } else {
            None
        };
        let taint = a.taint.or(b.taint);
        let mut locals = self.locals.borrow_mut();
        let (kind, ty, extra) = if let Some(op) = op {
            if op.is_partial() {
                locals.secret_control(&taint, "the validity check of this division");
            }
            let ty = typecheck::check_bin(op, a.ty, b.ty, span, &mut locals.errors);
            let (kind, extra) = match (op, crate::shift_amount::literal(op, a.ty, b.ty, &b.lo)) {
                (BinOp::Shl | BinOp::Shr, Some(k)) => {
                    let op = if op == BinOp::Shl {
                        ShiftOp::Left
                    } else {
                        ShiftOp::Right
                    };
                    (ExprKind::Shift(op, Box::new(a.lo), k), 0)
                }
                (BinOp::Sar, Some(k)) => (signed::shift_right(a.lo, k, at).kind, 2),
                _ => (ExprKind::Bin(op, Box::new(a.lo), Box::new(b.lo)), 0),
            };
            (kind, ty, extra)
        } else if let Some(Derived::Binary(d)) = Derived::from_rule(rule) {
            let ty = typecheck_cmp::check_derived_bin(d, a.ty, b.ty, span, &mut locals.errors);
            let extra = Derived::Binary(d).depth() - 1;
            (d.apply(a.lo, b.lo, at).kind, ty, extra)
        } else {
            return Err(Diagnostic::new(
                Code::Syntax,
                at.op,
                "invalid binary operator",
            ));
        };
        if depth + extra > MAX_DEPTH {
            return Err(too_deep(at.op, false));
        }
        let mut out = Value::word(Expr { kind, span }, ty, taint);
        out.narrow_literal = literal;
        out.depth = depth + extra;
        Ok(out)
    }
}
