use crate::const_expr::{ConstArg, ConstExpr};
use crate::engine::{Cst, MAX_DEPTH};
use crate::grammar::Rule;
use crate::read::{Reader, kids, too_deep};
use recant_ast::ast::Name;
use recant_ast::diag::Diagnostic;

impl Reader<'_> {
    pub(crate) fn const_call(&self, node: &Cst) -> Result<ConstExpr, Diagnostic> {
        let receiver = (node.kids.iter())
            .find(|n| matches!(n.rule, Rule::ConstReceiver | Rule::ConstFieldReceiver));
        if let Some(receiver) = receiver {
            let (head, steps) = receiver.kids.split_first().ok_or_else(|| self.odd(node))?;
            let mut value = if head.rule == Rule::Number {
                ConstExpr::Lit(self.number_value(head)?)
            } else {
                self.const_name(self.name(head)?)
            };
            let suffixes = kids(node, Rule::ConstPostfixSuffix);
            let step = |n: &'_ Cst| matches!(n.rule, Rule::ConstIndexStep | Rule::ConstFieldStep);
            let steps = steps.iter().flat_map(|n| match step(n) {
                true => n.kids.iter().collect::<Vec<_>>(),
                false => vec![n],
            });
            let parts = steps.chain(suffixes.iter().flat_map(|s| &s.kids));
            for (depth, part) in parts.filter(|p| p.rule.terminal().is_none()).enumerate() {
                if depth >= MAX_DEPTH {
                    return Err(too_deep(self.span(part), false));
                }
                value = self.const_suffix(value, part)?;
            }
            return Ok(value);
        }
        let (name, receiver) = if let Some(target) = kids(node, Rule::MethodTarget).first() {
            let ids = kids(target, Rule::Identifier);
            let method = self.name(ids.last().ok_or_else(|| self.odd(target))?)?;
            let number_receiver = target.kids.first().is_some_and(|n| n.rule == Rule::Number);
            let mut value = if let Some(place) = kids(target, Rule::Place).first() {
                self.const_path(place)?
            } else if number_receiver {
                ConstExpr::Lit(self.number_value(&target.kids[0])?)
            } else {
                ConstExpr::Name(self.name(ids[0])?)
            };
            if let Some(index) = kids(target, Rule::Expression).first() {
                value = ConstExpr::ByteIndex(
                    Box::new(value),
                    Box::new(self.const_expr(index)?),
                    self.span(index),
                );
                for id in &ids[..ids.len() - 1] {
                    value = ConstExpr::Field(Box::new(value), self.name(id)?);
                }
            } else {
                for id in &ids[usize::from(!number_receiver)..ids.len() - 1] {
                    value = ConstExpr::Field(Box::new(value), self.name(id)?);
                }
            }
            (
                Name {
                    text: format!(".{}", method.text),
                    span: method.span,
                },
                Some(value),
            )
        } else if let Some(limit) = kids(node, Rule::ScalarLimit).first() {
            let ty = self.scalar_type(limit)?.ok_or_else(|| self.odd(limit))?;
            let function = self.name(kids(limit, Rule::Identifier)[0])?;
            (crate::const_fn_from_bytes::call_name(ty, &function), None)
        } else {
            (
                self.name(
                    kids(node, Rule::Identifier)
                        .first()
                        .ok_or_else(|| self.odd(node))?,
                )?,
                None,
            )
        };
        let mut value = self.const_invocation(node, name, receiver)?;
        let close = node
            .kids
            .iter()
            .position(|n| n.rule == Rule::RightParenthesis)
            .ok_or_else(|| self.odd(node))?;
        for child in &node.kids[close + 1..] {
            value = self.const_suffix(value, child)?;
        }
        Ok(value)
    }

    pub(crate) fn const_invocation(
        &self,
        node: &Cst,
        name: Name,
        receiver: Option<ConstExpr>,
    ) -> Result<ConstExpr, Diagnostic> {
        let proc_bound = {
            let locals = self.locals.borrow();
            locals.is_param("_")
                || locals.open.iter().any(|o| o.source == "_")
                || locals.arm_bindings.iter().any(|(n, _, _)| n == "_")
        };
        let const_args = kids(node, Rule::ConstArguments)
            .first()
            .map(|args| {
                kids(args, Rule::ConstWord)
                    .into_iter()
                    .map(|n| {
                        let expr = self.const_expr(n)?;
                        let bare_underscore = !proc_bound
                            && n.end == n.start + 1
                            && matches!(&expr, ConstExpr::Name(name) if name.text == "_");
                        Ok(ConstArg {
                            expr,
                            bare_underscore,
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()
            })
            .transpose()?;
        let mut args = receiver.into_iter().collect::<Vec<_>>();
        for expr in node
            .kids
            .iter()
            .take_while(|n| n.rule != Rule::RightParenthesis)
            .filter(|n| n.rule == Rule::Expression)
        {
            args.push(self.const_expr(expr)?);
        }
        Ok(ConstExpr::Call(name, const_args, args))
    }
}
