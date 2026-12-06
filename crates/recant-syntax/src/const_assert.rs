use crate::const_expr::ConstExpr;
use crate::const_fn::invalid;
use crate::const_fn_check::{Locals, expr};
use crate::const_fn_eval::Evaluator;
use crate::const_fn_types::check_condition;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::read::{Reader, kids};
use crate::structs::{StructLayout, TopDecl};
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

#[derive(Clone, Debug)]
pub(crate) struct Assertion {
    pub(crate) condition: ConstExpr,
    pub(crate) message: Option<String>,
    pub(crate) span: Span,
}

impl Reader<'_> {
    pub(crate) fn const_assertion(&self, node: &Cst) -> Result<Assertion, Diagnostic> {
        let condition = self.const_expr(kids(node, Rule::Expression)[0])?;
        let message = kids(node, Rule::StringLiteral)
            .first()
            .map(|lit| {
                self.toks[lit.start]
                    .text
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .map(str::to_owned)
                    .ok_or_else(|| self.odd(lit))
            })
            .transpose()?;
        Ok(Assertion {
            condition,
            message,
            span: self.span(node),
        })
    }
}

impl Assertion {
    pub(crate) fn evaluate(
        &self,
        evaluator: &mut Evaluator<'_>,
        failure: &str,
    ) -> Result<(), Diagnostic> {
        let value = evaluator.expr(&self.condition)?;
        let (ty, bits) = crate::const_fn_scalar::parts(&value, self.span)?;
        if ty.is_some_and(|t| {
            !matches!(
                t,
                crate::types::ScalarType::Bool | crate::types::ScalarType::Word
            )
        }) {
            return Err(invalid(self.span, "condition requires bool or word"));
        }
        if bits == 0 {
            let message = self
                .message
                .as_ref()
                .map_or_else(|| failure.to_owned(), |m| format!("{failure}: {m}"));
            return Err(invalid(self.span, message));
        }
        Ok(())
    }
}

pub(crate) fn check(decls: &[TopDecl], layout: &StructLayout, errors: &mut Vec<Diagnostic>) {
    for decl in decls {
        if let TopDecl::ConstAssert(assertion) = decl {
            let result = expr(&assertion.condition, layout, &Locals::new(), 0)
                .and_then(|ty| check_condition(&ty, assertion.span))
                .and_then(|()| {
                    assertion.evaluate(&mut Evaluator::new(layout), "const assert failed")
                });
            if let Err(error) = result {
                errors.push(error);
            }
        }
    }
}
