use crate::symbols::{Class, Index};
use recant_ast::span::Span;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;

fn child(node: &Cst, rule: Rule) -> Option<&Cst> {
    node.kids.iter().find(|n| n.rule == rule)
}

impl Index<'_> {
    pub(crate) fn const_function(&mut self, node: &Cst) {
        let Some(name) = child(node, Rule::Identifier) else {
            return;
        };
        let Some(mut symbol) = self.symbol(node, Class::ConstFunction, name) else {
            return;
        };
        let Some(body) = child(node, Rule::ConstBlock) else {
            return;
        };
        symbol.signature.end = self.tokens[body.start - 1].span.end;
        symbol.scalar = child(node, Rule::ModernScalarType).map(|ty| {
            self.tokens[ty.start..ty.end]
                .iter()
                .map(|t| t.text.as_str())
                .collect()
        });
        let scope = symbol.span;
        self.symbols.push(symbol);
        if let Some(params) = child(node, Rule::ConstFunctionParameters) {
            for param in &params.kids {
                if param.rule == Rule::ConstFunctionParameter {
                    self.const_binding(param, scope);
                }
            }
        }
        self.const_scopes(body, scope);
    }

    pub(crate) fn const_scopes(&mut self, node: &Cst, scope: Span) {
        if node.rule == Rule::ConstLet {
            self.const_binding(
                node,
                Span::new(self.tokens[node.end - 1].span.end, scope.end),
            );
        }
        if node.rule == Rule::ConstComprehension {
            let span = Span::new(
                self.tokens[node.start].span.start,
                self.tokens[node.end - 1].span.end,
            );
            self.const_binding(node, span);
        }
        if node.rule == Rule::ConstFor
            && let Some(body) = child(node, Rule::ConstBlock)
        {
            self.const_binding(
                node,
                Span::new(
                    self.tokens[body.start].span.start,
                    self.tokens[body.end - 1].span.end,
                ),
            );
        }
        for child in &node.kids {
            let scope = if child.rule == Rule::ConstBlock {
                Span::new(
                    self.tokens[child.start].span.start,
                    self.tokens[child.end - 1].span.end,
                )
            } else {
                scope
            };
            self.const_scopes(child, scope);
        }
    }

    fn const_binding(&mut self, node: &Cst, scope: Span) {
        let Some(name) = child(node, Rule::Identifier) else {
            return;
        };
        let Some(mut symbol) = self.symbol(node, Class::Variable, name) else {
            return;
        };
        symbol.scope = Some(scope);
        symbol.signature.end = child(node, Rule::Assign)
            .map_or(symbol.selection.end, |n| self.tokens[n.start].span.start);
        symbol.scalar = child(node, Rule::ModernScalarType).map(|ty| {
            self.tokens[ty.start..ty.end]
                .iter()
                .map(|t| t.text.as_str())
                .collect()
        });
        symbol.initializer = child(node, Rule::Expression).cloned();
        self.symbols.push(symbol);
    }
}
