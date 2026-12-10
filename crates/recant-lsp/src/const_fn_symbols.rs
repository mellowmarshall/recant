use crate::symbols::{Class, Index};
use recant_ast::span::Span;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;

fn child(node: &Cst, rule: Rule) -> Option<&Cst> {
    node.kids.iter().find(|n| n.rule == rule)
}

pub(crate) fn ranged(node: &Cst) -> bool {
    node.kids
        .iter()
        .any(|n| matches!(n.rule, Rule::ExclusiveRange | Rule::InclusiveRange))
}

pub(crate) fn range_bounds(node: &Cst) -> Vec<&Cst> {
    if !matches!(node.rule, Rule::ConstFor | Rule::ConstComprehension) || !ranged(node) {
        return Vec::new();
    }
    let after = child(node, Rule::ConstBindingPattern).map_or(0, |pattern| pattern.end);
    node.kids
        .iter()
        .filter(|n| n.rule == Rule::Expression && n.start >= after)
        .take(2)
        .collect()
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
        symbol.struct_type = crate::record_array_symbols::record_type(self.tokens, node);
        symbol.scalar = child(node, Rule::ModernType).map(|ty| {
            self.tokens[ty.start..ty.end]
                .iter()
                .map(|t| t.text.as_str())
                .collect()
        });
        let scope = symbol.span;
        self.symbols.push(symbol);
        crate::const_generics::index(node, self.tokens, scope, &mut self.symbols);
        if let Some(params) = child(node, Rule::ConstFunctionParameters) {
            for param in &params.kids {
                if param.rule == Rule::ConstFunctionParameter
                    && !param
                        .kids
                        .iter()
                        .any(|n| n.rule == Rule::ConstReceiverParameter)
                    && !self.const_pattern_bindings(param, scope, false)
                {
                    self.const_binding(param, scope);
                }
            }
        }
        self.const_scopes(body, scope);
    }

    pub(crate) fn const_scopes(&mut self, node: &Cst, scope: Span) {
        if node.rule == Rule::ConstLet {
            let scope = Span::new(self.tokens[node.end - 1].span.end, scope.end);
            if !self.const_pattern_bindings(node, scope, false) {
                self.const_binding(node, scope);
            }
        }
        if matches!(
            node.rule,
            Rule::ConstMatchArm
                | Rule::ConstMatchExprArm
                | Rule::ConstIf
                | Rule::ConstIfExpression
                | Rule::ConstWhile
        ) {
            self.const_arm_bindings(node);
        }
        if node.rule == Rule::ConstComprehension {
            let span = Span::new(
                self.tokens[node.start].span.start,
                self.tokens[node.end - 1].span.end,
            );
            if !self.const_pattern_bindings(node, span, !ranged(node)) {
                self.const_binding(node, span);
            }
        }
        if node.rule == Rule::ConstFor
            && let Some(body) = child(node, Rule::ConstBlock)
        {
            let span = Span::new(
                self.tokens[body.start].span.start,
                self.tokens[body.end - 1].span.end,
            );
            if !self.const_pattern_bindings(node, span, !ranged(node)) {
                self.const_binding(node, span);
            }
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

    fn const_arm_bindings(&mut self, arm: &Cst) {
        let Some(pattern) = child(arm, Rule::MatchPattern) else {
            return;
        };
        let mut alternatives = pattern
            .kids
            .iter()
            .filter(|p| p.rule == Rule::ModernPatternAlternative);
        let (Some(alternative), None) = (alternatives.next(), alternatives.next()) else {
            return;
        };
        let Some(fields) = child(alternative, Rule::TuplePattern)
            .or_else(|| child(alternative, Rule::RecordPattern))
        else {
            return;
        };
        let scope = if child(arm, Rule::Arrow).is_some() {
            Span::new(
                self.tokens[pattern.end - 1].span.end,
                self.tokens[arm.end - 1].span.end,
            )
        } else if let Some(body) = child(arm, Rule::ConstBlock) {
            Span::new(
                self.tokens[body.start].span.start,
                self.tokens[body.end - 1].span.end,
            )
        } else {
            return;
        };
        for name in fields.kids.iter().filter(|n| n.rule == Rule::Identifier) {
            if self.tokens[name.start].text == "_" {
                continue;
            }
            if let Some(mut symbol) = self.symbol(name, Class::Variable, name) {
                symbol.scope = Some(scope);
                symbol.initializer = Some(alternative.clone());
                self.symbols.push(symbol);
            }
        }
    }

    fn const_binding(&mut self, node: &Cst, scope: Span) {
        let Some(name) = crate::const_pattern_symbols::name(node) else {
            return;
        };
        if self.tokens[name.start].text == "_" {
            return;
        }
        let Some(mut symbol) = self.symbol(node, Class::Variable, name) else {
            return;
        };
        symbol.scope = Some(scope);
        symbol.signature.end = child(node, Rule::Assign)
            .map_or(symbol.selection.end, |n| self.tokens[n.start].span.start);
        symbol.struct_type = crate::record_array_symbols::record_type(self.tokens, node);
        symbol.scalar = child(node, Rule::ModernType).map(|ty| {
            self.tokens[ty.start..ty.end]
                .iter()
                .map(|t| t.text.as_str())
                .collect()
        });
        let bounds = range_bounds(node);
        symbol.initializer = if bounds.len() == 2 {
            Some(Cst {
                rule: Rule::ModernForRange,
                start: name.end,
                end: node.end,
                kids: bounds.into_iter().cloned().collect(),
            })
        } else {
            child(node, Rule::Expression).cloned()
        };
        if symbol.struct_type.is_none() {
            symbol.struct_type = symbol
                .initializer
                .as_ref()
                .and_then(|n| self.inferred_record(n));
        }
        self.symbols.push(symbol);
    }
    fn inferred_record(&self, mut node: &Cst) -> Option<String> {
        for _ in 0..64 {
            match node.rule {
                Rule::ConstRecordLiteral => {
                    let name = child(node, Rule::Identifier)?;
                    return Some(format!(
                        "type {}",
                        self.tokens[name.start..name.end]
                            .iter()
                            .map(|t| t.text.as_str())
                            .collect::<String>()
                    ));
                }
                Rule::ConstTupleLiteral => return Some(crate::tuple_symbols::key(node)),
                Rule::Place | Rule::ConstCall => {
                    let ids: Vec<_> = node
                        .kids
                        .iter()
                        .filter(|n| n.rule == Rule::Identifier)
                        .collect();
                    if ids.len() != 1 {
                        return None;
                    }
                    let name = &self.tokens[ids[0].start].text;
                    return self
                        .symbols
                        .iter()
                        .rev()
                        .find(|s| &s.name == name)
                        .and_then(|s| s.struct_type.clone());
                }
                _ => {
                    let mut kids = node.kids.iter().filter(|n| n.rule.terminal().is_none());
                    node = kids.next()?;
                    if kids.next().is_some() {
                        return None;
                    }
                }
            }
        }
        None
    }
}
