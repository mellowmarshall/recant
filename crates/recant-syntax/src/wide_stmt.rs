use crate::arrays::ArrayAccessKind;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::RawStmt;
use crate::read::{Reader, kids};
use crate::scoped::{Locals, desugar};
use crate::types::ScalarType;
use crate::wide_expr;
use crate::wide64::{bin, lit, var};
use recant_ast::ast::{BinOp, Expr, MemOp, Name, Stmt, StmtKind, UpdateOp};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

impl Reader<'_> {
    pub(crate) fn wide_update(
        &self,
        op: UpdateOp,
        target: &Name,
        ty: ScalarType,
        rhs: &Cst,
        span: Span,
    ) -> Result<Vec<RawStmt>, Diagnostic> {
        let rotate = matches!(op, UpdateOp::Rotl | UpdateOp::Rotr);
        if rotate && ty.is_fixed() {
            return Err(wide_expr::mismatch(
                span,
                format!("rotation cannot be used on fixed-point `{}`", ty.name()),
            ));
        }
        let rhs = crate::narrow_wrap::wrap(self.read_value(rhs, (!rotate).then_some(ty))?)?;
        let locals = &mut *self.locals.borrow_mut();
        locals.secret_update_wide(op, target, &rhs.taint);
        let pair = locals.wide_words(target);
        let operand = if rotate {
            wide_expr::count(rhs, span)?
        } else {
            wide_expr::assign(rhs, ty, span)?
        };
        update_pair(op, pair, operand, span)
    }

    pub(crate) fn wide_array_update(
        &self,
        op: UpdateOp,
        array: Name,
        index: Expr,
        ty: ScalarType,
        rhs: &Cst,
        span: Span,
    ) -> Result<Vec<RawStmt>, Diagnostic> {
        let rotate = matches!(op, UpdateOp::Rotl | UpdateOp::Rotr);
        if rotate && ty.is_fixed() {
            return Err(wide_expr::mismatch(
                span,
                format!("rotation cannot be used on fixed-point `{}`", ty.name()),
            ));
        }
        let rhs = crate::narrow_wrap::wrap(self.read_value(rhs, (!rotate).then_some(ty))?)?;
        let locals = &mut *self.locals.borrow_mut();
        locals.secret_update(op, &array, &rhs.taint, true);
        let operand = if rotate {
            wide_expr::count(rhs, span)?
        } else {
            wide_expr::assign(rhs, ty, span)?
        };
        let pair = [
            locals.fresh_temp("$arr_lo", span),
            locals.fresh_temp("$arr_hi", span),
        ];
        let exchange = mem_pair(MemOp::Exch, pair.clone(), array, index, span)?;
        let zero = |word| desugar::assert(bin(BinOp::Eq, var(word), lit(0, span), span), span);
        let mut out: Vec<_> = pair.iter().map(zero).collect();
        out.extend(exchange.iter().cloned());
        out.extend(update_pair(op, pair.clone(), operand, span)?);
        out.extend(exchange);
        out.extend(pair.iter().map(zero));
        Ok(out)
    }

    pub(crate) fn wide_local(&self, n: &Cst, ty: ScalarType) -> Result<Vec<RawStmt>, Diagnostic> {
        let ([init, finish], [body], [x, y]) = (
            &kids(n, Rule::Expression)[..],
            &kids(n, Rule::Statements)[..],
            &kids(n, Rule::Identifier)[..],
        ) else {
            return Err(self.odd(n));
        };
        let span = self.span(n);
        let (x, y) = (self.name(x)?, self.name(y)?);
        let init_first = self.locals.borrow().slot_count();
        let (init_val, init_reads) = self.capture_reads(|| self.read_value(init, Some(ty)))?;
        let init_taint = init_val.taint.clone();
        let [init_lo, init_hi] = wide_expr::assign(init_val, ty, span)?;
        let (slot, [lo, hi]) = {
            let mut locals = self.locals.borrow_mut();
            let slot = locals.open(&x, false, ty);
            let pair = locals.wide_words(&slot);
            if self.secret(n) {
                mark_secret(&mut locals, &slot, &pair);
            }
            (slot, pair)
        };
        let init_stmts = self.wrap_reads(
            init_reads,
            vec![
                desugar::update(UpdateOp::Xor, &lo, init_lo, span),
                desugar::update(UpdateOp::Xor, &hi, init_hi, span),
            ],
            init_first,
            self.span(init),
        )?;
        let body = self.stmts(body)?;
        self.locals.borrow_mut().delocal(&x, &y);
        let finish_first = self.locals.borrow().slot_count();
        let (finish_val, finish_reads) =
            self.capture_reads(|| self.read_value(finish, Some(ty)))?;
        let finish_taint = finish_val.taint.clone();
        let [final_lo, final_hi] = wide_expr::assign(finish_val, ty, span)?;
        let mut locals = self.locals.borrow_mut();
        locals.secret_init(&slot, "this local", [&init_taint, &finish_taint]);
        locals.close();
        drop(locals);
        let finish_stmts = self.wrap_reads(
            finish_reads,
            vec![
                desugar::update(UpdateOp::Xor, &hi, final_hi, span),
                desugar::update(UpdateOp::Xor, &lo, final_lo, span),
            ],
            finish_first,
            self.span(finish),
        )?;
        let mut out = vec![desugar::zero(&lo, span), desugar::zero(&hi, span)];
        out.extend(init_stmts);
        out.extend(body);
        out.extend(finish_stmts);
        out.extend([desugar::zero(&hi, span), desugar::zero(&lo, span)]);
        Ok(out)
    }
}

