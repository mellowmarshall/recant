#![doc = "Fault-tolerant token recovery for incomplete Edition 2028 regions, channels, and channel operations."]

use crate::imports::Source;
use crate::spatial_model::{
    ChannelInfo, ChannelOpInfo, ChannelOpKind, RegionInfo, RegionProcInfo, RegionStateInfo,
    SpatialModel, node_span, parse_u32_literal,
};
use recant_ast::span::Span;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::{Kind, Token};

pub(crate) fn recover_declarations(source: &Source, model: &mut SpatialModel) {
    let tokens = &source.tokens;
    let mut depth = 0usize;
    let mut i = 0usize;
    while i < tokens.len() {
        let tok = &tokens[i];
        if depth == 0 && tok.matches_terminal("region") {
            let start_byte = tok.span.start;
            let already = model.regions.iter().any(|r| r.span.start == start_byte);
            if !already && let Some((region, next)) = recover_region(source, i) {
                model.regions.push(region);
                i = next;
                continue;
            }
        } else if depth == 0 && tok.matches_terminal("channel") {
            let start_byte = tok.span.start;
            let already = model.channels.iter().any(|c| c.span.start == start_byte);
            if !already && let Some((channel, next)) = recover_channel(source, i) {
                model.channels.push(channel);
                i = next;
                continue;
            }
        }
        match tok.text.as_str() {
            "{" => depth += 1,
            "}" => depth = depth.saturating_sub(1),
            _ => {}
        }
        i += 1;
    }
}

fn recover_region(source: &Source, start: usize) -> Option<(RegionInfo, usize)> {
    let tokens = &source.tokens;
    let name_tok = tokens
        .get(start + 1)
        .filter(|t| t.kind == Kind::Identifier)?;
    let mut cursor = start + 2;
    let mut at_span = None;
    let mut arch = None;
    let mut arch_span = None;
    if tokens.get(cursor).is_some_and(|t| t.text == "at") {
        at_span = Some(tokens[cursor].span);
        cursor += 1;
        if let Some(a_tok) = tokens
            .get(cursor)
            .filter(|t| t.text != "{" && !is_top_item(t))
        {
            arch = Some(a_tok.text.clone());
            arch_span = Some(a_tok.span);
            cursor += 1;
        }
    }
    let sig_end = arch_span.map_or(name_tok.span.end, |s| s.end);
    let signature = Span::new(tokens[start].span.start, sig_end);
    let mut state = Vec::new();
    let mut procedures = Vec::new();
    let end_idx = if tokens.get(cursor).is_some_and(|t| t.text == "{") {
        let end = region_block_end(tokens, cursor);
        scan_region_body(source, cursor + 1, end, &mut state, &mut procedures);
        end
    } else {
        cursor
    };
    let end_byte = tokens
        .get(end_idx.saturating_sub(1))
        .map_or(source.text.len(), |t| t.span.end);
    let span = Span::new(tokens[start].span.start, end_byte.max(sig_end));
    Some((
        RegionInfo {
            name: name_tok.text.clone(),
            span,
            selection: name_tok.span,
            signature,
            arch,
            arch_span,
            at_span,
            state,
            procedures,
        },
        end_idx,
    ))
}

fn scan_region_body(
    source: &Source,
    start: usize,
    end: usize,
    state: &mut Vec<RegionStateInfo>,
    procedures: &mut Vec<RegionProcInfo>,
) {
    let tokens = &source.tokens;
    let mut i = start;
    let limit = end.min(tokens.len());
    while i < limit {
        let tok = &tokens[i];
        if tok.text == "}" {
            break;
        }
        if tok.text == ";" {
            i += 1;
            continue;
        }
        if tok.matches_terminal("fn")
            || (tok.matches_terminal("pub")
                && tokens.get(i + 1).is_some_and(|t| t.matches_terminal("fn")))
        {
            let fn_idx = if tok.matches_terminal("fn") { i } else { i + 1 };
            let proc_start = tok.span.start;
            let name_tok = tokens
                .get(fn_idx + 1)
                .filter(|t| t.kind == Kind::Identifier);
            let mut cursor = fn_idx + 2;
            while cursor < limit
                && tokens[cursor].text != "{"
                && (!is_top_item(&tokens[cursor])
                    || matches!(tokens[cursor].text.as_str(), "struct" | "enum"))
            {
                cursor += 1;
            }
            let next = if cursor < limit && tokens[cursor].text == "{" {
                block_end(&tokens[..limit], cursor, |_| false)
            } else {
                cursor
            };
            if let Some(name_tok) = name_tok {
                let end_byte = tokens
                    .get(next.saturating_sub(1))
                    .map_or(name_tok.span.end, |t| t.span.end);
                procedures.push(RegionProcInfo {
                    name: name_tok.text.clone(),
                    span: Span::new(proc_start, end_byte),
                    selection: name_tok.span,
                });
            }
            i = next.max(i + 1);
            continue;
        }
        let secret = tok.matches_terminal("secret");
        let id_idx = if secret { i + 1 } else { i };
        if let Some(id_tok) = tokens
            .get(id_idx)
            .filter(|t| t.kind == Kind::Identifier && id_idx + 1 < limit)
            && tokens[id_idx + 1].text == ":"
        {
            let mut cursor = id_idx + 2;
            let mut brackets = 0usize;
            while cursor < limit {
                let t = &tokens[cursor];
                if brackets == 0
                    && (t.text == ";"
                        || t.text == "}"
                        || (cursor > id_idx + 2 && line_break(source, &tokens[cursor - 1], t)))
                {
                    break;
                }
                match t.text.as_str() {
                    "[" | "(" | "<" => brackets += 1,
                    "]" | ")" | ">" => brackets = brackets.saturating_sub(1),
                    _ => {}
                }
                cursor += 1;
            }
            let end_byte = tokens
                .get(cursor.saturating_sub(1))
                .map_or(id_tok.span.end, |t| t.span.end);
            let ty_start = tokens
                .get(id_idx + 2)
                .map_or(id_tok.span.end, |t| t.span.start);
            let ty = source
                .text
                .get(ty_start..end_byte)
                .unwrap_or("")
                .trim()
                .to_owned();
            state.push(RegionStateInfo {
                name: id_tok.text.clone(),
                span: Span::new(tok.span.start, end_byte),
                selection: id_tok.span,
                ty,
                secret,
            });
            i = cursor.max(i + 1);
            continue;
        }
        i += 1;
    }
}

