use super::{Class, Index, child};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;

impl Index<'_> {
    pub(super) fn pattern_bindings(&mut self, arm: &Cst) {
        let Some(body) = child(arm, Rule::Statements) else {
            return;
        };
        let Some(pattern) = child(arm, Rule::MatchPattern) else {
            return;
        };
        let alternatives: Vec<_> = pattern
            .kids
            .iter()
            .filter(|p| p.rule == Rule::ModernPatternAlternative)
            .collect();
        if alternatives.len() > 1 {
            return;
        }
        let pattern = alternatives.first().copied().unwrap_or(pattern);
        let fields =
            child(pattern, Rule::TuplePattern).or_else(|| child(pattern, Rule::RecordPattern));
        if let (Some(fields), Some(mut scope)) = (fields, self.span(body)) {
            if body.end == self.tokens.len() {
                scope.end = scope.end.saturating_add(1);
            }
            if let Some(guard) = child(arm, Rule::MatchGuard).and_then(|g| self.span(g)) {
                scope.start = guard.start;
            }
            for name in fields.kids.iter().filter(|n| n.rule == Rule::Identifier) {
                if let Some(mut symbol) = self.symbol(name, Class::Variable, name) {
                    if symbol.name == "_" && recant_syntax::edition::is_modern(self.tokens) {
                        continue;
                    }
                    symbol.scope = Some(scope);
                    symbol.initializer = Some(pattern.clone());
                    self.symbols.push(symbol);
                }
            }
        }
    }
}