pub(crate) fn mark_secret(locals: &mut Locals, slot: &Name, words: &[Name; 2]) {
    locals.mark_secret(slot);
    for word in words {
        locals.mark_secret(word);
    }
}

pub(crate) fn mem_pair(
    op: MemOp,
    pair: [Name; 2],
    array: Name,
    index: Expr,
    span: Span,
) -> Result<Vec<RawStmt>, Diagnostic> {
    for word in &pair {
        if let Some(at) = crate::arrays::expr_occurs(&word.text, &index) {
            return Err(Diagnostic::new(
                Code::SelfUpdate,
                at,
                "array address reads the 64-bit destination",
            ));
        }
    }
    Ok(pair
        .into_iter()
        .enumerate()
        .map(|(lane, x)| RawStmt::ArrayAccess {
            kind: ArrayAccessKind::Mem {
                op,
                x,
                lane: lane as u32,
            },
            array: array.clone(),
            index: index.clone(),
            inverted: false,
            span,
        })
        .collect())
}

pub(crate) fn update_pair(
    op: UpdateOp,
    [lo, hi]: [Name; 2],
    [a, b]: [Expr; 2],
    span: Span,
) -> Result<Vec<RawStmt>, Diagnostic> {
    for target in [&lo, &hi] {
        if let Some(at) = [&a, &b]
            .iter()
            .find_map(|e| crate::arrays::expr_occurs(&target.text, e))
        {
            return Err(Diagnostic::new(
                Code::SelfUpdate,
                at,
                "the update reads its 64-bit destination",
            ));
        }
    }
    let update = |op, x, e| desugar::update(op, x, e, span);
    Ok(match op {
        UpdateOp::Xor => vec![update(op, &lo, a), update(op, &hi, b)],
        UpdateOp::Add | UpdateOp::Sub => {
            let carry = bin(BinOp::Lt, var(&lo), a.clone(), span);
            let high = update(op, &hi, bin(BinOp::Add, b, carry, span));
            let low = update(op, &lo, a);
            if op == UpdateOp::Add {
                vec![low, high]
            } else {
                vec![high, low]
            }
        }
        UpdateOp::Rotl | UpdateOp::Rotr => rotate(op, &lo, &hi, a, span),
    })
}

fn rotate(op: UpdateOp, lo: &Name, hi: &Name, amount: Expr, span: Span) -> Vec<RawStmt> {
    let amount = if op == UpdateOp::Rotr {
        bin(BinOp::Sub, lit(0, span), amount, span)
    } else {
        amount
    };
    let shift = bin(BinOp::And, amount.clone(), lit(31, span), span);
    let swap_all = bin(
        BinOp::And,
        bin(BinOp::Shr, amount, lit(5, span), span),
        lit(1, span),
        span,
    );
    let low_mask = bin(
        BinOp::Sub,
        bin(BinOp::Shl, lit(1, span), shift.clone(), span),
        lit(1, span),
        span,
    );
    let mask = bin(
        BinOp::Xor,
        low_mask,
        bin(BinOp::Sub, lit(0, span), swap_all, span),
        span,
    );
    let masked = |x| bin(BinOp::And, var(x), mask.clone(), span);
    vec![
        desugar::update(UpdateOp::Rotl, lo, shift.clone(), span),
        desugar::update(UpdateOp::Rotl, hi, shift, span),
        desugar::update(UpdateOp::Xor, lo, masked(hi), span),
        desugar::update(UpdateOp::Xor, hi, masked(lo), span),
        desugar::update(UpdateOp::Xor, lo, masked(hi), span),
    ]
}

pub(crate) fn core(kind: StmtKind, span: Span) -> RawStmt {
    RawStmt::Core(Stmt { kind, span })
}
