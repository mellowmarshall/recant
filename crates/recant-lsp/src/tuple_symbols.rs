use crate::analysis::Analysis;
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

pub(crate) fn written(doc: &Analysis, file: usize, owner: &Symbol) -> Option<String> {
    let literal = doc.indexes[file]
        .iter()
        .any(|f| f.owner.as_deref() == Some(&owner.name) && f.initializer.is_some());
    let text = &doc.graph.files[file].text;
    let written = text
        .get(owner.span.start..owner.span.end)
        .filter(|_| !literal)?;
    let words: Vec<_> = written.split_whitespace().collect();
    Some(doc.shown(file, &words.join(" ")))
}

pub(crate) fn shown(doc: &Analysis, file: usize, symbol: &Symbol) -> Option<Option<String>> {
    let source = &doc.graph.files[file];
    let tokens = &source.tokens;
    let inferred = |start: usize, end: usize| {
        let local =
            || (file == 0).then(|| crate::const_let_types::composite(doc, start, end).flatten());
        Some(symbol)
            .filter(|symbol| symbol.class == Class::Const)
            .and_then(|_| crate::const_value_types::shape(doc, file, start, end))
            .or_else(|| local().flatten())
    };
    if let Some(key) = symbol.struct_type.as_deref().filter(|k| k.starts_with('$')) {
        let Some(owner) = doc.indexes[file]
            .iter()
            .find(|s| s.class == Class::Struct && s.name == key)
        else {
            return Some(None);
        };
        let literal = doc.indexes[file]
            .iter()
            .any(|f| f.owner.as_deref() == Some(key) && f.initializer.is_some());
        if !literal {
            return Some(written(doc, file, owner));
        }
        let start = tokens.partition_point(|t| t.span.start < owner.span.start);
        let end = tokens.partition_point(|t| t.span.end <= owner.span.end);
        return Some(inferred(start, end));
    }
    let value = symbol.initializer.as_ref().filter(|n| {
        matches!(symbol.class, Class::Variable | Class::Const | Class::Field)
            && symbol.scalar.as_deref().is_none_or(|ty| ty == "word")
            && !matches!(
                n.rule,
                Rule::ConstLet
                    | Rule::ConstFor
                    | Rule::ConstComprehension
                    | Rule::ModernPatternAlternative
            )
    })?;
    let (start, end) = (value.start, value.end);
    let grouped = end > start + 1
        && tokens[start].text == "("
        && crate::const_receiver::opener(tokens, end - 1) == Some(start)
        && crate::const_array_shape::commas(tokens, start + 1, end - 1)
            .is_some_and(|commas| !commas.is_empty());
    match inferred(start, end) {
        Some(shape) if shape.starts_with('(') => Some(Some(shape)),
        _ => grouped.then_some(None),
    }
}
