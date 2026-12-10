use crate::analysis::{Analysis, Resolved};
use crate::json::{Json, object, string};
use crate::symbols::{self, Class};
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

fn target(doc: &Analysis, offset: usize) -> Option<Resolved<'_>> {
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
    let Some(ty) = hit.symbol.struct_type.as_deref() else {
        return match doc.inferred_record(&hit) {
            Some(record) if record.symbol.class == Class::Variant => enclosing_enum(doc, &record),
            Some(record) => Some(record).filter(user_record),
            None => variant_value(doc, &hit, 8),
        };
    };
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
    let mut enums = doc.indexes[hit.file]
        .iter()
        .filter(|s| s.class == Class::Enum && s.owner.is_none() && s.name == owner);
    let first = enums.clone().next();
    enums
        .find(|s| s.span.start <= span.start && span.end <= s.span.end)
        .or(first)
        .map(|symbol| Resolved {
            file: hit.file,
            symbol,
            secret: false,
        })
}

fn variant_value<'a>(doc: &'a Analysis, hit: &Resolved<'a>, depth: usize) -> Option<Resolved<'a>> {
    let depth = depth.checked_sub(1)?;
    let value = hit.symbol.initializer.as_ref()?;
    if !matches!(value.rule, Rule::Expression | Rule::ConstArrayValue) {
        return None;
    }
    let tokens = doc.graph.files[hit.file]
        .tokens
        .get(value.start..value.end)?;
    let path = tokens
        .iter()
        .take_while(|t| t.kind == Kind::Identifier || t.text == "::")
        .count();
    if path == 0 || !constructed(&tokens[path..]) {
        return None;
    }
    let found = doc.resolve(hit.file, value.start + path - 1)?;
    match found.symbol.class {
        Class::Variant => enclosing_enum(doc, &found),
        Class::Const | Class::Variable if found.symbol.struct_type.is_none() => {
            variant_value(doc, &found, depth)
        }
        _ => None,
    }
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
