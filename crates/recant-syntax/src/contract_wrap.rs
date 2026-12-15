use crate::engine::MAX_DEPTH;
use crate::grammar::Rule;
use crate::narrow_wrap::{levels, narrow, overflows, reads_high};
use crate::read::too_deep;
use crate::signed::{self, At};
use crate::types::{ExprType, ScalarType};
use recant_ast::ast::{BinOp, ShiftOp};
use recant_ast::contracts::Term;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) struct Side {
    pub(crate) term: Term,
    ty: ExprType,
    pub(crate) depth: usize,
    unwrapped: bool,
}

impl Side {
    pub(crate) fn new(term: Term, ty: ExprType, depth: usize, unwrapped: bool) -> Side {
        Side {
            term,
            ty,
            depth,
            unwrapped,
        }
    }

    fn wrap(mut self, width: Option<ScalarType>, span: Span) -> Result<Side, Diagnostic> {
        let Some(ty) = width.filter(|_| self.unwrapped) else {
            return Ok(self);
        };
        self.depth += levels(ty);
        if self.depth > MAX_DEPTH {
            return Err(too_deep(span, false));
        }
        self.term = match ty {
            ScalarType::U8 | ScalarType::U16 => {
                let mask = if ty == ScalarType::U8 { 255 } else { 65535 };
                Term::Bin(BinOp::And, Box::new(self.term), Box::new(Term::Lit(mask)))
            }
            _ => {
                let amount = if ty == ScalarType::I8 { 24 } else { 16 };
                let shifted = Term::Shift(ShiftOp::Left, Box::new(self.term), amount);
                signed::shift_right(
                    shifted,
                    amount,
                    At {
                        op: span,
                        whole: span,
                    },
                )
            }
        };
        self.unwrapped = false;
        Ok(self)
    }

    pub(crate) fn wrapped(self, span: Span) -> Result<Side, Diagnostic> {
        let width = narrow(self.ty);
        self.wrap(width, span)
    }

    fn wide(&self) -> bool {
        self.unwrapped || matches!(self.ty, ExprType::UntypedInt(_))
    }
}

pub(crate) fn operands(
    rule: Rule,
    op: Option<BinOp>,
    (a, b): (Side, Side),
    span: Span,
) -> Result<(Side, Side), Diagnostic> {
    if op.is_some_and(BinOp::is_shift) {
        let a = if reads_high(rule, op) {
            a.wrapped(span)?
        } else {
            a
        };
        return Ok((a, b.wrapped(span)?));
    }
    if !reads_high(rule, op) {
        return Ok((a, b));
    }
    let width = narrow(a.ty).or(narrow(b.ty));
    Ok((a.wrap(width, span)?, b.wrap(width, span)?))
}

pub(crate) fn unwrapped(op: BinOp, ty: ExprType, a: &Side, b: &Side) -> bool {
    overflows(Some(op), ty, [a.wide(), b.wide()])
}
