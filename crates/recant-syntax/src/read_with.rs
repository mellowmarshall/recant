//! Reading `with s do b end` and its `let x [: T] = e` temporaries (Law L6;
//! the lowering is [`crate::with_invert`], the check
//! [`crate::with_uncompute`]).
//!
//! A `let` stands only at the top level of a `with` setup: it is a local
//! slot opened where it stands (so `e` reads neither `x` nor a later `let`,
//! `R-WF-003`, and `x` is new in its scope, `R-WF-007`), typed as a `local`
//! is (`R-WF-027`), in scope for the rest of the setup and the body, and
//! closed at `end`.

use recant_ast::ast::{Name, Stmt, StmtKind};

use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::RawStmt;
use crate::read::{Reader, kids};
use crate::scoped::desugar;
use crate::typecheck_stmt;
use crate::with_uncompute::WithBlock;
use recant_ast::ast::UpdateOp;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

/// Maximum total statements expanded by one `with ... do ... end` block,
/// preventing exponential blowup from deeply nested `with` setups.
const MAX_WITH_STMTS: usize = 8192;

#[derive(Clone, Debug)]
pub(crate) struct PendingWith {
    pub(crate) block: WithBlock,
    pub(crate) lets: Vec<Name>,
}

fn count_core_stmts(s: &Stmt) -> usize {
    match &s.kind {
        StmtKind::If { t, f, .. } => 1usize
            .saturating_add(
                t.iter()
                    .map(count_core_stmts)
                    .fold(0, usize::saturating_add),
            )
            .saturating_add(
                f.iter()
                    .map(count_core_stmts)
                    .fold(0, usize::saturating_add),
            ),
        StmtKind::Loop { b, r, .. } => 1usize
            .saturating_add(
                b.iter()
                    .map(count_core_stmts)
                    .fold(0, usize::saturating_add),
            )
            .saturating_add(
                r.iter()
                    .map(count_core_stmts)
                    .fold(0, usize::saturating_add),
            ),
        _ => 1,
    }
}

fn count_raw_stmts(body: &[RawStmt]) -> usize {
    let mut total = 0usize;
    for s in body {
        match s {
            RawStmt::PendingWith(w) => {
                total = total.saturating_add(expanded_size(
                    &w.block.setup,
                    &w.block.body,
                    w.lets.len(),
                ));
            }
            RawStmt::Core(st) => total = total.saturating_add(count_core_stmts(st)),
            RawStmt::If { t, f, .. } => {
                total = total
                    .saturating_add(1)
                    .saturating_add(count_raw_stmts(t))
                    .saturating_add(count_raw_stmts(f));
            }
            RawStmt::Loop { b, r, .. } => {
                total = total
                    .saturating_add(1)
                    .saturating_add(count_raw_stmts(b))
                    .saturating_add(count_raw_stmts(r));
            }
            RawStmt::Call { .. } | RawStmt::ArrayAccess { .. } => {
                total = total.saturating_add(1);
            }
        }
    }
    total
}

fn expanded_size(setup: &[RawStmt], body: &[RawStmt], lets: usize) -> usize {
    count_raw_stmts(setup)
        .saturating_mul(2)
        .saturating_add(count_raw_stmts(body))
        .saturating_add(lets.saturating_mul(8))
}

pub(crate) fn expansion_limit(
    setup: &[RawStmt],
    body: &[RawStmt],
    lets: usize,
    span: Span,
) -> Option<Diagnostic> {
    (expanded_size(setup, body, lets) > MAX_WITH_STMTS).then(|| {
        Diagnostic::new(
            Code::TooDeep,
            span,
            format!("nested `with` expands past {MAX_WITH_STMTS} statements"),
        )
    })
}

