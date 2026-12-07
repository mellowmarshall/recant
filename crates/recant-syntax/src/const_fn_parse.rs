use crate::const_expr::ConstExpr;
use crate::const_fn::{Function, Statement, invalid};
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::read::{Reader, kids, leaf};
use crate::type_alias::{Alias, AliasKind};
use recant_ast::diag::Diagnostic;

impl Reader<'_> {
    pub(crate) fn const_type(&self, node: &Cst) -> Result<Alias, Diagnostic> {
        crate::type_alias::read_type(node, self, &mut |name, _| {
            Ok(Alias {
                kind: if name == "word" {
                    AliasKind::Scalar(Rule::Identifier)
                } else {
                    AliasKind::Named(name.into(), false)
                },
                secret: false,
            })
        })
        .map_err(|e| invalid(e.span, e.message))
    }

    pub(crate) fn const_function(&self, node: &Cst) -> Result<Function, Diagnostic> {
        let name = self.name(kids(node, Rule::Identifier)[0])?;
        let params = kids(
            kids(node, Rule::ConstFunctionParameters)[0],
            Rule::ConstFunctionParameter,
        )
        .into_iter()
        .map(|p| {
            Ok((
                self.name(kids(p, Rule::Identifier)[0])?,
                self.const_type(type_node(p).ok_or_else(|| self.odd(p))?)?,
            ))
        })
        .collect::<Result<Vec<_>, Diagnostic>>()?;
        if params.len() > 8 {
            return Err(invalid(name.span, "const fn accepts at most 8 parameters"));
        }
        let function = Function {
            const_params: crate::const_generics_check::parameters(node, self.toks)?,
            name,
            params,
            environment: None,
            result: self.const_type(type_node(node).ok_or_else(|| self.odd(node))?)?,
            body: self.const_block(kids(node, Rule::ConstBlock)[0])?,
        };
        crate::const_fn::check_names(&function)?;
        Ok(function)
    }

    pub(crate) fn const_block(&self, node: &Cst) -> Result<Vec<Statement>, Diagnostic> {
        let statements = kids(node, Rule::ConstStatement);
        statements
            .iter()
            .enumerate()
            .map(|(index, wrapper)| {
                let n = &wrapper.kids[0];
                let exprs = kids(n, Rule::Expression);
                let name = || self.name(kids(n, Rule::Identifier)[0]);
                if index + 1 == statements.len()
                    && matches!(n.rule, Rule::ConstIf | Rule::ConstMatch)
                    && let Ok(value) = self.const_branch(n)
                {
                    return Ok(Statement::Return(value, self.span(n)));
                }
                Ok(match n.rule {
                    Rule::ConstAssertStatement => Statement::Assert(self.const_assertion(n)?),
                    Rule::ConstLet => Statement::Let(
                        self.const_pattern(kids(n, Rule::ConstBindingPattern)[0])?,
                        type_node(n).map(|t| self.const_type(t)).transpose()?,
                        self.const_expr(exprs[0])?,
                    ),
                    Rule::ConstAssignment => {
                        let (name, path) = self.const_assignment_path(&n.kids[0])?;
                        Statement::Assign(
                            name,
                            path,
                            leaf(&n.kids[1]).rule,
                            self.const_expr(exprs[0])?,
                        )
                    }
                    Rule::ConstMatch => self.const_match(n)?,
                    Rule::ConstIf => self.const_if(n)?,
                    Rule::ConstFor => Statement::For(
                        name()?,
                        self.const_expr(exprs[0])?,
                        self.const_expr(exprs[1])?,
                        !kids(n, Rule::InclusiveRange).is_empty(),
                        self.range_modifiers(n)?,
                        self.const_block(kids(n, Rule::ConstBlock)[0])?,
                    ),
                    Rule::ConstWhile => Statement::While(
                        self.const_expr(exprs[0])?,
                        self.const_block(kids(n, Rule::ConstBlock)[0])?,
                        self.span(n),
                    ),
                    Rule::ConstBreak => Statement::Break(self.span(n)),
                    Rule::ConstContinue => Statement::Continue(self.span(n)),
                    Rule::ConstReturn => {
                        Statement::Return(self.const_expr(exprs[0])?, self.span(n))
                    }
                    Rule::Expression if index + 1 == statements.len() => {
                        Statement::Return(self.const_expr(n)?, self.span(n))
                    }
                    _ => {
                        return Err(invalid(
                            self.span(n),
                            "only the final expression can be an implicit return",
                        ));
                    }
                })
            })
            .collect()
    }

    fn const_if(&self, node: &Cst) -> Result<Statement, Diagnostic> {
        let blocks = kids(node, Rule::ConstBlock);
        let no = if let Some(other) = kids(node, Rule::ConstIf).first() {
            vec![self.const_if(other)?]
        } else if let Some(other) = blocks.get(1) {
            self.const_block(other)?
        } else {
            Vec::new()
        };
        Ok(Statement::If(
            self.const_expr(kids(node, Rule::Expression)[0])?,
            self.const_block(blocks[0])?,
            no,
            self.span(node),
        ))
    }

    pub(crate) fn const_call(&self, node: &Cst) -> Result<ConstExpr, Diagnostic> {
        let mut value = ConstExpr::Call(
            self.name(kids(node, Rule::Identifier)[0])?,
            kids(node, Rule::ConstArguments)
                .first()
                .map(|args| {
                    kids(args, Rule::ConstWord)
                        .into_iter()
                        .map(|n| self.const_expr(n))
                        .collect::<Result<Vec<_>, _>>()
                })
                .transpose()?,
            node.kids
                .iter()
                .take_while(|n| n.rule != Rule::RightParenthesis)
                .filter(|n| n.rule == Rule::Expression)
                .map(|e| self.const_expr(e))
                .collect::<Result<_, _>>()?,
        );
        let close = node
            .kids
            .iter()
            .position(|n| n.rule == Rule::RightParenthesis)
            .ok_or_else(|| self.odd(node))?;
        for child in &node.kids[close + 1..] {
            match child.rule {
                Rule::Expression => {
                    value = ConstExpr::ByteIndex(
                        Box::new(value),
                        Box::new(self.const_expr(child)?),
                        self.span(child),
                    )
                }
                Rule::Identifier => value = ConstExpr::Field(Box::new(value), self.name(child)?),
                _ => {}
            }
        }
        Ok(value)
    }
}

fn type_node(node: &Cst) -> Option<&Cst> {
    node.kids.iter().find(|n| {
        matches!(
            n.rule,
            Rule::ModernType | Rule::ModernScalarType | Rule::ScalarType
        )
    })
}

pub(crate) fn aliases(
    node: &mut Cst,
    tokens: &mut Vec<crate::lexer::Token>,
    aliases: &std::collections::HashMap<String, Alias>,
) {
    crate::assoc_consts::aliases(node, tokens, aliases);
    for child in &mut node.kids {
        self::aliases(child, tokens, aliases);
    }
}
