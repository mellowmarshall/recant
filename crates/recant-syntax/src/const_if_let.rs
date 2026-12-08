use crate::const_expr::{ConstExpr, ConstValue};
use crate::const_fn::{Statement, invalid};
use crate::const_fn_match::{Arm, Pattern};
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::lexer::Token;
use crate::read::{Reader, kids};
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use std::collections::HashSet;

pub(crate) fn is_let(node: &Cst) -> bool {
    matches!(
        node.rule,
        Rule::ConstIf | Rule::ConstIfExpression | Rule::ConstWhile
    ) && !kids(node, Rule::MatchPattern).is_empty()
}

pub(crate) fn bindings(node: &Cst, tokens: &[Token]) -> HashSet<String> {
    kids(node, Rule::MatchPattern)
        .into_iter()
        .flat_map(|pattern| &pattern.kids)
        .flat_map(|alternative| &alternative.kids)
        .filter(|n| matches!(n.rule, Rule::TuplePattern | Rule::RecordPattern))
        .flat_map(|payload| kids(payload, Rule::Identifier))
        .filter_map(|id| Reader::new(tokens).name(id).ok())
        .map(|name| name.text)
        .collect()
}

impl Reader<'_> {
    pub(crate) fn const_let_arms(
        &self,
        node: &Cst,
        yes: Vec<Statement>,
        no: Vec<Statement>,
    ) -> Result<Vec<Arm>, Diagnostic> {
        let span = self.span(node);
        let arm = self.const_match_arm(node, yes)?;
        if arm.patterns.iter().any(|p| matches!(p, Pattern::Wildcard)) {
            return Err(invalid(
                span,
                "`let` pattern `_` always matches; use a refutable pattern",
            ));
        }
        Ok(vec![
            arm,
            Arm {
                patterns: vec![Pattern::Wildcard],
                guard: None,
                body: no,
                span,
            },
        ])
    }

    pub(crate) fn const_while(&self, node: &Cst) -> Result<Statement, Diagnostic> {
        let value = self.const_expr(kids(node, Rule::Expression)[0])?;
        let body = self.const_block(kids(node, Rule::ConstBlock)[0])?;
        let span = self.span(node);
        if !is_let(node) {
            return Ok(Statement::While(value, body, span));
        }
        let arms = self.const_let_arms(node, body, vec![Statement::Break(span)])?;
        Ok(Statement::While(
            ConstExpr::Lit(ConstValue::Scalar(ScalarType::Bool, 1)),
            vec![Statement::Match(value, arms, span)],
            span,
        ))
    }
}
