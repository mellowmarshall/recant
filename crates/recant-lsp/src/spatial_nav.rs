use crate::analysis::{Analysis, Resolved};
use crate::symbols::{self, Class, Symbol};
use recant_ast::span::Span;
use recant_syntax::lexer::{Kind, Token};

fn qualifier(doc: &Analysis, index: usize, region: &Symbol) -> bool {
    let tokens = &doc.graph.files[0].tokens;
    let Some([_, separator, member, rest @ ..]) = tokens.get(index..) else {
        return false;
    };
    separator.text == "::"
        && member.kind == Kind::Identifier
        && (rest
            .first()
            .is_some_and(|next| matches!(next.text.as_str(), "(" | "<"))
            || matches!(rest, [sep, open, ..] if sep.text == "::" && open.text == "<")
            || crate::spatial_symbols::region_member(doc, 0, region, &member.text).is_some())
}

pub(crate) fn target(doc: &Analysis, offset: usize) -> Option<(&Token, Resolved<'_>)> {
    let tokens = &doc.graph.files[0].tokens;
    let index = symbols::token_at(tokens, offset)?;
    let token = &tokens[index];
    let hit = doc.resolve(0, index)?;
    if hit.file == 0 && token.span != hit.symbol.selection {
        let valid = match hit.symbol.class {
            Class::Region => {
                doc.spatial.is_channel_endpoint(token.span) || qualifier(doc, index, hit.symbol)
            }
            Class::Channel => doc.spatial.is_channel_op_target(token.span),
            _ => true,
        };
        if !valid {
            return None;
        }
    }
    Some((token, hit))
}

pub(crate) fn spans(doc: &Analysis, hit: &Resolved<'_>, declaration: bool) -> Option<Vec<Span>> {
    if !doc.spatial.spatial || hit.file != 0 {
        return None;
    }
    let name = hit.symbol.name.as_str();
    let mut sites = Vec::new();
    match hit.symbol.class {
        Class::Region => {
            for ch in &doc.spatial.channels {
                if ch.from.as_deref() == Some(name) {
                    sites.extend(ch.from_span);
                }
                if ch.to.as_deref() == Some(name) {
                    sites.extend(ch.to_span);
                }
            }
            let tokens = &doc.graph.files[0].tokens;
            for (index, token) in tokens.iter().enumerate() {
                if token.text == name
                    && qualifier(doc, index, hit.symbol)
                    && doc
                        .resolve(0, index)
                        .is_some_and(|other| std::ptr::eq(other.symbol, hit.symbol))
                {
                    sites.push(token.span);
                }
            }
        }
        Class::Channel => {
            sites.extend(
                doc.spatial
                    .ops
                    .iter()
                    .filter(|op| op.channel.as_deref() == Some(name))
                    .filter_map(|op| op.channel_span),
            );
        }
        _ => return None,
    }
    if declaration {
        sites.push(hit.symbol.selection);
    }
    sites.sort_unstable();
    sites.dedup();
    Some(sites)
}
