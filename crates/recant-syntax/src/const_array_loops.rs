use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::RawStmt;
use crate::read::Reader;
use crate::scoped::desugar;
use crate::types::ScalarType;
use crate::wide64::lit;
use recant_ast::ast::{Expr, ExprKind, ShiftOp};
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

impl Reader<'_> {
    pub(crate) fn const_table_loop(
        &self,
        body: &Cst,
        index: &Cst,
        range: (u32, u32),
        reversed: bool,
        ty: ScalarType,
        span: Span,
    ) -> Result<Option<Vec<RawStmt>>, Diagnostic> {
        let (lo, hi) = range;
        if hi < lo || u64::from(hi) - u64::from(lo) >= 4096 || !self.has_table_read(body) {
            return Ok(None);
        }
        let count = hi - lo + 1;
        if self.table_iterations.get().saturating_add(count) > 4096 {
            return Ok(None);
        }
        self.table_iterations
            .set(self.table_iterations.get() + count);
        let slot = self.locals.borrow_mut().open(&self.name(index)?, true, ty);
        let mut out = Vec::new();
        for step in 0..count {
            let value = if reversed { hi - step } else { lo + step };
            self.locals
                .borrow_mut()
                .constant_indices
                .insert(slot.text.clone(), value);
            let body = self.stmts(body)?;
            out.extend(desugar::local(
                &slot,
                lit(value, span),
                body,
                lit(value, span),
                span,
            ));
        }
        let mut locals = self.locals.borrow_mut();
        locals.constant_indices.remove(&slot.text);
        locals.close();
        Ok(Some(out))
    }

    fn has_table_read(&self, n: &Cst) -> bool {
        n.rule == Rule::ArrayElement && self.is_const_array_index(n)
            || n.kids.iter().any(|child| self.has_table_read(child))
    }
}

pub(crate) fn constant(expr: &Expr) -> Option<u32> {
    match &expr.kind {
        ExprKind::Lit(v) => Some(*v),
        ExprKind::Bin(op, a, b) => op.word(constant(a)?, constant(b)?),
        ExprKind::Not(a) => Some(u32::from(constant(a)? == 0)),
        ExprKind::Shift(op, a, k) => Some(match op {
            ShiftOp::Left => constant(a)?.checked_shl(*k).unwrap_or(0),
            ShiftOp::Right => constant(a)?.checked_shr(*k).unwrap_or(0),
        }),
        ExprKind::Wide(lane, args) => {
            let [a0, a1, b0, b1] = &**args;
            lane.word([constant(a0)?, constant(a1)?, constant(b0)?, constant(b1)?])
        }
        ExprKind::Var(_) => None,
    }
}
