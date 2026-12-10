use crate::analysis::{Analysis, Resolved};
use crate::json::{Json, object, string};
use crate::symbols::{self, Class};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::{Kind, Token};

pub(crate) fn find(doc: &Analysis, offset: usize) -> Json {
    target(doc, offset).map_or(Json::Null, |hit| {
        let source = &doc.graph.files[hit.file];
        object([
            ("uri", string(&source.uri)),
            (
                "range",
                doc.lines[hit.file].range(&source.text, hit.symbol.selection),
            ),
        ])
    })
}

pub(crate) fn target(doc: &Analysis, offset: usize) -> Option<Resolved<'_>> {
    let index = symbols::token_at(&doc.graph.files[0].tokens, offset)?;
    if !symbols::contains(doc.graph.files[0].tokens[index].span, offset) {
        return None;
    }
    let hit = doc.resolve(0, index)?;
    if matches!(
        hit.symbol.class,
        Class::Struct | Class::Enum | Class::TypeAlias
    ) {
        return Some(hit);
    }
    if hit.symbol.class == Class::Variant {
        return enclosing_enum(doc, &hit);
    }
    if !matches!(
        hit.symbol.class,
        Class::Variable | Class::Array | Class::Field | Class::Const
    ) {
        return None;
    }
    resolve_symbol(doc, &hit, DEPTH)
}

#[doc = "How many symbol hops and `if`/`match` levels a value is followed through."]
const DEPTH: usize = 8;

fn named_type<'a>(doc: &'a Analysis, hit: &Resolved<'a>, ty: &str) -> Option<Resolved<'a>> {
    let mut name = ty
        .strip_prefix("type ")
        .or_else(|| ty.strip_prefix("enum "))
        .unwrap_or(ty);
    let offset = hit.symbol.selection.start;
    if name == "Self" {
        name = doc.indexes[hit.file]
            .iter()
            .find(|s| s.class == Class::Impl && symbols::contains(s.span, offset))?
            .name
            .strip_prefix("impl ")?;
    }
    let classes = [Class::Struct, Class::Enum, Class::TypeAlias];
    let found = if let Some((alias, name)) = name.split_once("::") {
        match doc.module(hit.file, alias) {
            Some(module) => doc
                .exported_in(module, name, &classes)
                .or_else(|| doc.exported_in(module, name.rsplit_once("::")?.0, &[Class::Enum])),
            None => doc.named(hit.file, offset, alias, Some(Class::Enum)),
        }
    } else {
        classes
            .into_iter()
            .find_map(|class| doc.named(hit.file, offset, name, Some(class)))
    };
    found.filter(user_record)
}

fn user_record(record: &Resolved<'_>) -> bool {
    !record.symbol.name.starts_with("$tuple")
}

fn enclosing_enum<'a>(doc: &'a Analysis, hit: &Resolved<'a>) -> Option<Resolved<'a>> {
    let owner = hit.symbol.owner.as_deref()?;
    let span = hit.symbol.span;
    doc.indexes[hit.file]
        .iter()
        .find(|s| {
            s.class == Class::Enum
                && s.owner.is_none()
                && s.name == owner
                && s.span.start <= span.start
                && span.end <= s.span.end
        })
        .map(|symbol| Resolved {
            file: hit.file,
            symbol,
            secret: false,
        })
}

fn resolve_symbol<'a>(doc: &'a Analysis, hit: &Resolved<'a>, depth: usize) -> Option<Resolved<'a>> {
    if let Some(ty) = hit.symbol.struct_type.as_deref() {
        return named_type(doc, hit, ty);
    }
    match doc.inferred_record(hit) {
        Some(record) if record.symbol.class == Class::Variant => enclosing_enum(doc, &record),
        Some(record) => Some(record).filter(user_record),
        None => {
            let value = hit.symbol.initializer.as_ref()?;
            if !matches!(value.rule, Rule::Expression | Rule::ConstArrayValue) {
                return None;
            }
            value_type(doc, hit.file, value, depth.checked_sub(1)?)
        }
    }
}

fn value_type<'a>(
    doc: &'a Analysis,
    file: usize,
    mut node: &Cst,
    depth: usize,
) -> Option<Resolved<'a>> {
    loop {
        node = match node.rule {
            Rule::ConstIfExpression => return branches(doc, file, node, depth),
            Rule::ConstMatchExpression => {
                let arms = node
                    .kids
                    .iter()
                    .filter(|k| k.rule == Rule::ConstMatchExprArm);
                let bodies = arms.map(|arm| {
                    arm.kids
                        .last()
                        .filter(|k| matches!(k.rule, Rule::ConstBlock | Rule::Expression))
                });
                return agree(doc, file, bodies.collect(), depth);
            }
            Rule::ConstBlock => tail(node)?,
            Rule::Primary => match node.kids.as_slice() {
                [open, inner, close]
                    if open.rule == Rule::LeftParenthesis
                        && inner.rule == Rule::Expression
                        && close.rule == Rule::RightParenthesis =>
                {
                    inner
                }
                [only]
                    if matches!(
                        only.rule,
                        Rule::ConstIfExpression | Rule::ConstMatchExpression
                    ) =>
                {
                    only
                }
                _ => return leaf(doc, file, node, depth),
            },
            Rule::ConstRecordLiteral => return leaf(doc, file, node, depth),
            _ => match node.kids.as_slice() {
                [only] => only,
                _ => return None,
            },
        };
    }
}

