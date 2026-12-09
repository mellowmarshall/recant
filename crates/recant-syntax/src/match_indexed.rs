use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::{Arg, RawStmt, VarKind};
use crate::read::{Reader, kids};
use crate::read_with::PendingWith;
use crate::with_uncompute::WithBlock;
use recant_ast::ast::Name;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

#[derive(Clone, Debug)]
pub(crate) enum Guard {
    Condition {
        expr: recant_ast::ast::Expr,
        reads: Vec<RawStmt>,
    },
    ArrayRead,
    Tag(Name),
    Indexed {
        subject: Arg,
        slots: Vec<Name>,
    },
}

pub(crate) fn guard_tag(body: Vec<RawStmt>, tag: Name, span: Span) -> Vec<RawStmt> {
    guarded(Vec::new(), body, Vec::new(), Guard::Tag(tag), span)
}

pub(crate) fn guarded(
    setup: Vec<RawStmt>,
    body: Vec<RawStmt>,
    lets: Vec<Name>,
    guard: Guard,
    span: Span,
) -> Vec<RawStmt> {
    vec![RawStmt::PendingWith(Box::new(PendingWith {
        block: WithBlock {
            initializers: Vec::new(),
            pattern: Some(guard),
            setup,
            body,
            lets: lets.iter().map(|n| n.text.clone()).collect(),
            inner: Default::default(),
            sources: Default::default(),
            span,
        },
        lets,
    }))]
}

impl Reader<'_> {
    pub(crate) fn pattern_index(&self, el: &Cst) -> Result<recant_ast::ast::Expr, Diagnostic> {
        let [node] = kids(el, Rule::Expression)[..] else {
            return Err(self.odd(el));
        };
        let (index, ty, taint) = self.expr_typed(node)?;
        let mut locals = self.locals.borrow_mut();
        crate::typecheck_stmt::check_array_index(ty, self.span(node), &mut locals.errors);
        locals.secret_control(&taint, "the index of this pattern");
        Ok(index)
    }

    pub(crate) fn indexed_match(&self, n: &Cst, el: &Cst) -> Result<Vec<RawStmt>, Diagnostic> {
        let span = self.span(n);
        let source = self.array_path(el).map_err(|_| {
            crate::match_stmt::pattern(span, "match requires a field of a record array")
        })?;
        let target = self.locals.borrow_mut().arg_place(source.clone());
        if matches!(
            target.kind,
            VarKind::GlobalArray(..) | VarKind::ArrayParam(..)
        ) {
            for index in kids(el, Rule::Expression) {
                let (_, _, taint) = self.expr_typed(index)?;
                self.locals
                    .borrow_mut()
                    .secret_address(&taint, "a scalar match index");
            }
            let (value, setup) = self.capture_reads(|| self.record_array_value(el))?;
            let body = self.scalar_match(n, value)?;
            let slots = crate::record_array_ops::read_slots(&setup);
            return Ok(guarded(setup, body, slots, Guard::ArrayRead, span));
        }
        if !kids(el, Rule::Identifier).is_empty()
            && !matches!(
                target.kind,
                VarKind::GlobalStruct(_) | VarKind::StructParam(_)
            )
        {
            return Err(crate::match_stmt::pattern(
                span,
                "match requires an enum element",
            ));
        }
        let (subject, swaps, slots) = self.indexed_argument(el, el, true)?;
        let VarKind::StructParam(ty) = &subject.kind else {
            return Err(self.odd(el));
        };
        let path = vec![subject.name.clone()];
        let (variants, tag) = {
            let mut locals = self.locals.borrow_mut();
            let variants = locals
                .structs
                .types
                .get(ty)
                .and_then(|d| d.variants.clone())
                .ok_or_else(|| {
                    crate::match_stmt::pattern(span, "match requires an enum element")
                })?;
            let mut tag_path = path.clone();
            tag_path.push(Name {
                text: "tag".into(),
                span,
            });
            let (tag, _) = locals.write_place(tag_path);
            if locals.is_secret(&tag.text) {
                let mut source = source;
                source.push(Name {
                    text: "tag".into(),
                    span,
                });
                let (array, _) = locals.array_place(source);
                let shown = Name {
                    text: locals.shown(&array.text),
                    span: tag.span,
                };
                locals.secret_control(&Some(shown), "the tag of this match");
            }
            (variants, tag)
        };
        let body = self.match_place(n, path, ty.clone(), variants, tag)?;
        let guard = Guard::Indexed {
            subject,
            slots: slots.clone(),
        };
        Ok(guarded(swaps, body, slots, guard, span))
    }
}
