use crate::engine::Cst;
use crate::params::RawStmt;
use crate::read::Reader;
use crate::scoped::desugar;
use crate::types::ExprType;
use crate::wide64::{bin, lit, var};
use recant_ast::ast::{BinOp, Expr, ExprKind, StmtKind, UpdateOp};
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

impl Reader<'_> {
    fn if_condition(&self, node: &Cst, context: &str) -> Result<(Expr, ExprType), Diagnostic> {
        let (expr, ty, taint) = self.expr_typed(node)?;
        let mut locals = self.locals.borrow_mut();
        locals.secret_control(&taint, context);
        Ok((expr, ty))
    }

    pub(crate) fn if_reads(
        &self,
        node: &Cst,
        entry: &Cst,
        exit: &[&Cst],
        then: &Cst,
        otherwise: &[&Cst],
        span: Span,
    ) -> Result<Vec<RawStmt>, Diagnostic> {
        let first = self.locals.borrow().slot_count();
        let ((c, c_ty), c_reads) =
            self.capture_reads(|| self.if_condition(entry, "the condition of this `if`"))?;
        let t = self.stmts(then)?;
        let f = match otherwise {
            [other] => self.stmts(other)?,
            _ => vec![crate::wide_stmt::core(StmtKind::Skip, span)],
        };
        let (d, d_reads) = match exit {
            [node] => {
                let (d, reads) = self.capture_reads(|| {
                    if crate::edition::is_modern(self.toks) {
                        self.if_condition(node, "the `fi` assertion of this `if`")
                    } else {
                        self.forbid_reads(self.span(node), "`fi` exit assertions", || {
                            self.if_condition(node, "the `fi` assertion of this `if`")
                        })
                    }
                })?;
                (Some(d), reads)
            }
            _ => (None, Vec::new()),
        };
        let fi_span = if d.is_some() {
            span
        } else {
            self.toks
                .get(node.end.wrapping_sub(1))
                .map_or(span, |t| t.span)
        };
        if !crate::edition::is_modern(self.toks) || c_reads.is_empty() && d_reads.is_empty() {
            let mut locals = self.locals.borrow_mut();
            crate::typecheck_stmt::check_cond(c_ty, c.span, &mut locals.errors);
            if let Some((d, ty)) = &d {
                crate::typecheck_stmt::check_cond(*ty, d.span, &mut locals.errors);
            }
        }
        let d = d.map(|(expr, _)| expr);
        if c_reads.is_empty() && d_reads.is_empty() {
            return Ok(vec![RawStmt::If {
                for_bounds: false,
                c,
                t,
                f,
                d,
                fi_span,
                span,
            }]);
        }
        if !crate::edition::is_modern(self.toks) {
            self.array_reads.borrow_mut().extend(c_reads);
            self.array_reads.borrow_mut().extend(d_reads);
            return Ok(vec![RawStmt::If {
                for_bounds: false,
                c,
                t,
                f,
                d,
                fi_span,
                span,
            }]);
        }
        let guard = d.is_none().then(|| crate::match_indexed::Guard::Condition {
            expr: c.clone(),
            reads: c_reads.clone(),
        });
        let (d, d_reads) = match d {
            Some(d) => (d, d_reads),
            None => (c.clone(), c_reads.clone()),
        };
        let cond = self.locals.borrow_mut().fresh_temp("$if_cond", span);
        let set = |e| {
            vec![desugar::update(
                UpdateOp::Xor,
                &cond,
                Expr {
                    kind: ExprKind::Not(Box::new(bin(BinOp::Eq, e, lit(0, span), span))),
                    span,
                },
                span,
            )]
        };
        let mut out = vec![desugar::zero(&cond, span)];
        out.extend(self.wrap_reads(c_reads, set(c), first, span)?);
        out.push(RawStmt::If {
            for_bounds: false,
            c: var(&cond),
            t,
            f,
            d: Some(var(&cond)),
            fi_span,
            span,
        });
        out.extend(self.wrap_reads(d_reads, set(d), first, span)?);
        out.push(desugar::zero(&cond, span));
        Ok(match guard {
            Some(guard) => crate::match_indexed::guarded(Vec::new(), out, Vec::new(), guard, span),
            None => out,
        })
    }
}
