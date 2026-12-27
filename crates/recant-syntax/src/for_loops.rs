use crate::borrow;
use crate::const_expr::ConstExpr;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::RawStmt;
use crate::read::{Reader, kids};
use crate::scoped::desugar;
use crate::structs::StructLayout;
use crate::types::{ExprType, ScalarType};
use recant_ast::ast::{BinOp, Expr, ExprKind, Name, StmtKind, UpdateOp};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::HashSet;

impl Reader<'_> {
    pub(crate) fn for_stmt(&self, s: &Cst, span: Span) -> Result<Vec<RawStmt>, Diagnostic> {
        let ([body], [index]) = (
            &kids(s, Rule::Statements)[..],
            &kids(s, Rule::Identifier)[..],
        ) else {
            return Err(self.odd(s));
        };
        let exclusive = s.kids.iter().any(|k| k.rule == Rule::ExclusiveRange);
        let modifiers = self.range_modifiers(s)?;
        let reversed = modifiers.reversed;
        let stride = u32::try_from(modifiers.stride(&self.locals.borrow().structs, span)?)
            .map_err(|_| crate::const_fn::invalid(span, "runtime stride must fit u32"))?;
        let expressions = kids(s, Rule::Expression);
        let [low, high] = expressions[..] else {
            return self.legacy_for(s, body, index, span);
        };
        let (lo, hi, constant, bounds, index_ty) = {
            let lower = crate::narrow_wrap::wrap(self.read_value(low, None)?)?;
            let upper = crate::narrow_wrap::wrap(self.read_value(high, None)?)?;
            let constant = if modifiers.stride.is_some() && lower.hi.is_none() && upper.hi.is_none()
            {
                crate::const_array_loops::constant(&lower.lo)
                    .zip(crate::const_array_loops::constant(&upper.lo))
            } else {
                match (lower.ty, upper.ty) {
                    (ExprType::Literal(lo), ExprType::Literal(hi)) => Some((lo, hi)),
                    _ => None,
                }
            };
            for (value, node) in [(&lower, low), (&upper, high)] {
                if value.hi.is_some()
                    || (constant.is_none()
                        && matches!(value.ty, ExprType::Literal(_))
                        && self.const_expr(node).ok().is_some_and(|expr| {
                            literal_integer(&expr, &self.locals.borrow().structs)
                                .is_some_and(|n| n < 0)
                        }))
                {
                    self.locals.borrow_mut().refuse(
                        Code::ForBounds,
                        self.span(node),
                        "for bounds must fit an unsigned 32-bit word".into(),
                    );
                }
            }
            let (lo, lt, ltaint) = (lower.lo, lower.ty, lower.taint);
            let (hi, ht, htaint) = (upper.lo, upper.ty, upper.taint);
            let bounds = self.span(low).to(self.span(high));
            let mut locals = self.locals.borrow_mut();
            locals.secret_control(&ltaint, "this `for` lower bound");
            locals.secret_control(&htaint, "this `for` upper bound");
            for (ty, span) in [(lt, lo.span), (ht, hi.span)] {
                if !matches!(
                    ty,
                    ExprType::Error
                        | ExprType::Literal(_)
                        | ExprType::UntypedInt(None | Some(false))
                        | ExprType::Known(
                            ScalarType::Word | ScalarType::U32 | ScalarType::U16 | ScalarType::U8
                        )
                ) {
                    locals.refuse(
                        Code::ForBounds,
                        span,
                        "`for` bounds must be unsigned 32-bit word expressions".into(),
                    );
                }
            }
            let index_ty = match (lt, ht) {
                (ExprType::Known(a), ExprType::Known(b)) if a != b => {
                    locals.refuse(
                        Code::TypeMismatch,
                        bounds,
                        format!(
                            "for bounds have different types: {} and {}",
                            a.name(),
                            b.name()
                        ),
                    );
                    ScalarType::Word
                }
                (ExprType::Known(ty), _) | (_, ExprType::Known(ty))
                    if ty.is_unsigned() && !ty.is_wide() =>
                {
                    ty
                }
                _ => ScalarType::Word,
            };
            if index_ty != ScalarType::Word {
                for (ty, span) in [(lt, lo.span), (ht, hi.span)] {
                    if let ExprType::Literal(v) = ty {
                        crate::typecheck::check_lit(index_ty, v, span, &mut locals.errors);
                    }
                }
            }
            (lo, hi, constant, bounds, index_ty)
        };
        if let Some((lo, hi)) = constant
            && modifiers.stride.is_some()
        {
            let sequence = modifiers.sequence(
                i128::from(lo),
                i128::from(hi) + i128::from(!exclusive),
                i128::from(stride),
            );
            return self.unroll_strided(body, index, sequence, index_ty, span);
        }
        if let Some((lo, hi)) = constant {
            let mut locals = self.locals.borrow_mut();
            if exclusive && lo >= hi {
                locals.refuse(
                    Code::ForBounds,
                    bounds,
                    format!("the lower bound {lo} must be below the exclusive upper bound {hi}"),
                );
            } else if !exclusive {
                locals.bounds(lo, hi, bounds);
            }
        }
        if let Some((lo, hi)) = constant
            && (!exclusive || lo < hi)
            && let Some(unrolled) = self.const_table_loop(
                body,
                index,
                (lo, hi.saturating_sub(u32::from(exclusive))),
                reversed,
                index_ty,
                span,
            )?
        {
            return Ok(unrolled);
        }
        let mut reads = HashSet::new();
        expr_reads(&lo, &mut reads);
        expr_reads(&hi, &mut reads);
        crate::const_array_lut::dependencies(&self.array_reads.borrow(), &mut reads);
        let slot = self
            .locals
            .borrow_mut()
            .open(&self.name(index)?, true, index_ty);
        let body = self.stmts(body)?;
        self.locals.borrow_mut().close();
        if constant.is_none() && writes_bound(&body, &reads, &self.locals.borrow().structs) {
            return Err(Diagnostic::new(
                Code::ForBounds,
                bounds,
                "the `for` body must not write a variable read by its bounds",
            ));
        }
        if let Some((lo, hi)) = constant {
            let hi = hi.saturating_sub(u32::from(exclusive));
            if !reversed {
                return Ok(desugar::for_loop(&slot, lo, hi, body, bounds, span));
            }
            return Ok(countdown(
                &slot,
                lit(hi, bounds),
                lit(lo, bounds),
                body,
                span,
            ));
        }
        let lt = bin(BinOp::Lt, lo.clone(), hi.clone(), bounds);
        let condition = if exclusive {
            lt
        } else {
            Expr {
                kind: ExprKind::Not(Box::new(bin(BinOp::Lt, hi.clone(), lo.clone(), bounds))),
                span: bounds,
            }
        };
        let body = if stride >= 2 {
            self.strided_runtime(&slot, (lo, hi, exclusive), stride, &modifiers, body, span)
        } else if reversed {
            let start = if exclusive {
                bin(BinOp::Sub, hi, lit(1, bounds), bounds)
            } else {
                hi
            };
            countdown(&slot, start, lo, body, span)
        } else {
            ascending(&slot, lo, hi, body, exclusive, span)
        };
        Ok(vec![RawStmt::If {
            for_bounds: true,
            c: condition.clone(),
            t: body,
            f: vec![crate::wide_stmt::core(StmtKind::Skip, span)],
            d: Some(condition),
            fi_span: bounds,
            span,
        }])
    }
    fn legacy_for(
        &self,
        s: &Cst,
        body: &Cst,
        index: &Cst,
        span: Span,
    ) -> Result<Vec<RawStmt>, Diagnostic> {
        let [low, high] = kids(s, Rule::ConstWord)[..] else {
            return Err(self.odd(s));
        };
        let bounds = self.span(low).to(self.span(high));
        let (lo_word, hi_word) = (self.const_word(low)?, self.const_word(high)?);
        let lo = self.locals.borrow_mut().const_word(&lo_word);
        let hi = self.locals.borrow_mut().const_word(&hi_word);
        if let (Some(lo), Some(hi)) = (lo, hi) {
            self.locals.borrow_mut().bounds(lo, hi, bounds);
        }
        let slot = self
            .locals
            .borrow_mut()
            .open(&self.name(index)?, true, ScalarType::Word);
        let body = self.stmts(body)?;
        self.locals.borrow_mut().close();
        Ok(desugar::for_loop(
            &slot,
            lo.unwrap_or(0),
            hi.unwrap_or(0),
            body,
            bounds,
            span,
        ))
    }
}

