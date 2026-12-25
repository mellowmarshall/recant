use crate::engine::Cst;
use crate::grammar::Rule;
use crate::match_indexed::{Guard, guarded};
use crate::params::RawStmt;
use crate::read::{Reader, kids};
use crate::scoped::desugar;
use crate::wide64::{bin, lit, var};
use recant_ast::ast::{BinOp, Expr, ExprKind, StmtKind, UpdateOp};
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) struct ArmGuard {
    expr: Expr,
    reads: Vec<RawStmt>,
    first: usize,
}

pub(crate) fn has_guard(arm: &Cst) -> bool {
    !kids(arm, Rule::MatchGuard).is_empty()
}

impl Reader<'_> {
    pub(crate) fn arm_guard(&self, arm: &Cst) -> Result<Option<ArmGuard>, Diagnostic> {
        let Some(guard) = kids(arm, Rule::MatchGuard).first().copied() else {
            return Ok(None);
        };
        let [node] = kids(guard, Rule::Expression)[..] else {
            return Err(self.odd(guard));
        };
        let first = self.locals.borrow().slot_count();
        let ((expr, ty, taint), reads) = self.capture_reads(|| self.expr_typed(node))?;
        let mut locals = self.locals.borrow_mut();
        locals.secret_control(&taint, "the guard of this match arm");
        crate::typecheck_stmt::check_cond(ty, expr.span, &mut locals.errors);
        Ok(Some(ArmGuard {
            expr: truth(expr),
            reads,
            first,
        }))
    }

    pub(crate) fn guarded_arm(
        &self,
        pattern: Option<Expr>,
        guard: Option<ArmGuard>,
        body: Vec<RawStmt>,
        rest: Vec<RawStmt>,
        span: Span,
    ) -> Result<Vec<RawStmt>, Diagnostic> {
        let Some(guard) = guard else {
            let c = pattern.unwrap_or_else(|| lit(1, span));
            return Ok(vec![branch(c, body, rest, None, span)]);
        };
        if guard.reads.is_empty() && !(pattern.is_some() && has_partial(&guard.expr)) {
            let c = match pattern {
                Some(pattern) => bin(BinOp::And, pattern, guard.expr, span),
                None => guard.expr,
            };
            return Ok(vec![branch(c, body, rest, None, span)]);
        }
        let taken = self.locals.borrow_mut().fresh_temp("$match_guard", span);
        let stage = || -> Result<Vec<RawStmt>, Diagnostic> {
            let set = vec![desugar::update(
                UpdateOp::Xor,
                &taken,
                guard.expr.clone(),
                span,
            )];
            let set = self.wrap_reads(guard.reads.clone(), set, guard.first, span)?;
            Ok(match &pattern {
                Some(pattern) => vec![branch(
                    pattern.clone(),
                    set,
                    vec![crate::wide_stmt::core(StmtKind::Skip, span)],
                    None,
                    span,
                )],
                None => set,
            })
        };
        let mut out = vec![desugar::zero(&taken, span)];
        out.extend(stage()?);
        out.push(branch(var(&taken), body, rest, Some(var(&taken)), span));
        out.extend(stage()?);
        out.push(desugar::zero(&taken, span));
        let preserved = match pattern {
            Some(pattern) => bin(BinOp::Or, pattern, guard.expr, span),
            None => guard.expr,
        };
        Ok(guarded(
            Vec::new(),
            out,
            Vec::new(),
            Guard::Condition {
                expr: preserved,
                reads: guard.reads,
            },
            span,
        ))
    }
}

fn has_partial(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Lit(_) | ExprKind::Var(_) => false,
        ExprKind::Not(inner) | ExprKind::Shift(_, inner, _) => has_partial(inner),
        ExprKind::Bin(op, a, b) => op.is_partial() || has_partial(a) || has_partial(b),
        ExprKind::Wide(lane, args) => lane.op.is_partial() || args.iter().any(has_partial),
    }
}

fn truth(expr: Expr) -> Expr {
    if matches!(
        expr.kind,
        ExprKind::Not(_) | ExprKind::Bin(BinOp::Eq | BinOp::Lt, _, _)
    ) {
        return expr;
    }
    let span = expr.span;
    Expr {
        kind: ExprKind::Not(Box::new(bin(BinOp::Eq, expr, lit(0, span), span))),
        span,
    }
}

fn branch(c: Expr, t: Vec<RawStmt>, f: Vec<RawStmt>, d: Option<Expr>, span: Span) -> RawStmt {
    RawStmt::If {
        for_bounds: false,
        c,
        t,
        f,
        d,
        fi_span: span,
        span,
    }
}
