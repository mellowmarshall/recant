use crate::arrays::ArrayAccessKind;
use crate::composite_places::{Leaf, bare_place};
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::RawStmt;
use crate::read::Reader;
use crate::scoped::desugar;
use crate::types::ScalarType;
use crate::wide64::{lit, var};
use recant_ast::ast::{Expr, MemOp, Name, StmtKind, UpdateOp};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

impl Reader<'_> {
    pub(crate) fn bulk_swap(
        &self,
        left: &Cst,
        right: &Cst,
        span: Span,
    ) -> Result<Option<Vec<RawStmt>>, Diagnostic> {
        if left.rule != Rule::Place || right.rule != Rule::Place {
            return Ok(None);
        }
        let Some(a) = self.whole_composite(left)? else {
            return Ok(None);
        };
        let b = self.whole_composite(right)?.ok_or_else(|| mismatch(span))?;
        if a.overlaps(&b) {
            return Err(Diagnostic::new(
                if a.is_array() || a.is_tuple() {
                    Code::SelfUpdate
                } else {
                    Code::SelfSwap
                },
                span,
                "swap operands overlap",
            ));
        }
        a.check_match(&b, span)?;
        let mut out = Vec::new();
        for (a, b) in a.leaves.iter().zip(&b.leaves) {
            self.locals
                .borrow_mut()
                .secret_move(&a.words[0], &b.words[0], false, span);
            if let Some(len) = a.len {
                let scratch = self.bulk_scratch(a, span);
                let zero: Vec<_> = scratch.iter().map(|n| desugar::zero(n, span)).collect();
                out.extend(zero.clone());
                for k in 0..len {
                    let ax = access(MemOp::Exch, &scratch, a, lit(k, span), span)?;
                    let bx = access(MemOp::Exch, &scratch, b, lit(k, span), span)?;
                    out.extend(ax.clone());
                    out.extend(bx);
                    out.extend(ax);
                }
                out.extend(zero);
            } else {
                out.extend(a.words.iter().zip(&b.words).map(|(x, y)| {
                    crate::wide_stmt::core(StmtKind::Swap(x.clone(), y.clone()), span)
                }));
            }
        }
        Ok(Some(out))
    }

    pub(crate) fn bulk_update(
        &self,
        left: &Cst,
        rhs: &Cst,
        op: UpdateOp,
        span: Span,
    ) -> Result<Option<Vec<RawStmt>>, Diagnostic> {
        if !crate::edition::is_modern(self.toks) {
            return Ok(None);
        }
        let Some(a) = self.whole_composite(left)? else {
            return Ok(None);
        };
        let rhs = bare_place(rhs).ok_or_else(|| mismatch(span))?;
        let b = self.whole_composite(rhs)?.ok_or_else(|| mismatch(span))?;
        if a.overlaps(&b) {
            return Err(Diagnostic::new(
                Code::SelfUpdate,
                span,
                "bulk update operands overlap",
            ));
        }
        a.check_match(&b, span)?;
        if a.has_enum || b.has_enum {
            return Err(Diagnostic::new(
                Code::StructKind,
                span,
                "bulk updates cannot modify enums or records containing enums",
            ));
        }
        if matches!(op, UpdateOp::Rotl | UpdateOp::Rotr)
            || op != UpdateOp::Xor && a.leaves.iter().any(|l| l.ty == ScalarType::Bool)
        {
            return Err(mismatch(span));
        }
        let mut out = Vec::new();
        for (a, b) in a.leaves.iter().zip(&b.leaves) {
            self.locals
                .borrow_mut()
                .secret_move(&a.words[0], &b.words[0], true, span);
            if let Some(len) = a.len {
                let source = self.bulk_scratch(b, span);
                let target = self.bulk_scratch(a, span);
                let zero: Vec<_> = source
                    .iter()
                    .chain(&target)
                    .map(|n| desugar::zero(n, span))
                    .collect();
                out.extend(zero.clone());
                for k in 0..len {
                    let load = access(MemOp::Xor, &source, b, lit(k, span), span)?;
                    let exchange = access(MemOp::Exch, &target, a, lit(k, span), span)?;
                    out.extend(load.clone());
                    out.extend(exchange.clone());
                    out.extend(update(op, &target, &source, span)?);
                    out.extend(exchange);
                    out.extend(load);
                }
                out.extend(zero);
            } else {
                out.extend(update(op, &a.words, &b.words, span)?);
            }
        }
        Ok(Some(out))
    }

    pub(crate) fn bulk_burn(
        &self,
        place: &Cst,
        span: Span,
    ) -> Result<Option<Vec<RawStmt>>, Diagnostic> {
        if !crate::edition::is_modern(self.toks) {
            return Ok(None);
        }
        let base = self.place(place)?.swap_remove(0).text;
        let locals = self.locals.borrow();
        let structs = &locals.structs;
        let constant = structs.consts.contains_key(&base) || structs.bad_consts.contains(&base);
        let present =
            locals.open.iter().any(|o| o.source == base) || (constant && !locals.is_param(&base));
        drop(locals);
        if present {
            return Ok(None);
        }
        let Some(value) = self.whole_composite(place)? else {
            return Ok(None);
        };
        if value.has_enum {
            return Err(Diagnostic::new(
                Code::StructKind,
                span,
                "burn cannot erase enums or records containing enums",
            ));
        }
        value.check_size(span)?;
        let burn = |words: &[Name]| -> Vec<RawStmt> {
            words
                .iter()
                .map(|x| crate::wide_stmt::core(StmtKind::Burn(x.clone()), span))
                .collect()
        };
        let mut out = Vec::new();
        for leaf in &value.leaves {
            self.locals.borrow_mut().secret_burn(&leaf.words[0]);
            let Some(len) = leaf.len else {
                out.extend(burn(&leaf.words));
                continue;
            };
            let scratch = self.bulk_scratch(leaf, span);
            let zero: Vec<_> = scratch.iter().map(|n| desugar::zero(n, span)).collect();
            out.extend(zero.clone());
            for k in 0..len {
                out.extend(access(MemOp::Exch, &scratch, leaf, lit(k, span), span)?);
                out.extend(burn(&scratch));
            }
            out.extend(zero);
        }
        Ok(Some(out))
    }

    pub(crate) fn bulk_scratch(&self, leaf: &Leaf, span: Span) -> Vec<Name> {
        let mut locals = self.locals.borrow_mut();
        (0..leaf.ty.words())
            .map(|_| {
                let slot = locals.fresh_temp("$bulk", span);
                if locals.is_secret(&leaf.words[0].text) {
                    locals.mark_secret(&slot)
                }
                slot
            })
            .collect()
    }
}