pub(crate) fn literal_integer(expr: &ConstExpr, structs: &StructLayout) -> Option<i128> {
    match expr {
        ConstExpr::Unary(Rule::Minus, _, a) => literal_integer(a, structs)?.checked_neg(),
        ConstExpr::Bin(rule, _, a, b)
            if matches!(
                crate::read_ops::from_rule::<BinOp>(*rule),
                Some(BinOp::Add | BinOp::Sub | BinOp::Mul)
            ) =>
        {
            let (a, b) = (literal_integer(a, structs)?, literal_integer(b, structs)?);
            match crate::read_ops::from_rule::<BinOp>(*rule)? {
                BinOp::Add => a.checked_add(b),
                BinOp::Sub => a.checked_sub(b),
                BinOp::Mul => a.checked_mul(b),
                _ => None,
            }
        }
        _ => expr.eval(structs, &mut Vec::new())?.word().map(i128::from),
    }
}

pub(crate) fn lit(value: u32, span: Span) -> Expr {
    Expr {
        kind: ExprKind::Lit(value),
        span,
    }
}

pub(crate) fn bin(op: BinOp, a: Expr, b: Expr, span: Span) -> Expr {
    Expr {
        kind: ExprKind::Bin(op, Box::new(a), Box::new(b)),
        span,
    }
}

