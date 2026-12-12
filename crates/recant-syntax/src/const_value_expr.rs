use crate::const_expr::ConstExpr;
use crate::const_fn::{Statement, invalid};
use crate::const_fn_match::Arm;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::read::{Reader, kids};
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

#[derive(Clone, Debug)]
pub(crate) enum Branch {
    If(ConstExpr, Vec<Statement>, Vec<Statement>, Span),
    Match(ConstExpr, Vec<Arm>, Span),
}

impl Branch {
    pub(crate) fn span(&self) -> Span {
        match self {
            Self::If(_, _, _, span) | Self::Match(_, _, span) => *span,
        }
    }
}

impl Reader<'_> {
    pub(crate) fn const_branch(&self, node: &Cst) -> Result<ConstExpr, Diagnostic> {
        let value = self.const_expr(kids(node, Rule::Expression)[0])?;
        let span = self.span(node);
        let branch = if matches!(node.rule, Rule::ConstIfExpression | Rule::ConstIf) {
            let blocks = kids(node, Rule::ConstBlock);
            let yes = self.const_value_block(blocks[0])?;
            let no = if let Some(other) = node
                .kids
                .iter()
                .find(|n| matches!(n.rule, Rule::ConstIfExpression | Rule::ConstIf))
            {
                vec![Statement::Return(
                    self.const_branch(other)?,
                    self.span(other),
                )]
            } else if let Some(other) = blocks.get(1) {
                self.const_value_block(other)?
            } else {
                return Err(invalid(span, "if value expression requires else"));
            };
            if crate::const_if_let::is_let(node) {
                Branch::Match(value, self.const_let_arms(node, yes, no)?, span)
            } else {
                Branch::If(value, yes, no, span)
            }
        } else {
            let arms = node
                .kids
                .iter()
                .filter(|n| matches!(n.rule, Rule::ConstMatchExprArm | Rule::ConstMatchArm))
                .map(|arm| {
                    let body = if let Some(block) = kids(arm, Rule::ConstBlock).first() {
                        self.const_value_block(block)?
                    } else {
                        vec![Statement::Return(
                            self.const_expr(kids(arm, Rule::Expression)[0])?,
                            self.span(arm),
                        )]
                    };
                    self.const_match_arm(arm, body)
                })
                .collect::<Result<Vec<_>, _>>()?;
            Branch::Match(value, arms, span)
        };
        Ok(ConstExpr::Branch(Box::new(branch)))
    }

    fn const_value_block(&self, node: &Cst) -> Result<Vec<Statement>, Diagnostic> {
        let statements = kids(node, Rule::ConstStatement);
        let tail = statements
            .last()
            .and_then(|n| n.kids.first())
            .ok_or_else(|| invalid(self.span(node), "value branch requires a tail expression"))?;
        let value = match tail.rule {
            Rule::Expression => self.const_expr(tail)?,
            Rule::ConstIf | Rule::ConstMatch => self.const_branch(tail)?,
            _ => {
                return Err(invalid(
                    self.span(tail),
                    "value branch requires a tail expression",
                ));
            }
        };
        if node
            .kids
            .iter()
            .any(|n| n.rule == Rule::Semicolon && n.start >= tail.end)
        {
            return Err(invalid(
                self.span(tail),
                "value branch requires a tail expression without semicolon",
            ));
        }
        let mut prefix = node.clone();
        prefix.kids.retain(|n| n.start < tail.start);
        let mut body = self.const_block(&prefix)?;
        reject_return(&body)?;
        body.push(Statement::Return(value, self.span(tail)));
        Ok(body)
    }
}

fn reject_return(body: &[Statement]) -> Result<(), Diagnostic> {
    for statement in body {
        match statement {
            Statement::Return(_, span) => {
                return Err(invalid(
                    *span,
                    "value branch requires a tail expression; return cannot exit a value branch",
                ));
            }
            Statement::If(_, yes, no, _) => {
                reject_return(yes)?;
                reject_return(no)?;
            }
            Statement::Match(_, arms, _) => {
                for arm in arms {
                    reject_return(&arm.body)?;
                }
            }
            Statement::For(_, body) | Statement::While(_, body, _) => reject_return(body)?,
            _ => {}
        }
    }
    Ok(())
}

impl ConstExpr {
    pub(crate) fn has_value_branch(&self) -> bool {
        match self {
            Self::Branch(_) => true,
            Self::Record(_, fields, base, _) => fields
                .iter()
                .map(|(_, e)| e)
                .chain(base.as_deref())
                .any(|e| e.has_value_branch()),
            Self::Call(_, const_args, args) => args
                .iter()
                .chain(const_args.iter().flatten().map(|a| &a.expr))
                .any(Self::has_value_branch),
            Self::Comprehension(iteration, value) => {
                value.has_value_branch() || iteration.any(&Self::has_value_branch)
            }
            Self::Field(e, _)
            | Self::Cast(_, e, _)
            | Self::Typed(_, e, _)
            | Self::Unary(_, _, e)
            | Self::ByteLength(e, _) => e.has_value_branch(),
            Self::Bin(_, _, a, b) | Self::ByteIndex(a, b, _) => {
                a.has_value_branch() || b.has_value_branch()
            }
            Self::Array(values, repeat, _) => values
                .iter()
                .chain(repeat.as_deref())
                .any(Self::has_value_branch),
            Self::ArrayLength(_, indices, _) => indices.iter().any(Self::has_value_branch),
            _ => false,
        }
    }
}