fn mismatch(span: Span) -> Diagnostic {
    Diagnostic::new(
        Code::TypeMismatch,
        span,
        "bulk updates require matching array or struct places and +=, -=, or ^= (bool leaves require ^=)",
    )
}

pub(crate) fn access(
    op: MemOp,
    words: &[Name],
    leaf: &Leaf,
    index: Expr,
    span: Span,
) -> Result<Vec<RawStmt>, Diagnostic> {
    if let [lo, hi] = words {
        crate::wide_stmt::mem_pair(
            op,
            [lo.clone(), hi.clone()],
            leaf.words[0].clone(),
            index,
            span,
        )
    } else {
        Ok(vec![RawStmt::ArrayAccess {
            kind: ArrayAccessKind::Mem {
                op,
                x: words[0].clone(),
                lane: 0,
            },
            array: leaf.words[0].clone(),
            index,
            inverted: false,
            span,
        }])
    }
}

fn update(
    op: UpdateOp,
    target: &[Name],
    source: &[Name],
    span: Span,
) -> Result<Vec<RawStmt>, Diagnostic> {
    if let ([lo, hi], [a, b]) = (target, source) {
        crate::wide_stmt::update_pair(op, [lo.clone(), hi.clone()], [var(a), var(b)], span)
    } else {
        Ok(vec![desugar::update(op, &target[0], var(&source[0]), span)])
    }
}
