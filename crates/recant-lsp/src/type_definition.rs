use crate::analysis::{Analysis, Resolved};
use crate::const_pattern_symbols::ValueType;
use crate::json::{Json, object, string};
use crate::symbols::{self, Class};
use recant_syntax::grammar::Rule;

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
    if !matches!(
        hit.symbol.class,
        Class::Variable | Class::Array | Class::Field | Class::Const
    ) {
        return None;
    }
    let Some(ty) = hit.symbol.struct_type.as_deref() else {
        return payload(doc, &hit);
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
    if let Some((alias, name)) = name.split_once("::") {
        doc.exported_in(doc.module(hit.file, alias)?, name, &classes)
    } else {
        classes
            .into_iter()
            .find_map(|class| doc.named(hit.file, offset, name, Some(class)))
    }
}

fn payload<'a>(doc: &'a Analysis, hit: &Resolved<'a>) -> Option<Resolved<'a>> {
    let node = hit.symbol.initializer.as_ref().filter(|node| {
        matches!(
            node.rule,
            Rule::ModernPatternAlternative | Rule::MatchPattern
        )
    })?;
    match doc.enum_payload_type(hit.file, hit.symbol, node)? {
        ValueType::Record(record) if !record.symbol.name.starts_with("$tuple") => Some(record),
        _ => None,
    }
}
