use crate::const_fn::invalid;
use crate::engine::Cst;
use crate::for_loops::{ascending, bin, lit};
use crate::params::RawStmt;
use crate::read::Reader;
use crate::scoped::desugar;
use crate::strided_range::Modifiers;
use crate::types::ScalarType;
use recant_ast::ast::{BinOp, Expr, ExprKind, Name, ShiftOp, UpdateOp};
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

impl Reader<'_> {
    pub(crate) fn unroll_strided(
        &self,
        body: &Cst,
        index: &Cst,
        sequence: crate::strided_range::Sequence,
        ty: ScalarType,
        span: Span,
    ) -> Result<Vec<RawStmt>, Diagnostic> {
        if sequence.count > 4096 || self.table_iterations.get() as i128 + sequence.count > 4096 {
            return Err(invalid(
                span,
                "constant loop exceeds 4096 expanded iterations",
            ));
        }
        self.table_iterations
            .set(self.table_iterations.get() + sequence.count as u32);
        let slot = self.locals.borrow_mut().open(&self.name(index)?, true, ty);
        let mut out = Vec::new();
        for index in 0..sequence.count.max(1) {
            let value = sequence.at(index) as u32;
            self.locals
                .borrow_mut()
                .constant_indices
                .insert(slot.text.clone(), value);
            let body = self.stmts(body)?;
            if sequence.count > 0 {
                out.extend(desugar::local(
                    &slot,
                    lit(value, span),
                    body,
                    lit(value, span),
                    span,
                ));
            }
        }
        self.locals.borrow_mut().constant_indices.remove(&slot.text);
        self.locals.borrow_mut().close();
        Ok(out)
    }

    pub(crate) fn strided_runtime(
        &self,
        slot: &Name,
        bounds: (Expr, Expr, bool),
        stride: u32,
        mods: &Modifiers,
        body: Vec<RawStmt>,
        span: Span,
    ) -> Vec<RawStmt> {
        let (lo, hi, exclusive) = bounds;
        let last = if exclusive {
            bin(BinOp::Sub, hi, lit(1, span), span)
        } else {
            hi
        };
        let distance = bin(BinOp::Sub, last.clone(), lo.clone(), span);
        let count = bin(
            BinOp::Add,
            bin(BinOp::Div, distance, lit(stride, span), span),
            lit(1, span),
            span,
        );
        let idx = self.locals.borrow_mut().fresh_temp("stride_index", span);
        let index = Expr {
            kind: ExprKind::Var(idx.clone()),
            span,
        };
        let offset = |index| {
            if stride.is_power_of_two() {
                Expr {
                    kind: ExprKind::Shift(ShiftOp::Left, Box::new(index), stride.trailing_zeros()),
                    span,
                }
            } else {
                bin(BinOp::Mul, index, lit(stride, span), span)
            }
        };
        let value = if mods.reversed {
            let start = if mods.reverse_first {
                last
            } else {
                bin(
                    BinOp::Add,
                    lo,
                    offset(bin(BinOp::Sub, count.clone(), lit(1, span), span)),
                    span,
                )
            };
            bin(BinOp::Sub, start, offset(index), span)
        } else {
            bin(BinOp::Add, lo, offset(index), span)
        };
        let body = vec![RawStmt::PendingWith(Box::new(
            crate::read_with::PendingWith {
                block: crate::with_uncompute::WithBlock {
                    initializers: vec![span],
                    pattern: None,
                    setup: vec![desugar::update(UpdateOp::Xor, slot, value, span)],
                    body,
                    lets: vec![slot.text.clone()],
                    inner: Default::default(),
                    sources: Default::default(),
                    span,
                },
                lets: vec![slot.clone()],
            },
        ))];
        ascending(&idx, lit(0, span), count, body, true, span)
    }
}
