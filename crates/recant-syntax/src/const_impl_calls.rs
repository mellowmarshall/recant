use crate::const_expr::ConstExpr;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::read::{Reader, kids};
use recant_ast::ast::Name;
use recant_ast::diag::Diagnostic;

impl Reader<'_> {
    pub(crate) fn const_call(&self, node: &Cst) -> Result<ConstExpr, Diagnostic> {
        let (name, receiver) = if let Some(target) = kids(node, Rule::MethodTarget).first() {
            let ids = kids(target, Rule::Identifier);
            let method = self.name(ids.last().ok_or_else(|| self.odd(target))?)?;
            let mut value = if let Some(place) = kids(target, Rule::Place).first() {
                self.const_path(place)?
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
                for id in &ids[1..ids.len() - 1] {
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
            match child.rule {
                Rule::ConstMethodSuffix => {
                    let mut name = self.name(kids(child, Rule::Identifier)[0])?;
                    name.text.insert(0, '.');
                    value = self.const_invocation(child, name, Some(value))?;
                }
                Rule::Expression => {
                    value = ConstExpr::ByteIndex(
                        Box::new(value),
                        Box::new(self.const_expr(child)?),
                        self.span(child),
                    );
                }
                Rule::Identifier => value = ConstExpr::Field(Box::new(value), self.name(child)?),
                _ => {}
            }
        }
        Ok(value)
    }

    fn const_invocation(
        &self,
        node: &Cst,
        name: Name,
        receiver: Option<ConstExpr>,
    ) -> Result<ConstExpr, Diagnostic> {
        let const_args = kids(node, Rule::ConstArguments)
            .first()
            .map(|args| {
                kids(args, Rule::ConstWord)
                    .into_iter()
                    .map(|n| self.const_expr(n))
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
