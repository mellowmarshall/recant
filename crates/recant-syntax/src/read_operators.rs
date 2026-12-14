use crate::const_expr::ConstValue;
use crate::derived_ops::{self, Derived};
use crate::engine::MAX_DEPTH;
use crate::grammar::Rule;
use crate::narrow_wrap::{loose, narrow, overflows, reads_high, wrap, wrap_as};
use crate::read::{Reader, too_deep};
use crate::read_expr::Value;
use crate::signed::{self, At};
use crate::typecheck;
use crate::typecheck_cmp;
use crate::types::ScalarType;
use crate::wide64;
use recant_ast::ast::{BinOp, Expr, ExprKind, ShiftOp};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

impl Reader<'_> {
    pub(crate) fn prefix(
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
        let unwrapped = match op {
            Rule::Minus => narrow(ty).is_some(),
            Rule::Complement => a.unwrapped,
            _ => false,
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
        out.unwrapped = unwrapped;
        out.depth = a.depth + 1;
        Ok(out)
    }

    pub(crate) fn binary(
        &self,
        rule: Rule,
        a: Value,
        b: Value,
        hint: Option<ScalarType>,
        at: At,
    ) -> Result<Value, Diagnostic> {
        let op = crate::read_ops::from_rule::<BinOp>(rule);
        let shift = op.is_some_and(BinOp::is_shift);
        if shift {
            self.locals.borrow_mut().secret_shift(&b.taint);
        }
        let (a, b) = if shift {
            let a = if reads_high(rule, op) { wrap(a)? } else { a };
            (a, wrap(b)?)
        } else {
            (a, b)
        };
        if a.hi.is_some()
            || b.hi.is_some()
            || op.is_none() && crate::wide_lane::operation(rule, op).is_some()
            || hint.is_some()
                && a.narrow_literal.is_some()
                && (b.narrow_literal.is_some() || op.is_some_and(BinOp::is_shift))
                && op.is_some_and(|op| !matches!(op, BinOp::Eq | BinOp::Lt) && !op.is_partial())
        {
            let depth = a.depth.max(b.depth) + 1;
            if depth > MAX_DEPTH {
                return Err(too_deep(at.op, false));
            }
            let mut out = self.wide_binary((rule, op), a, b, hint, at.whole)?;
            out.depth = depth;
            return Ok(out);
        }
        let (a, b) = if !shift && reads_high(rule, op) {
            let width = narrow(a.ty).or(narrow(b.ty));
            (wrap_as(a, width)?, wrap_as(b, width)?)
        } else {
            (a, b)
        };
        let depth = a.depth.max(b.depth) + 1;
        if depth > MAX_DEPTH {
            return Err(too_deep(at.op, false));
        }
        let span = at.whole;
        let literal = if let (Some(a), Some(b)) = (a.narrow_literal, b.narrow_literal)
            && let Some(ConstValue::Wide(value)) = crate::const_expr::wide_binary(rule, a, b)
        {
            Some(value)
        } else {
            None
        };
        let loose = [loose(&a), loose(&b)];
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
                _ => (crate::const_division::kind(op, a.lo, b.lo), 0),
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
        out.unwrapped = overflows(op, ty, loose);
        out.depth = depth + extra;
        Ok(out)
    }
}