fn recover_channel(source: &Source, start: usize) -> Option<(ChannelInfo, usize)> {
    let tokens = &source.tokens;
    let name_tok = tokens
        .get(start + 1)
        .filter(|t| t.kind == Kind::Identifier)?;
    let mut cursor = start + 2;
    let mut elem_type = None;
    let mut capacity_expr = None;
    let mut from = None;
    let mut from_span = None;
    let mut to = None;
    let mut to_span = None;
    let mut link = None;
    let mut link_span = None;
    let mut angles = 0usize;
    while cursor < tokens.len() {
        let tok = &tokens[cursor];
        if angles == 0
            && (tok.text == ";"
                || tok.text == "{"
                || tok.text == "}"
                || (cursor > start + 1
                    && is_top_item(tok)
                    && line_break(source, &tokens[cursor - 1], tok)))
        {
            break;
        }
        match tok.text.as_str() {
            "<" => {
                angles += 1;
                if angles == 1
                    && let Some(ty) = tokens.get(cursor + 1)
                    && crate::symbols::scalar(&ty.text)
                {
                    elem_type = Some(ty.text.clone());
                }
            }
            "," if angles == 1 => {
                let cap_start = cursor + 1;
                let mut cap_end = cap_start;
                while cap_end < tokens.len()
                    && tokens[cap_end].text != ">"
                    && tokens[cap_end].text != ";"
                    && !line_break(source, &tokens[cap_end - 1], &tokens[cap_end])
                {
                    cap_end += 1;
                }
                if cap_end > cap_start {
                    let s = tokens[cap_start].span.to(tokens[cap_end - 1].span);
                    if let Some(raw) = source.text.get(s.start..s.end) {
                        capacity_expr = Some(raw.trim().to_owned());
                    }
                }
            }
            ">" => angles = angles.saturating_sub(1),
            "from" if angles == 0 => {
                if let Some(id) = tokens
                    .get(cursor + 1)
                    .filter(|t| t.kind == Kind::Identifier)
                {
                    from = Some(id.text.clone());
                    from_span = Some(id.span);
                }
            }
            "to" if angles == 0 => {
                if let Some(id) = tokens
                    .get(cursor + 1)
                    .filter(|t| t.kind == Kind::Identifier)
                {
                    to = Some(id.text.clone());
                    to_span = Some(id.span);
                }
            }
            "via" if angles == 0 => {
                if let Some(id) = tokens
                    .get(cursor + 1)
                    .filter(|t| t.kind == Kind::Identifier)
                {
                    link = Some(id.text.clone());
                    link_span = Some(id.span);
                }
            }
            _ => {}
        }
        cursor += 1;
    }
    let last_idx = cursor.saturating_sub(1).max(start + 1);
    let span = Span::new(tokens[start].span.start, tokens[last_idx].span.end);
    let capacity = capacity_expr.as_deref().and_then(parse_u32_literal);
    Some((
        ChannelInfo {
            name: name_tok.text.clone(),
            span,
            selection: name_tok.span,
            elem_type,
            capacity_expr,
            capacity,
            from,
            from_span,
            to,
            to_span,
            link,
            link_span,
        },
        cursor,
    ))
}

