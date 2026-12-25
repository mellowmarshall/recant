use crate::engine::Cst;
use crate::grammar::Rule;
use crate::match_indexed::{Guard, guarded};
use crate::params::RawStmt;
use crate::read::Reader;
use crate::scoped::desugar;
use crate::types::{ExprType, ScalarType};
use crate::wide64::{bin, var};
use recant_ast::ast::{BinOp, Expr, UpdateOp};
use recant_ast::diag::Diagnostic;

impl Reader<'_> {
    pub(crate) fn expression_match(
        &self,
        node: &Cst,
        expression: &Cst,
    ) -> Result<Vec<RawStmt>, Diagnostic> {
        let span = self.span(node);
        let (mut value, reads) =
            self.capture_reads(|| crate::narrow_wrap::wrap(self.read_value(expression, None)?))?;
        value.ty = match value.ty {
            ExprType::Literal(_) | ExprType::UntypedInt(_) => ExprType::Known(ScalarType::Word),
            ExprType::Predicate => ExprType::Known(ScalarType::Bool),
            ty => ty,
        };
        let mut dependency = match &value.hi {
            Some(hi) => bin(BinOp::Or, value.lo.clone(), hi.clone(), span),
            None => value.lo.clone(),
        };
        let mut places = Vec::new();
        self.match_dependencies(expression, &mut places)?;
        for place in places {
            dependency = bin(BinOp::Or, dependency, place, span);
        }
        let guard = Guard::Condition {
            expr: dependency,
            reads: reads.clone(),
        };
        let mut slots = crate::record_array_ops::read_slots(&reads);
        let mut setup = reads;
        for word in std::iter::once(&mut value.lo).chain(value.hi.iter_mut()) {
            let temp = self.locals.borrow_mut().fresh_temp("$match_value", span);
            setup.push(desugar::update(UpdateOp::Xor, &temp, word.clone(), span));
            *word = var(&temp);
            slots.push(temp);
        }
        let body = self.scalar_match(node, value)?;
        if let Some(error) = crate::read_with::expansion_limit(&setup, &body, slots.len(), span) {
            return Err(error);
        }
        Ok(guarded(setup, body, slots, guard, span))
    }

    fn match_dependencies(&self, node: &Cst, out: &mut Vec<Expr>) -> Result<(), Diagnostic> {
        if node.rule == Rule::Place {
            let value = self.read_value(node, None)?;
            out.push(value.lo);
            out.extend(value.hi);
        } else {
            for child in &node.kids {
                if node.rule != Rule::ArrayElement || child.rule == Rule::Expression {
                    self.match_dependencies(child, out)?;
                }
            }
        }
        Ok(())
    }
}
