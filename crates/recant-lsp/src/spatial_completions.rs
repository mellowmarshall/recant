#![doc = "Contextual Edition 2028 completions for regions, channels, fabrics, and channel operations."]

use crate::analysis::Analysis;
use crate::features::completion_item;
use crate::json::{Json, number, object, string};
use crate::spatial_model::{ARCHITECTURES, ChannelOpKind, LINKS};
use crate::symbols::Class;
use recant_syntax::lexer::{Kind, Token};
use std::collections::BTreeSet;

const SCALARS: &[&str] = &[
    "bool", "i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "q16", "q32",
];

pub(crate) fn complete(doc: &Analysis, at: usize, offset: usize, prefix: &str) -> Option<Json> {
    let root = &doc.graph.files[0];
    let tokens = &root.tokens;
    if !doc.spatial.spatial {
        return None;
    }
    let before = &tokens[..at];
    let previous_end = before.last().map_or(0, |t| t.span.end);
    let line = root.text[previous_end..offset]
        .rsplit(['\r', '\n'])
        .next()?;
    if line.contains("//")
        || tokens.get(at).is_some_and(|t| {
            t.span.start < offset
                && offset < t.span.end
                && matches!(t.kind, Kind::String | Kind::ByteString | Kind::Character(_))
        })
    {
        return None;
    }
    if is_region_arch_slot(before) {
        return Some(list_entries(ARCHITECTURES, prefix));
    }
    if let Some(header) = channel_header(before) {
        return complete_channel_header(doc, header, offset, prefix);
    }
    if let Some(op) = channel_op_slot(before) {
        return Some(complete_channel_op(doc, op, previous_end, prefix));
    }
    None
}

fn is_region_arch_slot(before: &[Token]) -> bool {
    matches!(
        before,
        [.., region, name, at_kw]
            if region.matches_terminal("region")
                && name.kind == Kind::Identifier
                && at_kw.text == "at"
    )
}

fn channel_header(before: &[Token]) -> Option<&[Token]> {
    let mut depth = 0usize;
    for (idx, tok) in before.iter().enumerate().rev() {
        match tok.text.as_str() {
            "}" => depth += 1,
            "{" => {
                if depth == 0 {
                    return None;
                }
                depth -= 1;
            }
            ";" if depth == 0 => return None,
            "channel" if depth == 0 && tok.matches_terminal("channel") => {
                return Some(&before[idx..]);
            }
            "region" | "fn" | "struct" | "enum" | "trait" | "impl" | "law" | "proof"
                if depth == 0 =>
            {
                return None;
            }
            _ => {}
        }
    }
    None
}

fn complete_channel_header(
    doc: &Analysis,
    header: &[Token],
    offset: usize,
    prefix: &str,
) -> Option<Json> {
    let last = header.last()?;
    match last.text.as_str() {
        "via" => Some(list_entries(LINKS, prefix)),
        "from" => Some(complete_regions(doc, prefix, None)),
        "to" => {
            let from = header
                .windows(2)
                .find(|w| w[0].text == "from" && w[1].kind == Kind::Identifier)
                .map(|w| w[1].text.as_str());
            Some(complete_regions(doc, prefix, from))
        }
        ":" if header.len() == 3 && header[1].kind == Kind::Identifier => {
            Some(complete_stream_snippet(prefix))
        }
        "<" if matches!(header, [.., stream, _] if stream.text == "Stream") => {
            let items = SCALARS
                .iter()
                .filter(|ty| ty.starts_with(prefix))
                .map(|ty| {
                    completion_item(
                        ty,
                        25,
                        crate::keyword_docs::keyword_detail(ty),
                        Some("Channel stream scalar element type."),
                    )
                })
                .collect();
            Some(Json::Array(items))
        }
        "," if matches!(header, [.., stream, lt, elem, _] if stream.text == "Stream" && lt.text == "<" && crate::symbols::scalar(&elem.text)) =>
        {
            let defaults = ["1", "2", "4", "8", "16"];
            let mut items: Vec<Json> = defaults
                .iter()
                .filter(|cap| cap.starts_with(prefix))
                .map(|cap| completion_item(cap, 21, "Channel FIFO capacity in elements", None))
                .collect();
            let mut seen: BTreeSet<&str> = defaults.into_iter().collect();
            for hit in doc.visible(0, offset) {
                let s = hit.symbol;
                if s.class == Class::Const && s.name.starts_with(prefix) && seen.insert(&s.name) {
                    items.push(completion_item(
                        &s.name,
                        Class::Const.completion(),
                        "Constant channel capacity",
                        None,
                    ));
                }
            }
            Some(Json::Array(items))
        }
        _ => None,
    }
}