fn operation(source: &Source, i: usize) -> Option<(ChannelOpKind, Option<&Token>)> {
    let tokens = &source.tokens;
    let tok = tokens.get(i)?;
    let kind = match (tok.kind, tok.text.as_str()) {
        (Kind::Terminal, "send") => ChannelOpKind::Send,
        (Kind::Terminal, "recv") => ChannelOpKind::Recv,
        (Kind::Terminal, "commit") => ChannelOpKind::Commit,
        (Kind::Identifier, "unsend") => ChannelOpKind::Unsend,
        (Kind::Identifier, "unrecv") => ChannelOpKind::Unrecv,
        _ => return None,
    };
    let next = tokens.get(i + 2);
    let channel = tokens.get(i + 1).filter(|t| {
        if t.kind != Kind::Identifier {
            return false;
        }
        if kind == ChannelOpKind::Commit {
            return next
                .is_none_or(|n| matches!(n.text.as_str(), ";" | "}") || line_break(source, t, n));
        }
        if line_break(source, tok, t) {
            return next.is_some_and(|n| n.text == ",");
        }
        next.is_none_or(|n| {
            !matches!(
                n.text.as_str(),
                "+=" | "-=" | "^=" | "=" | "<=>" | "." | "[" | "(" | "::" | ":"
            ) || line_break(source, t, n)
        })
    });
    if matches!(kind, ChannelOpKind::Unsend | ChannelOpKind::Unrecv)
        && (channel.is_none() || next.is_some_and(|n| !matches!(n.text.as_str(), "," | ";" | "}")))
    {
        return None;
    }
    Some((kind, channel))
}

pub(crate) fn collect_ops(source: &Source, model: &mut SpatialModel) {
    let tokens = &source.tokens;
    let proc_spans = collect_proc_spans(source, model);
    for (i, tok) in tokens.iter().enumerate() {
        let Some((kind, chan_tok)) = operation(source, i) else {
            continue;
        };
        let mut end_span = chan_tok.map_or(tok.span, |t| t.span);
        let mut place = None;
        if kind != ChannelOpKind::Commit
            && chan_tok.is_some()
            && tokens.get(i + 2).is_some_and(|t| t.text == ",")
            && let Some(place_start) = tokens.get(i + 3)
            && !line_break(source, &tokens[i + 2], place_start)
        {
            let mut cursor = i + 3;
            let mut brackets = 0usize;
            while cursor < tokens.len() {
                let t = &tokens[cursor];
                if brackets == 0
                    && (t.text == ";"
                        || t.text == "}"
                        || operation(source, cursor).is_some()
                        || (cursor > i + 3 && line_break(source, &tokens[cursor - 1], t)))
                {
                    break;
                }
                match t.text.as_str() {
                    "[" | "(" => brackets += 1,
                    "]" | ")" => brackets = brackets.saturating_sub(1),
                    _ => {}
                }
                cursor += 1;
            }
            if cursor > i + 3 {
                end_span = tokens[cursor - 1].span;
                let p_span = place_start.span.to(end_span);
                place = source
                    .text
                    .get(p_span.start..p_span.end)
                    .map(|s| s.trim().to_owned());
            }
        }
        let stmt_span = tok.span.to(end_span);
        let enclosing_region = model
            .enclosing_region(tok.span.start)
            .map(|r| r.name.clone());
        let enclosing_proc = proc_spans
            .iter()
            .filter(|(_, span)| span.start <= tok.span.start && tok.span.end <= span.end)
            .min_by_key(|(_, span)| span.end - span.start)
            .map(|(name, _)| name.clone());
        model.ops.push(ChannelOpInfo {
            kind,
            op_span: tok.span,
            stmt_span,
            channel: chan_tok.map(|t| t.text.clone()),
            channel_span: chan_tok.map(|t| t.span),
            place,
            enclosing_region,
            enclosing_proc,
        });
    }
}

fn collect_proc_spans(source: &Source, model: &SpatialModel) -> Vec<(String, Span)> {
    let mut spans = Vec::new();
    for region in &model.regions {
        for proc in &region.procedures {
            spans.push((proc.name.clone(), proc.span));
        }
    }
    if let Some(tree) = source.exact_tree.as_ref() {
        crate::syntax_nodes::walk(tree, &mut |node| {
            if matches!(
                node.rule,
                Rule::Procedure | Rule::LawDefinition | Rule::ProofDefinition
            ) && let Some(id) = node.kids.iter().find(|k| k.rule == Rule::Identifier)
                && let (Some(tok), Some(span)) =
                    (source.tokens.get(id.start), node_span(&source.tokens, node))
                && !spans.iter().any(|(_, s)| *s == span)
            {
                spans.push((tok.text.clone(), span));
            }
        });
    }
    spans
}

fn region_block_end(tokens: &[Token], open: usize) -> usize {
    block_end(tokens, open, |token| {
        token.matches_terminal("region") || token.matches_terminal("channel")
    })
}

fn block_end(tokens: &[Token], open: usize, stop: impl Fn(&Token) -> bool) -> usize {
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        if index > open && stop(token) {
            return index;
        }
        match token.text.as_str() {
            "{" => depth += 1,
            "}" => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return index + 1;
                }
            }
            _ => {}
        }
    }
    tokens.len()
}

fn is_top_item(tok: &Token) -> bool {
    matches!(
        tok.text.as_str(),
        "region"
            | "channel"
            | "fn"
            | "pub"
            | "struct"
            | "enum"
            | "trait"
            | "impl"
            | "law"
            | "proof"
    )
}

fn line_break(source: &Source, a: &Token, b: &Token) -> bool {
    source
        .text
        .get(a.span.end..b.span.start)
        .is_some_and(|gap| gap.contains(['\r', '\n']))
}
