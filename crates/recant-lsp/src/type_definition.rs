use crate::analysis::{Analysis, Resolved};
use crate::json::{Json, object, string};
use crate::symbols::{self, Class};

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
    let ty = hit.symbol.struct_type.as_deref()?;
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
