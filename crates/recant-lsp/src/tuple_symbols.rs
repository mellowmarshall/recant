use crate::symbols::{Class, Symbol};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::{Kind, Token};

pub(crate) fn key(node: &Cst) -> String {
    format!("$tuple{}", node.start)
}

pub(crate) fn positional(tokens: &[Token], at: usize) -> bool {
    at > 0
        && tokens[at - 1].text == "."
        && matches!(tokens[at].kind, Kind::Number(v) if tokens[at].text == v.to_string())
}

pub(crate) fn index(node: &Cst, tokens: &[Token], symbols: &mut Vec<Symbol>) {
    if matches!(node.rule, Rule::ModernTupleType | Rule::ConstTupleLiteral) {
        let span = tokens[node.start].span.to(tokens[node.end - 1].span);
        let owner = key(node);
        symbols.push(Symbol {
            name: owner.clone(),
            class: Class::Struct,
            span,
            selection: span,
            signature: span,
            scope: None,
            owner: Some("$tuples".into()),
            scalar: None,
            struct_type: None,
            initializer: None,
            secret: false,
        });
        for (i, element) in node
            .kids
            .iter()
            .filter(|n| matches!(n.rule, Rule::ModernType | Rule::ConstArrayValue))
            .enumerate()
        {
            let span = tokens[element.start].span.to(tokens[element.end - 1].span);
            let scalar = element
                .kids
                .iter()
                .find(|n| n.rule == Rule::ScalarType)
                .map(|n| tokens[n.start].text.clone());
            symbols.push(Symbol {
                name: i.to_string(),
                class: Class::Field,
                span,
                selection: span,
                signature: span,
                scope: None,
                owner: Some(owner.clone()),
                scalar,
                struct_type: crate::record_array_symbols::record_type(tokens, element),
                initializer: (node.rule == Rule::ConstTupleLiteral).then(|| element.clone()),
                secret: element.kids.iter().any(|n| n.rule == Rule::SecretQualifier),
            });
        }
    }
    for child in &node.kids {
        index(child, tokens, symbols);
    }
}