impl Reader<'_> {
    /// `with s do b end` as its core statements; the block is kept for the
    /// L6 check.
    pub(crate) fn with_stmt(&self, s: &Cst, span: Span) -> Result<Vec<RawStmt>, Diagnostic> {
        let [setup_cst, body_cst] = kids(s, Rule::Statements)[..] else {
            return Err(self.odd(s));
        };
        let first_slot = self.locals.borrow().slot_count();
        let mut setup = Vec::new();
        let mut initializers = Vec::new();
        let mut lets = Vec::new();
        let mut scopes = 0;
        for item in kids(setup_cst, Rule::Statement) {
            match item.kids.as_slice() {
                [l] if l.rule == Rule::LetStatement => {
                    if crate::composite_local_lower::composite(l) {
                        initializers.extend(
                            crate::composite_local_lower::initializers(l)
                                .into_iter()
                                .map(|n| self.span(n)),
                        );
                    }
                    let (slots, updates) = self.let_binding(l)?;
                    scopes += 1;
                    lets.extend(slots);
                    setup.extend(updates);
                }
                _ => setup.extend(self.stmt(item)?),
            }
        }
        if setup_cst
            .kids
            .first()
            .is_some_and(|k| k.rule == Rule::LeftBrace)
            && kids(setup_cst, Rule::Statement).is_empty()
        {
            setup = self.stmts(setup_cst)?;
        }
        let body = self.stmts(body_cst)?;
        if let Some(d) = expansion_limit(&setup, &body, lets.len(), span) {
            let mut locals = self.locals.borrow_mut();
            (0..scopes).for_each(|_| locals.close());
            return Err(d);
        }
        let block = {
            let mut locals = self.locals.borrow_mut();
            let lets_text: Vec<String> = lets.iter().map(|x| x.text.clone()).collect();
            let inner = (locals.slots_since(first_slot))
                .filter(|x| !lets_text.iter().any(|l| l == x))
                .map(str::to_string)
                .collect();
            let sources = (locals.open_sources())
                .map(|(slot, src)| (slot.to_string(), src.to_string()))
                .collect();
            (0..scopes).for_each(|_| locals.close());
            WithBlock {
                initializers,
                pattern: None,
                setup,
                body,
                lets: lets_text,
                inner,
                sources,
                span,
            }
        };
        Ok(vec![RawStmt::PendingWith(Box::new(PendingWith {
            block,
            lets,
        }))])
    }

    /// `let x [: T] = e` in a setup: the slot of `x`, and `x ^= e`.
    fn let_binding(&self, l: &Cst) -> Result<(Vec<Name>, Vec<RawStmt>), Diagnostic> {
        let ((mut slots, mut updates), reads) = self.capture_reads(|| self.let_binding_inner(l))?;
        if !reads.is_empty() {
            let mut read_slots = crate::record_array_ops::read_slots(&reads);
            read_slots.extend(slots);
            slots = read_slots;
            let mut combined = reads;
            combined.extend(updates);
            updates = combined;
        }
        Ok((slots, updates))
    }

    fn let_binding_inner(&self, l: &Cst) -> Result<(Vec<Name>, Vec<RawStmt>), Diagnostic> {
        if crate::composite_local_lower::composite(l) {
            return self.composite_let(l);
        }
        let ([x], [e_cst]) = (
            &kids(l, Rule::Identifier)[..],
            &kids(l, Rule::Expression)[..],
        ) else {
            return Err(self.odd(l));
        };
        let explicit = self.scalar_type(l)?;
        let x = self.name(x)?;
        if let Some(ty) = explicit.filter(|ty| ty.is_wide()) {
            let span = self.span(l);
            let init = self.read_value(e_cst, Some(ty))?;
            let taint = init.taint.clone();
            let init = crate::wide_expr::assign(init, ty, span)?;
            let mut locals = self.locals.borrow_mut();
            let slot = locals.open_as(&x, false, ty, "let temporary");
            let words = locals.wide_words(&slot);
            if self.secret(l) {
                crate::wide_stmt::mark_secret(&mut locals, &slot, &words);
            }
            locals.secret_init(&slot, "this let", [&taint, &None]);
            let updates = words
                .iter()
                .zip(init)
                .map(|(word, value)| desugar::update(UpdateOp::Xor, word, value, span))
                .collect();
            return Ok((words.into(), updates));
        }
        let value = self.read_operand(e_cst, None, &|_| None)?;
        if let Some(bound) = self.enum_let(l, &x, &value)? {
            return Ok(bound);
        }
        let (e, init_ty, taint) = self.narrow(e_cst, crate::enum_operands::scalar(value)?)?;
        let mut locals = self.locals.borrow_mut();
        let ty = typecheck_stmt::check_local_init(
            explicit,
            init_ty,
            self.span(e_cst),
            &mut locals.errors,
        );
        let slot = locals.open_as(&x, false, ty, "`let` temporary");
        if self.secret(l) {
            locals.mark_secret(&slot);
        }
        locals.secret_init(&slot, "this `let`", [&taint, &None]);
        drop(locals);
        let kind = StmtKind::Update {
            op: UpdateOp::Xor,
            x: slot.clone(),
            e,
        };
        let span = self.span(l);
        Ok((vec![slot], vec![RawStmt::Core(Stmt { kind, span })]))
    }

    /// A `let` anywhere but the top level of a `with` setup.
    pub(crate) fn misplaced_let(&self, span: Span) -> Vec<RawStmt> {
        self.locals.borrow_mut().refuse(
            Code::Syntax,
            span,
            "a `let` temporary stands only at the top level of a `with` setup: `with let x = e do ... end` (use `local x = e do ... delocal x = d` elsewhere)".to_string(),
        );
        Vec::new()
    }
}
