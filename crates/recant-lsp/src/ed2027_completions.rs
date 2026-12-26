//! Completions for Edition 2027 signature and vector type positions.

use crate::analysis::Analysis;
use crate::effect_clause::Clause;
use crate::features::completion_item;
use crate::json::Json;
use crate::symbols::Class;
use recant_syntax::lexer::{Kind, Token};
use std::collections::BTreeSet;

pub(crate) fn complete(doc: &Analysis, at: usize, offset: usize, prefix: &str) -> Option<Json> {
    let root = &doc.graph.files[0];
    let tokens = &root.tokens;
    if !recant_syntax::edition::is_modern(tokens) {
        return None;
    }
    let before = &tokens[..at];
    let gap = before.last().map_or(0, |t| t.span.end);
    let line = root.text[gap..offset].rsplit(['\r', '\n']).next()?;
    if line.contains("//")
        || tokens.get(at).is_some_and(|t| {
            t.span.start < offset
                && offset < t.span.end
                && matches!(t.kind, Kind::String | Kind::ByteString | Kind::Character(_))
        })
    {
        return None;
    }
    if let Some((clause, open)) = Clause::slot(root, at) {
        let listed = tokens[open + 1..].iter().take_while(|t| {
            t.text == ","
                || (t.kind == Kind::Identifier
                    && !matches!(t.text.as_str(), "needs" | "fails" | "requires" | "ensures"))
        });
        let items = clause
            .entries()
            .iter()
            .filter(|(name, _)| {
                name.starts_with(prefix) && !listed.clone().any(|t| t.text == *name)
            })
            .map(|&(name, detail)| completion_item(name, 20, detail, Some(detail)))
            .collect();
        return Some(Json::Array(items));
    }

    let (labels, class, detail) = match before {
        [.., simd, angle] if simd.text == "simd" && angle.text == "<" => (
            &["u8", "i8", "u16", "i16", "u32", "i32"][..],
            Class::TypeParam,
            "SIMD integer lane type",
        ),
        [head @ .., comma] if comma.text == "," && simd_lane(head) => {
            (&["2", "4", "8", "16"][..], Class::Const, "SIMD lane count")
        }
        _ => return proof_targets(doc, offset, prefix, at),
    };
    let mut items: Vec<_> = labels
        .iter()
        .filter(|label| label.starts_with(prefix))
        .map(|label| completion_item(label, class.completion(), detail, None))
        .collect();
    let mut seen: BTreeSet<_> = labels.iter().copied().collect();
    for hit in doc.visible(0, offset) {
        let symbol = hit.symbol;
        if symbol.class == class && symbol.name.starts_with(prefix) && seen.insert(&symbol.name) {
            items.push(completion_item(
                &symbol.name,
                class.completion(),
                detail,
                None,
            ));
        }
    }
    Some(Json::Array(items))
}

fn simd_lane(tokens: &[Token]) -> bool {
    let Some((lane, mut head)) = tokens.split_last() else {
        return false;
    };
    if lane.kind != Kind::Identifier && !crate::symbols::scalar(&lane.text) {
        return false;
    }
    while let [rest @ .., name, sep] = head
        && sep.text == "::"
        && name.kind == Kind::Identifier
    {
        head = rest;
    }
    if let [rest @ .., secret] = head
        && secret.text == "secret"
    {
        head = rest;
    }
    matches!(head, [.., simd, angle] if simd.text == "simd" && angle.text == "<")
}

fn proof_targets(doc: &Analysis, offset: usize, prefix: &str, at: usize) -> Option<Json> {
    let tokens = &doc.graph.files[0].tokens;
    let (end, module) = match &tokens[..at] {
        [.., _, sep] if sep.text == "::" => (at - 2, Some(at - 2)),
        _ => (at, None),
    };
    let [.., proof, name, keyword] = &tokens[..end] else {
        return None;
    };
    if proof.text != "proof" || name.kind != Kind::Identifier || keyword.text != "for" {
        return None;
    }
    let candidates = match module {
        Some(base) => {
            let mut hits = doc.module_members(0, base);
            if let Some(members) = doc.variants(0, base, offset) {
                hits.extend(members.filter(|hit| hit.symbol.class == Class::Procedure));
            }
            hits
        }
        None => doc.visible(0, offset).collect(),
    };
    let mut seen = BTreeSet::new();
    let mut items = Vec::new();
    for hit in candidates {
        let s = hit.symbol;
        if s.callable()
            && s.name != "main"
            && (module.is_some() || s.name != name.text)
            && s.name.starts_with(prefix)
            && seen.insert(&s.name)
        {
            let source = &doc.graph.files[hit.file];
            let signature = &source.text[s.signature.start..s.signature.end];
            let docs = crate::doc_comments::for_symbol(source, s);
            items.push(completion_item(
                &s.name,
                s.class.completion(),
                signature,
                docs.as_deref(),
            ));
        }
    }
    Some(Json::Array(items))
}
