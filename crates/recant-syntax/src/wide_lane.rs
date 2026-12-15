#![doc = "The 64-bit operations that R-MIR holds as lane nodes: `/`, `%`, `/$`, `%$`, `*^` and `*^$` on 64-bit operands, and their core form `op.half(a0, a1, b0, b1)`."]

use crate::engine::Cst;
use crate::grammar::Rule;
use crate::read::{Reader, kids};
use crate::read_expr::Value;
use crate::types::{ExprType, ScalarType};
use crate::wide_expr::mismatch;
use crate::wide64::{Pair, lit};
use recant_ast::ast::{BinOp, Expr, ExprKind, Lane, WideOp};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

pub(crate) fn operation(rule: Rule, op: Option<BinOp>) -> Option<WideOp> {
    Some(match (rule, op) {
        (_, Some(BinOp::Div)) => WideOp::Div,
        (_, Some(BinOp::Rem)) => WideOp::Rem,
        (_, Some(BinOp::SDiv)) => WideOp::SDiv,
        (_, Some(BinOp::SRem)) => WideOp::SRem,
        (Rule::HighTimes, None) => WideOp::MulHi,
        (Rule::SignedHighTimes, None) => WideOp::SMulHi,
        _ => return None,
    })
}

fn node(lane: Lane, args: [Expr; 4], span: Span) -> Expr {
    let words = args.each_ref().map(|a| match a.kind {
        ExprKind::Lit(w) => Some(w),
        _ => None,
    });
    if let [Some(a0), Some(a1), Some(b0), Some(b1)] = words
        && let Some(w) = lane.word([a0, a1, b0, b1])
    {
        return lit(w, span);
    }
    Expr {
        kind: ExprKind::Wide(lane, Box::new(args)),
        span,
    }
}

pub(crate) fn lanes(
    op: WideOp,
    ty: ScalarType,
    [a0, a1]: Pair,
    [b0, b1]: Pair,
    span: Span,
) -> Result<Pair, Diagnostic> {
    if op.is_signed() != ty.is_signed() {
        return Err(mismatch(
            span,
            "use /$, %$ and *^$ for signed integers and /, % and *^ for unsigned integers",
        ));
    }
    let args = [a0, a1, b0, b1];
    Ok([false, true].map(|hi| node(Lane { op, hi }, args.clone(), span)))
}

impl Reader<'_> {
    pub(crate) fn wide_binary(
        &self,
        (rule, op): (Rule, Option<BinOp>),
        a: Value,
        b: Value,
        hint: Option<ScalarType>,
        span: Span,
    ) -> Result<Value, Diagnostic> {
        if operation(rule, op).is_some_and(WideOp::is_partial) {
            let taint = a.taint.clone().or(b.taint.clone());
            let what = "the validity check of this division";
            self.locals.borrow_mut().secret_control(&taint, what);
        }
        let modern = crate::edition::is_modern(self.toks);
        crate::wide_expr::binary((rule, op), a, b, (hint, modern), span)
    }

    pub(crate) fn lane_operation(
        &self,
        n: &Cst,
        atoms: &impl Fn(&Cst) -> Option<Value>,
        span: Span,
    ) -> Result<Value, Diagnostic> {
        let (ops, names) = (kids(n, Rule::LaneName), kids(n, Rule::Identifier));
        let exprs = kids(n, Rule::Expression);
        let ([op], [half], [_, _, _, _]) = (&ops[..], &names[..], &exprs[..]) else {
            return Err(self.odd(n));
        };
        let unknown = |n: &Cst, what: &str| {
            Diagnostic::new(Code::Syntax, self.span(n), format!("unknown {what}"))
        };
        let op_name = self.toks.get(op.start).map_or("", |t| t.text.as_str());
        let op = WideOp::ALL
            .into_iter()
            .find(|o| o.spelling() == op_name)
            .ok_or_else(|| self.odd(op))?;
        let hi = match self.name(half)?.text.as_str() {
            "lo" => false,
            "hi" => true,
            _ => return Err(unknown(half, "lane, expected `lo` or `hi`")),
        };
        let mut taint = None;
        let mut args = Vec::with_capacity(4);
        for e in exprs {
            let value = crate::narrow_wrap::wrap(self.read_value_atoms(e, None, atoms)?)?;
            if value.hi.is_some() {
                return Err(mismatch(self.span(e), "a lane operand is one 32-bit word"));
            }
            taint = taint.or(value.taint);
            args.push(value.lo);
        }
        if op.is_partial() {
            let mut locals = self.locals.borrow_mut();
            locals.secret_control(&taint, "the validity check of this division");
        }
        let Ok(args) = <[Expr; 4]>::try_from(args) else {
            return Err(self.odd(n));
        };
        let expr = node(Lane { op, hi }, args, span);
        Ok(Value::word(expr, ExprType::Known(ScalarType::Word), taint))
    }
}