fn equals(index: &Name, value: Expr) -> Expr {
    let span = value.span;
    bin(
        BinOp::Eq,
        Expr {
            kind: ExprKind::Var(index.clone()),
            span,
        },
        value,
        span,
    )
}

fn countdown(index: &Name, start: Expr, end: Expr, body: Vec<RawStmt>, span: Span) -> Vec<RawStmt> {
    let step = desugar::update(UpdateOp::Sub, index, lit(1, span), span);
    let body = vec![RawStmt::Loop {
        a: equals(index, start.clone()),
        b: body,
        r: vec![step],
        c: equals(index, end.clone()),
        spec: None,
        counted: None,
        span,
    }];
    desugar::local(index, start, body, end, span)
}

pub(crate) fn ascending(
    index: &Name,
    start: Expr,
    end: Expr,
    mut body: Vec<RawStmt>,
    exclusive: bool,
    span: Span,
) -> Vec<RawStmt> {
    let step = desugar::update(UpdateOp::Add, index, lit(1, span), span);
    let r = if exclusive {
        body.push(step);
        vec![crate::wide_stmt::core(StmtKind::Skip, span)]
    } else {
        vec![step]
    };
    let body = vec![RawStmt::Loop {
        a: equals(index, start.clone()),
        b: body,
        r,
        c: equals(index, end.clone()),
        spec: None,
        counted: None,
        span,
    }];
    desugar::local(index, start, body, end, span)
}

pub(crate) fn expr_reads(expr: &Expr, reads: &mut HashSet<String>) {
    match &expr.kind {
        ExprKind::Var(name) => {
            reads.insert(name.text.clone());
        }
        ExprKind::Bin(_, a, b) => {
            expr_reads(a, reads);
            expr_reads(b, reads);
        }
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => expr_reads(a, reads),
        ExprKind::Wide(_, args) => args.iter().for_each(|a| expr_reads(a, reads)),
        ExprKind::Lit(_) => {}
    }
}

fn writes_bound(body: &[RawStmt], reads: &HashSet<String>, structs: &StructLayout) -> bool {
    body.iter().any(|stmt| {
        if borrow::writes(stmt)
            .into_iter()
            .flatten()
            .any(|name| reads.contains(&name.text))
        {
            return true;
        }
        match stmt {
            RawStmt::If { t, f, .. } => {
                writes_bound(t, reads, structs) || writes_bound(f, reads, structs)
            }
            RawStmt::Loop { b, r, .. } => {
                writes_bound(b, reads, structs) || writes_bound(r, reads, structs)
            }
            RawStmt::PendingWith(w) => {
                writes_bound(&w.block.setup, reads, structs)
                    || writes_bound(&w.block.body, reads, structs)
            }
            RawStmt::Call { args, .. } => {
                args.iter().filter(|arg| !arg.borrow.shared()).any(|arg| {
                    structs
                        .arg_footprint(arg)
                        .iter()
                        .any(|name| reads.contains(name))
                })
            }
            RawStmt::Core(_) | RawStmt::ArrayAccess { .. } => false,
        }
    })
}
