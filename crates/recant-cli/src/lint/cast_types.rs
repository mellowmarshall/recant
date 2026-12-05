use super::rules::{Surface, children};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use std::collections::BTreeMap;

type Types = BTreeMap<String, String>;

pub(super) fn identities<'a>(source: &Surface<'_>, tree: &'a Cst) -> Vec<&'a Cst> {
    let mut aliases = Types::new();
    let mut nodes = vec![tree];
    let mut definitions = Vec::new();
    while let Some(node) = nodes.pop() {
        if node.rule == Rule::TypeAlias {
            definitions.push(node);
        }
        nodes.extend(&node.kids);
    }
    for _ in 0..definitions.len() {
        for node in &definitions {
            if let (Some(name), Some(ty)) = (
                children(node, Rule::Identifier).next(),
                children(node, Rule::ModernType).next(),
            ) && let Some(ty) = scalar(source, ty, &aliases)
            {
                aliases.insert(source.words(name).collect(), ty);
            }
        }
    }
    let mut types = Types::new();
    for header in children(tree, Rule::ModuleHeader) {
        declarations(source, header, &aliases, &mut types);
    }
    let mut found = Vec::new();
    visit(source, tree, &aliases, &mut types, &mut found);
    found
}

fn scalar(source: &Surface<'_>, node: &Cst, aliases: &Types) -> Option<String> {
    let name: String = source.words(node).filter(|w| *w != "secret").collect();
    match name.as_str() {
        "u32" | "i32" | "u64" | "i64" | "u8" | "i8" | "u16" | "i16" | "bool" | "word" => Some(name),
        _ => aliases.get(&name).cloned(),
    }
}

fn declarations(source: &Surface<'_>, node: &Cst, aliases: &Types, types: &mut Types) {
    if matches!(
        node.rule,
        Rule::StructDefinition | Rule::EnumDefinition | Rule::TypeAlias
    ) {
        return;
    }
    bind(source, node, aliases, types);
    for child in &node.kids {
        declarations(source, child, aliases, types);
    }
}

fn bind(source: &Surface<'_>, node: &Cst, aliases: &Types, types: &mut Types) {
    let ids: Vec<_> = children(node, Rule::Identifier).collect();
    let (name, ty) = match node.rule {
        Rule::VariableDeclaration
        | Rule::ArrayDeclaration
        | Rule::LocalStatement
        | Rule::LetStatement
        | Rule::ConstDeclaration => {
            let Some(name) = ids.first() else { return };
            let ty = node
                .kids
                .iter()
                .find(|n| {
                    matches!(
                        n.rule,
                        Rule::ScalarType | Rule::ModernScalarType | Rule::ModernType
                    )
                })
                .and_then(|ty| scalar(source, ty, aliases));
            let ty = ty.or_else(|| {
                matches!(
                    node.rule,
                    Rule::LetStatement | Rule::LocalStatement | Rule::ConstDeclaration
                )
                .then(|| {
                    children(node, Rule::Expression)
                        .next()
                        .and_then(|expr| expression(source, expr, aliases, types))
                        .filter(|ty| ty != "literal")
                })
                .flatten()
            });
            (*name, ty)
        }
        Rule::StructDeclaration | Rule::EnumDeclaration => {
            let [ty, name] = ids.as_slice() else { return };
            (*name, scalar(source, ty, aliases))
        }
        _ => return,
    };
    types.insert(source.words(name).collect(), ty.unwrap_or_default());
}

fn visit<'a>(
    source: &Surface<'_>,
    node: &'a Cst,
    aliases: &Types,
    types: &mut Types,
    found: &mut Vec<&'a Cst>,
) {
    if matches!(
        node.rule,
        Rule::StructDefinition | Rule::EnumDefinition | Rule::TypeAlias
    ) {
        return;
    }
    if matches!(
        node.rule,
        Rule::Procedure | Rule::LocalStatement | Rule::WithStatement | Rule::ForStatement
    ) {
        let mut scope = types.clone();
        if node.rule == Rule::LocalStatement {
            bind(source, node, aliases, &mut scope);
        }
        for child in &node.kids {
            visit(source, child, aliases, &mut scope, found);
        }
        return;
    }
    if node.rule == Rule::Cast {
        let mut previous = node
            .kids
            .first()
            .and_then(|n| expression(source, n, aliases, types));
        for target in children(node, Rule::CastType) {
            let ty = scalar(source, target, aliases);
            if ty
                .as_deref()
                .is_some_and(|ty| matches!(ty, "u32" | "i32" | "u64" | "i64"))
                && previous == ty
            {
                found.push(target);
            }
            previous = ty;
        }
    }
    bind(source, node, aliases, types);
    for child in &node.kids {
        if matches!(
            node.rule,
            Rule::IfStatement | Rule::MatchArm | Rule::LoopStatement
        ) {
            visit(source, child, aliases, &mut types.clone(), found);
        } else {
            visit(source, child, aliases, types, found);
        }
    }
}

fn expression(source: &Surface<'_>, node: &Cst, aliases: &Types, types: &Types) -> Option<String> {
    match node.rule {
        Rule::Number | Rule::CharacterLiteral => return Some("literal".into()),
        Rule::Place => {
            return types
                .get(&source.words(node).collect::<String>())
                .cloned()
                .filter(|ty| !ty.is_empty());
        }
        Rule::ArrayElement => {
            return children(node, Rule::Place)
                .next()
                .and_then(|p| expression(source, p, aliases, types));
        }
        Rule::Cast => {
            if let Some(target) = children(node, Rule::CastType).last() {
                return scalar(source, target, aliases);
            }
        }
        _ => {}
    }
    if node.kids.iter().any(|n| {
        matches!(
            n.rule,
            Rule::ComparisonOperator | Rule::LogicalAnd | Rule::LogicalOr
        ) || (n.rule == Rule::PrefixOperator && source.text(n) == "!")
    }) {
        return Some("bool".into());
    }
    let mut values = node.kids.iter().filter(|n| {
        n.rule.terminal().is_none()
            && !matches!(
                n.rule,
                Rule::SumOperator
                    | Rule::ProductOperator
                    | Rule::ShiftOperator
                    | Rule::PrefixOperator
            )
    });
    let mut ty = expression(source, values.next()?, aliases, types)?;
    if node.rule == Rule::Shift {
        return Some(ty);
    }
    for child in values {
        let rhs = expression(source, child, aliases, types)?;
        if ty == "literal" {
            ty = rhs;
        } else if rhs != "literal" && rhs != ty {
            return None;
        }
    }
    Some(ty)
}
