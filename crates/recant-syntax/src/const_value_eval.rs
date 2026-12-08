use crate::const_expr::ConstValue;
use crate::const_fn::invalid;
use crate::const_fn_check::{Locals, value_type};
use crate::const_fn_eval::{Control, Evaluator};
use crate::const_fn_scalar::parts;
use crate::const_value_expr::Branch;
use recant_ast::diag::Diagnostic;

impl Evaluator<'_> {
    pub(crate) fn value_branch(&mut self, branch: &Branch) -> Result<ConstValue, Diagnostic> {
        let span = branch.span();
        self.step(span)?;
        let mut locals = Locals::new();
        locals.inference = true;
        locals.type_calls = self.type_calls.clone();
        for (name, (value, mutable)) in &self.locals {
            locals.insert(name.clone(), (value_type(value), *mutable));
            locals.remember_value(
                &recant_ast::ast::Name {
                    text: name.clone(),
                    span,
                },
                value.clone(),
            );
        }
        let ty = crate::const_value_check::branch(branch, self.layout, &locals, 0)?;
        let mut bound = Vec::new();
        let body = match branch {
            Branch::If(condition, yes, no, _) => {
                let (_, bits) = parts(&self.expr(condition)?, span)?;
                if bits == 0 { no } else { yes }
            }
            Branch::Match(expr, arms, _) => 'arm: {
                let value = self.expr(expr)?;
                if let Some((arm, names)) = self.enum_arm(arms, &value, span)? {
                    bound = names;
                    break 'arm &arm.body;
                }
                let arm = self.scalar_arm(arms, &value, span)?;
                &arm.ok_or_else(|| invalid(span, "match value expression has no matching arm"))?
                    .body
            }
        };
        let result = self.block(body);
        self.unbind(bound);
        let Control::Return(value) = result? else {
            return Err(invalid(span, "value branch did not produce a value"));
        };
        if ty == crate::const_fn_check::ExprType::Bytes {
            return Ok(value);
        }
        crate::const_fn_records::assign_value(
            &crate::const_fn_records::placeholder(ty, span)?,
            value,
            span,
        )
    }
}
