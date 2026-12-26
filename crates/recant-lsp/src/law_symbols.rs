#![doc = "LSP symbol indexing for Edition 2027 `law` and `proof` blocks."]

use crate::symbols::{Class, Index};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;

impl Index<'_> {
    pub(crate) fn law_or_proof(&mut self, node: &Cst) {
        let is_proof = node.rule == Rule::ProofDefinition;
        let class = if is_proof { Class::Proof } else { Class::Law };
        let Some(name) = node.kids.iter().find(|n| n.rule == Rule::Identifier) else {
            return;
        };
        let Some(mut symbol) = self.symbol(node, class, name) else {
            return;
        };
        let kw = if is_proof { "proof" } else { "law" };
        let Some(keyword) = self.tokens[node.start..name.start]
            .iter()
            .rfind(|token| token.text == kw)
        else {
            return;
        };
        symbol.signature = keyword.span.to(symbol.selection);
        if let Some(params) = node.kids.iter().find(|n| n.rule == Rule::ParameterList) {
            if let Some(end) = self.tokens.get(params.end.saturating_sub(1)) {
                symbol.signature.end = end.span.end;
            }
            for param in params.kids.iter().filter(|n| n.rule == Rule::Parameter) {
                if let Some(decl) = param
                    .kids
                    .iter()
                    .find(|n| n.rule == Rule::ParameterDeclaration)
                    .and_then(|n| n.kids.first())
                {
                    let start = self.symbols.len();
                    self.index_decl_scoped(decl, symbol.span);
                    if let (Some(param_symbol), Some(span)) = (
                        self.symbols.get_mut(start),
                        self.tokens.get(param.start).map(|t| t.span),
                    ) {
                        param_symbol.span.start = span.start;
                        param_symbol.signature.start = span.start;
                        param_symbol.secret |=
                            param.kids.iter().any(|n| n.rule == Rule::SecretQualifier);
                    }
                }
            }
        }
        if let Some(clause) = node
            .kids
            .iter()
            .rev()
            .find(|child| matches!(child.rule, Rule::EffectClause | Rule::ContractClause))
        {
            symbol.signature.end = self.tokens[clause.end - 1].span.end;
        }
        crate::const_generics::index(node, self.tokens, symbol.span, &mut self.symbols);
        self.symbols.push(symbol);
        if let Some(body) = node.kids.iter().find(|n| n.rule == Rule::Statements) {
            self.body(body, None);
        }
    }
}