fn tail(block: &Cst) -> Option<&Cst> {
    let [.., last, close] = block.kids.as_slice() else {
        return None;
    };
    if close.rule != Rule::RightBrace || last.rule != Rule::ConstStatement {
        return None;
    }
    match last.kids.as_slice() {
        [value] if value.rule == Rule::Expression => Some(value),
        _ => None,
    }
}

fn branches<'a>(
    doc: &'a Analysis,
    file: usize,
    mut node: &Cst,
    depth: usize,
) -> Option<Resolved<'a>> {
    let mut arms = Vec::new();
    loop {
        let mut parts = node
            .kids
            .iter()
            .filter(|k| matches!(k.rule, Rule::ConstBlock | Rule::ConstIfExpression));
        let (Some(then), Some(other), None) = (parts.next(), parts.next(), parts.next()) else {
            return None;
        };
        if then.rule != Rule::ConstBlock {
            return None;
        }
        arms.push(Some(then));
        if other.rule == Rule::ConstBlock {
            arms.push(Some(other));
            return agree(doc, file, arms, depth);
        }
        node = other;
    }
}

fn agree<'a>(
    doc: &'a Analysis,
    file: usize,
    bodies: Vec<Option<&Cst>>,
    depth: usize,
) -> Option<Resolved<'a>> {
    let depth = depth.checked_sub(1)?;
    let mut found: Option<Resolved<'a>> = None;
    for body in bodies {
        let next = value_type(doc, file, body?, depth).filter(user_record)?;
        if let Some(seen) = &found
            && (seen.file, seen.symbol.selection) != (next.file, next.symbol.selection)
        {
            return None;
        }
        found = Some(next);
    }
    found
}

fn leaf<'a>(doc: &'a Analysis, file: usize, node: &Cst, depth: usize) -> Option<Resolved<'a>> {
    let tokens = doc.graph.files[file].tokens.get(node.start..node.end)?;
    let (last, end) = path(tokens)?;
    let rest = &tokens[end..];
    let found = doc.resolve(file, node.start + last)?;
    match found.symbol.class {
        Class::Variant if constructed(rest) => enclosing_enum(doc, &found),
        Class::Struct | Class::TypeAlias
            if rest.first().is_some_and(|t| t.text == "{") && constructed(rest) =>
        {
            Some(found).filter(user_record)
        }
        Class::Const | Class::Variable | Class::Field if rest.is_empty() => {
            resolve_symbol(doc, &found, depth)
        }
        _ => None,
    }
}

fn path(tokens: &[Token]) -> Option<(usize, usize)> {
    if tokens.first()?.kind != Kind::Identifier {
        return None;
    }
    let text = |at: usize| tokens.get(at).map(|t| t.text.as_str());
    let (mut last, mut at) = (0, 1);
    loop {
        if text(at) == Some("::") && text(at + 1) == Some("<") {
            at = angle(tokens, at + 1)?;
        }
        if text(at) == Some("::")
            && tokens
                .get(at + 1)
                .is_some_and(|t| t.kind == Kind::Identifier)
        {
            last = at + 1;
            at += 2;
        } else {
            return Some((last, at));
        }
    }
}

fn angle(tokens: &[Token], open: usize) -> Option<usize> {
    let (mut angles, mut nest) = (0usize, 0usize);
    for (at, token) in tokens.iter().enumerate().skip(open) {
        match token.text.as_str() {
            "(" | "[" | "{" => nest += 1,
            ")" | "]" | "}" => nest = nest.checked_sub(1)?,
            "<" if nest == 0 && tokens[at - 1].text == "::" => angles += 1,
            ">" if nest == 0 => angles = angles.checked_sub(1)?,
            ">>" if nest == 0 => angles = angles.checked_sub(2)?,
            _ => {}
        }
        if angles == 0 {
            return Some(at + 1);
        }
    }
    None
}

fn constructed(payload: &[Token]) -> bool {
    let Some(open) = payload.first() else {
        return true;
    };
    if !matches!(open.text.as_str(), "(" | "{") {
        return false;
    }
    let mut depth = 0usize;
    for (index, token) in payload.iter().enumerate() {
        match token.text.as_str() {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth == 0 {
            return index + 1 == payload.len();
        }
    }
    false
}