fn complete_stream_snippet(prefix: &str) -> Json {
    if !"Stream<T, N>".starts_with(prefix) {
        return Json::Array(Vec::new());
    }
    Json::Array(vec![object([
        ("label", string("Stream<T, N>")),
        ("kind", number(22)),
        ("detail", string("Bounded reversible channel stream type")),
        ("insertText", string("Stream<${1:u32}, ${2:1}>")),
        ("insertTextFormat", number(2)),
        (
            "documentation",
            object([
                ("kind", string("markdown")),
                (
                    "value",
                    string(
                        "Single-producer, single-consumer bounded FIFO stream `Stream<T, N>` with scalar element type `T` and positive constant capacity `N`.",
                    ),
                ),
            ]),
        ),
    ])])
}

fn complete_regions(doc: &Analysis, prefix: &str, exclude: Option<&str>) -> Json {
    let mut seen = BTreeSet::new();
    let mut items = Vec::new();
    for region in &doc.spatial.regions {
        if exclude == Some(region.name.as_str())
            || !region.name.starts_with(prefix)
            || !seen.insert(region.name.as_str())
        {
            continue;
        }
        let detail = format!("region at {}", region.effective_arch());
        let doc_comment = doc.indexes[0]
            .iter()
            .find(|s| s.class == Class::Region && s.selection == region.selection)
            .and_then(|s| crate::doc_comments::for_symbol(&doc.graph.files[0], s));
        items.push(completion_item(
            &region.name,
            Class::Region.completion(),
            &detail,
            doc_comment.as_deref(),
        ));
    }
    Json::Array(items)
}

fn channel_op_slot(before: &[Token]) -> Option<ChannelOpKind> {
    let last = before.last()?;
    if last.kind != Kind::Terminal {
        return None;
    }
    match last.text.as_str() {
        "send" => Some(ChannelOpKind::Send),
        "recv" => Some(ChannelOpKind::Recv),
        "commit" => Some(ChannelOpKind::Commit),
        _ => None,
    }
}

fn complete_channel_op(doc: &Analysis, op: ChannelOpKind, offset: usize, prefix: &str) -> Json {
    let enclosing = doc.spatial.enclosing_region(offset);
    let mut seen = BTreeSet::new();
    let mut items = Vec::new();
    for ch in &doc.spatial.channels {
        if !ch.name.starts_with(prefix) || !seen.insert(ch.name.as_str()) {
            continue;
        }
        if let Some(region) = enclosing {
            let matches_endpoint = match op {
                ChannelOpKind::Send | ChannelOpKind::Unsend => {
                    ch.from.is_none() || ch.from.as_deref() == Some(region.name.as_str())
                }
                ChannelOpKind::Recv | ChannelOpKind::Unrecv | ChannelOpKind::Commit => {
                    ch.to.is_none() || ch.to.as_deref() == Some(region.name.as_str())
                }
            };
            if !matches_endpoint {
                continue;
            }
        }
        let detail = ch.detail();
        let doc_comment = doc.indexes[0]
            .iter()
            .find(|s| s.class == Class::Channel && s.selection == ch.selection)
            .and_then(|s| crate::doc_comments::for_symbol(&doc.graph.files[0], s));
        let markdown = match doc_comment {
            Some(comment) => format!("{detail}\n\n{comment}"),
            None => detail.clone(),
        };
        items.push(completion_item(
            &ch.name,
            Class::Channel.completion(),
            &detail,
            Some(&markdown),
        ));
    }
    Json::Array(items)
}

fn list_entries(entries: &[(&str, &str)], prefix: &str) -> Json {
    Json::Array(
        entries
            .iter()
            .filter(|&&(name, _)| name.starts_with(prefix))
            .map(|&(name, detail)| completion_item(name, 20, detail, Some(detail)))
            .collect(),
    )
}
