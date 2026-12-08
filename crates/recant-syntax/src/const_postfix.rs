use crate::const_expr::ConstExpr;
use crate::engine::{Cst, MAX_DEPTH};
use crate::grammar::Rule;
use crate::read::{Reader, kids, too_deep};
use recant_ast::ast::Name;
use recant_ast::diag::Diagnostic;

pub(crate) fn is_postfix(node: &Cst) -> bool {
    matches!(node.rule, Rule::Primary | Rule::ConstAtom)
        && (node.kids.last()).is_some_and(|n| n.rule == Rule::ConstPostfixSuffix)
}

impl Reader<'_> {
    pub(crate) fn const_postfix(&self, node: &Cst) -> Result<(ConstExpr, usize), Diagnostic> {
        let receiver = (node.kids.iter())
            .find(|n| n.rule.terminal().is_none() && n.rule != Rule::ConstPostfixSuffix)
            .ok_or_else(|| self.odd(node))?;
        let (mut value, mut depth) = self.const_depth(receiver)?;
        for suffix in kids(node, Rule::ConstPostfixSuffix) {
            depth += 1;
            if depth > MAX_DEPTH {
                return Err(too_deep(self.span(suffix), false));
            }
            for part in &suffix.kids {
                value = self.const_suffix(value, part)?;
            }
        }
        Ok((value, depth))
    }

    pub(crate) fn const_suffix(
        &self,
        value: ConstExpr,
        part: &Cst,
    ) -> Result<ConstExpr, Diagnostic> {
        Ok(match part.rule {
            Rule::ConstMethodSuffix => {
                let mut name = self.name(kids(part, Rule::Identifier)[0])?;
                name.text.insert(0, '.');
                self.const_invocation(part, name, Some(value))?
            }
            Rule::Expression => ConstExpr::ByteIndex(
                Box::new(value),
                Box::new(self.const_expr(part)?),
                self.span(part),
            ),
            Rule::Identifier => ConstExpr::Field(Box::new(value), self.name(part)?),
            Rule::TupleIndex => ConstExpr::Field(
                Box::new(value),
                Name {
                    text: self.toks[part.start].text.clone(),
                    span: self.span(part),
                },
            ),
            _ => value,
        })
    }
}
