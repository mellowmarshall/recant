use crate::analysis::Analysis;
use crate::cleanup_patterns::child;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;

pub(crate) fn expression_type<'a>(
    doc: &'a Analysis,
    node: &Cst,
    depth: usize,
) -> Option<Option<&'a str>> {
    let depth = depth.checked_sub(1)?;
    let tokens = &doc.graph.files[0].tokens;
    match node.rule {
        Rule::Number | Rule::CharacterLiteral | Rule::VariantTag => return Some(None),
        Rule::Place => {
            let hit = doc.resolve(0, node.end.checked_sub(1)?)?;
            let ty = doc.scalar_type(hit.file, hit.symbol)?;
            return crate::symbols::scalar(ty).then_some(Some(ty));
        }
        Rule::ConstCall => {
            let name = child(node, Rule::Identifier)?;
            let hit = doc.resolve(0, name.end.checked_sub(1)?)?;
            let ty = doc.scalar_type(hit.file, hit.symbol)?;
            return crate::symbols::scalar(ty).then_some(Some(ty));
        }
        Rule::Cast => {
            if let Some(target) = node.kids.iter().rfind(|n| n.rule == Rule::CastType) {
                let ty = tokens[target.start].text.as_str();
                return crate::symbols::scalar(ty).then_some(Some(ty));
            }
        }
        Rule::ArrayElement | Rule::Shift => return expression_type(doc, node.kids.first()?, depth),
        Rule::Comparison | Rule::Expression | Rule::Conjunction if node.kids.len() > 1 => {
            return Some(Some("bool"));
        }
        Rule::Unary if tokens[node.start].text == "!" => return Some(Some("bool")),
        _ => {}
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
    let mut ty = expression_type(doc, values.next()?, depth)?;
    for node in values {
        let rhs = expression_type(doc, node, depth)?;
        if ty.is_none() {
            ty = rhs;
        } else if rhs.is_some() && rhs != ty {
            return None;
        }
    }
    Some(ty)
}
