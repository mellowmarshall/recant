use crate::params::{RawProc, RawStmt};
use crate::read_with::PendingWith;
use crate::scoped::desugar;
use crate::with_invert;
use crate::with_uncompute::WithBlock;
use recant_ast::ast::{BinOp, Expr, ExprKind, Name, UpdateOp};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

const MAX_BITS: u32 = 8192;
const WORD_BITS: u32 = u32::BITS;

type Mutates<'a> = dyn FnMut(&Expr, &[RawStmt], &[RawStmt], Span) -> bool + 'a;

pub(crate) fn has_pending(body: &[RawStmt]) -> bool {
    body.iter().any(|s| match s {
        RawStmt::PendingWith(_) => true,
        RawStmt::If { t, f, .. } => has_pending(t) || has_pending(f),
        RawStmt::Loop { b, r, .. } => has_pending(b) || has_pending(r),
        _ => false,
    })
}

pub(crate) fn resolve(
    proc: &mut RawProc,
    slots: &mut Vec<Name>,
    mutates: &mut Mutates<'_>,
    report: &mut dyn FnMut(Diagnostic),
) {
    let mut pass = Pass {
        slots,
        mutates,
        report,
        withs: &mut proc.withs,
    };
    proc.body = pass.walk(
        std::mem::take(&mut proc.body),
        None,
        &Iterations::once(proc.span),
    );
}

struct Pass<'a, 'b> {
    slots: &'a mut Vec<Name>,
    mutates: &'a mut Mutates<'b>,
    report: &'a mut dyn FnMut(Diagnostic),
    withs: &'a mut Vec<WithBlock>,
}

#[derive(Default)]
struct Tokens {
    words: Vec<Name>,
    bits: u32,
}

struct Iterations {
    n: u32,
    offset: Expr,
}

impl Iterations {
    fn once(span: Span) -> Self {
        Self {
            n: 1,
            offset: lit(0, span),
        }
    }

    fn nested(&self, i: &Name, lo: u32, hi: u32) -> Self {
        let span = i.span;
        let n = hi.saturating_sub(lo).saturating_add(1);
        let local = bin(BinOp::Sub, variable(i), lit(lo, span));
        let offset = if self.n == 1 {
            local
        } else {
            bin(
                BinOp::Add,
                bin(BinOp::Mul, self.offset.clone(), lit(n, span)),
                local,
            )
        };
        Self {
            n: self.n.saturating_mul(n),
            offset,
        }
    }
}

impl Pass<'_, '_> {
    fn walk(
        &mut self,
        seq: Vec<RawStmt>,
        mut tokens: Option<&mut Tokens>,
        iter: &Iterations,
    ) -> Vec<RawStmt> {
        let mut out = Vec::new();
        for mut s in seq {
            match &mut s {
                RawStmt::PendingWith(_) => {
                    let RawStmt::PendingWith(w) = s else {
                        unreachable!()
                    };
                    out.extend(self.with(*w, tokens.as_deref_mut(), iter));
                    continue;
                }
                RawStmt::If {
                    c,
                    t,
                    f,
                    d,
                    fi_span,
                    ..
                } => {
                    let needs_token =
                        tokens.is_some() && d.is_none() && (self.mutates)(c, t, f, *fi_span);
                    *t = self.walk(std::mem::take(t), tokens.as_deref_mut(), iter);
                    *f = self.walk(std::mem::take(f), tokens.as_deref_mut(), iter);
                    if needs_token && let Some(tokens) = tokens.as_deref_mut() {
                        *d = self.pebble(t, tokens, iter, *fi_span);
                    }
                }
                RawStmt::Loop { b, r, counted, .. } => {
                    if let Some((i, lo, hi)) = counted {
                        let nested = iter.nested(i, *lo, *hi);
                        *b = self.walk(std::mem::take(b), tokens.as_deref_mut(), &nested);
                    } else {
                        *b = self.walk(std::mem::take(b), None, iter);
                    }
                    *r = self.walk(std::mem::take(r), None, iter);
                }
                _ => {}
            }
            out.push(s);
        }
        out
    }

    fn with(
        &mut self,
        PendingWith {
            mut block,
            mut lets,
        }: PendingWith,
        mut enclosing: Option<&mut Tokens>,
        enclosing_iter: &Iterations,
    ) -> Vec<RawStmt> {
        let first = self.slots.len();
        let mut tokens = Tokens::default();
        let iter = Iterations::once(block.span);
        block.setup = self.walk(block.setup, Some(&mut tokens), &iter);
        block.body = self.walk(block.body, enclosing.as_deref_mut(), enclosing_iter);
        for slot in &self.slots[first..] {
            if !tokens.words.contains(slot)
                && !enclosing
                    .as_ref()
                    .is_some_and(|outer| outer.words.contains(slot))
            {
                block.inner.insert(slot.text.clone());
            }
        }
        block
            .lets
            .extend(tokens.words.iter().map(|word| word.text.clone()));
        lets.extend(tokens.words);
        if let Some(d) =
            crate::read_with::expansion_limit(&block.setup, &block.body, lets.len(), block.span)
        {
            (self.report)(d);
            return Vec::new();
        }
        let out = with_invert::lower(&lets, block.setup.clone(), block.body.clone(), block.span);
        self.withs.push(block);
        out
    }

    fn pebble(
        &mut self,
        then: &mut Vec<RawStmt>,
        tokens: &mut Tokens,
        iter: &Iterations,
        span: Span,
    ) -> Option<Expr> {
        let first = tokens.bits;
        let end = first.saturating_add(iter.n);
        if end > MAX_BITS {
            (self.report)(Diagnostic::new(
                Code::TooDeep,
                span,
                format!("this with setup needs more than {MAX_BITS} branch-token bits"),
            ));
            return Some(lit(0, span));
        }
        tokens.bits = end;
        while (tokens.words.len() as u32) < end.div_ceil(WORD_BITS) {
            let name = Name {
                text: format!("$branch{}", self.slots.len()),
                span,
            };
            tokens.words.push(name.clone());
            self.slots.push(name);
        }
        let mut parts = Vec::new();
        for word in first / WORD_BITS..end.div_ceil(WORD_BITS) {
            let name = &tokens.words[word as usize];
            let base = word * WORD_BITS;
            let mask = if iter.n == 1 {
                lit(1 << (first - base), span)
            } else {
                let bit = bin(
                    BinOp::Add,
                    iter.offset.clone(),
                    lit(first.wrapping_sub(base), span),
                );
                bin(BinOp::Shl, lit(1, span), bit)
            };
            then.push(desugar::update(UpdateOp::Xor, name, mask.clone(), span));
            parts.push(bin(BinOp::And, variable(name), mask));
        }
        parts.into_iter().reduce(|a, b| bin(BinOp::Or, a, b))
    }
}

fn lit(v: u32, span: Span) -> Expr {
    Expr {
        kind: ExprKind::Lit(v),
        span,
    }
}

fn variable(x: &Name) -> Expr {
    Expr {
        kind: ExprKind::Var(x.clone()),
        span: x.span,
    }
}

fn bin(op: BinOp, a: Expr, b: Expr) -> Expr {
    Expr {
        span: a.span,
        kind: ExprKind::Bin(op, Box::new(a), Box::new(b)),
    }
}
