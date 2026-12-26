#![doc = "LSP symbol indexing for Edition 2027 traits and generic type parameters."]

use crate::symbols::{Class, Index, Symbol};
use recant_ast::span::Span;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Token;

pub(crate) fn index_type_params(
    node: &Cst,
    tokens: &[Token],
    scope: Span,
    symbols: &mut Vec<Symbol>,
) {
    for param in node
        .kids
        .iter()
        .filter(|n| n.rule == Rule::ConstParameters)
        .flat_map(|n| &n.kids)
        .filter(|n| n.rule == Rule::TypeParameter)
    {
        let Some(id) = param.kids.iter().find(|n| n.rule == Rule::Identifier) else {
            continue;
        };
        let token = &tokens[id.start];
        let span = tokens[param.start].span.to(tokens[param.end - 1].span);
        symbols.push(Symbol {
            name: token.text.clone(),
            class: Class::TypeParam,
            span,
            selection: token.span,
            signature: span,
            scope: Some(scope),
            owner: None,
            scalar: None,
            struct_type: None,
            initializer: None,
            secret: false,
        });
    }
}

impl Index<'_> {
    pub(crate) fn trait_definition(&mut self, node: &Cst) {
        let Some(name_node) = node.kids.iter().find(|n| n.rule == Rule::Identifier) else {
            return;
        };
        let Some(mut symbol) = self.symbol(node, Class::Trait, name_node) else {
            return;
        };
        if let Some(brace) = self.tokens[node.start..node.end]
            .iter()
            .find(|t| t.text == "{")
        {
            symbol.signature = self.tokens[node.start].span.to(brace.span);
        }
        let trait_name = symbol.name.clone();
        let scope = symbol.span;
        crate::const_generics::index(node, self.tokens, scope, &mut self.symbols);
        for item in &node.kids {
            match item.rule {
                Rule::TraitConstItem => {
                    if let Some(id) = item.kids.iter().find(|n| n.rule == Rule::Identifier)
                        && let Some(mut csym) = self.symbol(item, Class::Const, id)
                    {
                        csym.owner = Some(trait_name.clone());
                        csym.scope = Some(scope);
                        self.symbols.push(csym);
                    }
                }
                Rule::TraitMethodItem => {
                    if let Some(id) = item.kids.iter().find(|n| n.rule == Rule::Identifier)
                        && let Some(mut msym) = self.symbol(item, Class::Procedure, id)
                    {
                        if let Some(params) =
                            item.kids.iter().find(|n| n.rule == Rule::ParameterList)
                            && let (Some(a), Some(b)) =
                                (self.tokens.get(item.start), self.tokens.get(params.end - 1))
                        {
                            msym.signature = a.span.to(b.span);
                        }
                        msym.owner = Some(trait_name.clone());
                        msym.scope = Some(scope);
                        crate::const_generics::index(
                            item,
                            self.tokens,
                            msym.span,
                            &mut self.symbols,
                        );
                        self.symbols.push(msym);
                    }
                }
                Rule::TraitConstFnItem => {
                    if let Some(id) = item.kids.iter().find(|n| n.rule == Rule::Identifier)
                        && let Some(mut fsym) = self.symbol(item, Class::ConstFunction, id)
                    {
                        fsym.owner = Some(trait_name.clone());
                        fsym.scope = Some(scope);
                        crate::const_generics::index(
                            item,
                            self.tokens,
                            fsym.span,
                            &mut self.symbols,
                        );
                        self.symbols.push(fsym);
                    }
                }
                _ => {}
            }
        }
        self.symbols.push(symbol);
    }
}
