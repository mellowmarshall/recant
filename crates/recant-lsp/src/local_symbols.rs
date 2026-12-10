use super::{Class, Index, child};
use recant_ast::span::Span;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;

impl Index<'_> {
    pub(super) fn body(&mut self, node: &Cst, with_end: Option<usize>) {
        for stmt in node.kids.iter().filter(|node| node.rule == Rule::Statement) {
            let Some(form) = stmt.kids.first() else {
                continue;
            };
            if let Some(name) = child(form, Rule::Identifier) {
                let end = with_end.or_else(|| {
                    self.span(node).map(|s| {
                        if node.end == self.tokens.len() {
                            s.end.saturating_add(1)
                        } else {
                            s.end
                        }
                    })
                });
                self.binding(form, name, end);
            }
            if form.rule == Rule::ModernIfLet {
                self.pattern_bindings(form);
            }
            if form.rule == Rule::MatchStatement {
                for arm in form.kids.iter().filter(|arm| arm.rule == Rule::MatchArm) {
                    self.match_arm(arm);
                }
            }
            let end = (form.rule == Rule::WithStatement)
                .then(|| {
                    self.span(form).map(|span| {
                        span.end
                            .saturating_add(usize::from(form.end == self.tokens.len()))
                    })
                })
                .flatten();
            for (index, body) in form
                .kids
                .iter()
                .filter(|node| node.rule == Rule::Statements)
                .enumerate()
            {
                self.body(body, (index == 0).then_some(end).flatten());
            }
        }
    }

    fn match_arm(&mut self, arm: &Cst) {
        let Some(body) = child(arm, Rule::Statements) else {
            return;
        };
        self.pattern_bindings(arm);
        self.body(body, None);
    }

    fn binding(&mut self, node: &Cst, name: &Cst, with_end: Option<usize>) {
        let Some(mut symbol) = self.symbol(node, Class::Variable, name) else {
            return;
        };
        let mut scope = match node.rule {
            Rule::LetStatement => with_end.map(|end| Span::new(symbol.span.end, end)),
            Rule::LocalStatement => child(node, Rule::Statements)
                .and_then(|body| self.span(body))
                .map(|body| Span::new(body.start, symbol.span.end)),
            Rule::ForStatement => {
                symbol.scalar = Some("word".into());
                child(node, Rule::Statements).and_then(|body| self.span(body))
            }
            _ => return,
        };
        if let Some(span) = &mut scope
            && node.end == self.tokens.len()
        {
            span.end = span.end.saturating_add(1);
        }
        let Some(scope) = scope else { return };
        let header_end = match node.rule {
            Rule::ForStatement => name.end,
            _ => node
                .kids
                .iter()
                .find(|child| child.rule == Rule::Assign)
                .map_or_else(
                    || child(node, Rule::Statements).map_or(node.end, |body| body.start),
                    |node| node.start,
                ),
        };
        symbol.signature.end = self.tokens[header_end - 1].span.end;
        symbol.struct_type = crate::record_array_symbols::record_type(self.tokens, node);
        symbol.initializer = node
            .kids
            .iter()
            .find(|n| matches!(n.rule, Rule::Expression | Rule::ConstArrayValue))
            .cloned();
        if node.rule == Rule::ForStatement && symbol.initializer.is_some() {
            symbol.scalar = None;
            symbol.initializer = Some(Cst {
                rule: Rule::ModernForRange,
                start: name.end,
                end: node.end,
                kids: node
                    .kids
                    .iter()
                    .filter(|n| n.rule == Rule::Expression)
                    .take(2)
                    .cloned()
                    .collect(),
            });
        }
        symbol.scope = Some(scope);
        self.symbols.push(symbol);
    }
}
