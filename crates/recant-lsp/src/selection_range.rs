use crate::analysis::Analysis;
use crate::json::{Json, object};
use crate::utf16::Lines;
use crate::{syntax_nodes, syntax_ranges};
use recant_ast::span::Span;

pub(crate) fn find(doc: Option<&Analysis>, params: &Json) -> Json {
    let Some(positions) = params.get("positions").and_then(Json::array) else {
        return Json::Array(Vec::new());
    };
    let Some(doc) = doc else {
        return Json::Array(
            positions
                .iter()
                .map(|_| object([("range", crate::utf16::point())]))
                .collect(),
        );
    };
    let source = &doc.graph.files[0];
    let mut spans = syntax_ranges::delimiters(source);
    spans.extend(syntax_ranges::legacy_blocks(source));
    spans.extend(source.tokens.iter().map(|token| token.span));
    if let Some(tree) = syntax_nodes::tree(source) {
        syntax_nodes::walk(&tree, &mut |node| {
            if let Some(span) = syntax_ranges::node_span(&source.tokens, node) {
                spans.push(span);
            }
        });
    }
    spans.extend(doc.indexes[0].iter().flat_map(|s| [s.span, s.signature]));
    spans.push(Span::new(0, source.text.len()));
    spans.sort_by_key(|span| (span.end - span.start, span.start));
    spans.dedup();
    Json::Array(
        positions
            .iter()
            .map(|position| {
                let offset = doc.lines[0].clamped_offset(&source.text, position);
                chain(&source.text, &doc.lines[0], offset, &spans)
            })
            .collect(),
    )
}

fn chain(text: &str, lines: &Lines, offset: usize, spans: &[Span]) -> Json {
    let mut chain: Vec<Span> = Vec::new();
    for &span in spans {
        if span.start <= offset
            && offset <= span.end
            && (offset < span.end || offset == text.len())
            && chain.last().is_none_or(|child| {
                span.start <= child.start && child.end <= span.end && *child != span
            })
        {
            chain.push(span);
        }
    }
    if chain.is_empty() {
        chain.push(Span::new(offset, offset));
    }
    let mut parent: Option<Json> = None;
    for span in chain.into_iter().rev() {
        let range = lines.range(text, span);
        if parent.as_ref().and_then(|node| node.get("range")) == Some(&range) {
            continue;
        }
        parent = Some(match parent {
            Some(parent) => object([("range", range), ("parent", parent)]),
            None => object([("range", range)]),
        });
    }
    parent.unwrap_or_else(|| object([("range", crate::utf16::point())]))
}
