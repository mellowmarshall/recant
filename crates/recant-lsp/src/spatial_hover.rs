#![doc = "Deterministic Markdown hover documentation for Edition 2028 regions, channels, links, and transfers."]

use crate::analysis::{Analysis, Resolved};
use crate::spatial_model::{
    ChannelInfo, ChannelOpInfo, ChannelOpKind, RegionInfo, arch_detail, link_detail,
};
use crate::symbols::Class;

pub(crate) fn hover_symbol(doc: &Analysis, hit: &Resolved<'_>) -> Option<String> {
    if hit.file != 0 || !doc.spatial.spatial {
        return None;
    }
    match hit.symbol.class {
        Class::Region => {
            let region = doc
                .spatial
                .regions
                .iter()
                .find(|r| r.selection == hit.symbol.selection)
                .or_else(|| doc.spatial.region(&hit.symbol.name))?;
            Some(describe_region(doc, region))
        }
        Class::Channel => {
            let channel = doc
                .spatial
                .channels
                .iter()
                .find(|c| c.selection == hit.symbol.selection)
                .or_else(|| doc.spatial.channel(&hit.symbol.name))?;
            Some(describe_channel(doc, channel))
        }
        _ => None,
    }
}

pub(crate) fn hover_owner_note(doc: &Analysis, hit: &Resolved<'_>) -> Option<String> {
    if hit.file != 0 || !doc.spatial.spatial {
        return None;
    }
    if hit.symbol.class == Class::Procedure {
        let owner = hit.symbol.owner.as_deref()?;
        let region = doc.spatial.region(owner)?;
        return Some(format!(
            "Region procedure in `{}` (architecture: `{}`).",
            region.name,
            region.effective_arch()
        ));
    }
    if matches!(hit.symbol.class, Class::Variable | Class::Array) {
        let scope = hit.symbol.scope?;
        let region = doc.spatial.regions.iter().find(|r| r.span == scope)?;
        return Some(format!(
            "Region state owned by `{}` (architecture: `{}`).",
            region.name,
            region.effective_arch()
        ));
    }
    None
}

pub(crate) fn hover_token(doc: &Analysis, index: usize) -> Option<String> {
    if !doc.spatial.spatial {
        return None;
    }
    let tokens = &doc.graph.files[0].tokens;
    let token = tokens.get(index)?;
    if let Some(op) = doc.spatial.op_keyword_at(token.span) {
        return Some(describe_op(doc, op));
    }
    if matches!(token.text.as_str(), "from" | "to")
        && let Some(endpoint) = tokens.get(index + 1)
    {
        for channel in &doc.spatial.channels {
            if token.text == "from" && channel.from_span == Some(endpoint.span) {
                return Some(format!(
                    "**from**\n\nRegion `{}` is the producer for channel `{}`. It uses `send` to add values.",
                    endpoint.text, channel.name
                ));
            }
            if token.text == "to" && channel.to_span == Some(endpoint.span) {
                return Some(format!(
                    "**to**\n\nRegion `{}` is the consumer for channel `{}`. It uses `recv` or `commit` to consume values.",
                    endpoint.text, channel.name
                ));
            }
        }
    }
    if doc.spatial.is_region_at(token.span) {
        return Some(format!(
            "**at**\n\n{}",
            crate::keyword_docs::keyword_detail("at")
        ));
    }
    if doc.spatial.region_arch_at(token.span).is_some()
        && let Some(detail) = arch_detail(&token.text)
    {
        return Some(format!(
            "**{}** · region architecture\n\n{detail}",
            token.text
        ));
    }
    if doc.spatial.channel_link_at(token.span).is_some()
        && let Some(detail) = link_detail(&token.text)
    {
        return Some(format!(
            "**{}** · channel link fabric\n\n{detail}",
            token.text
        ));
    }
    None
}

fn describe_region(doc: &Analysis, region: &RegionInfo) -> String {
    let text = &doc.graph.files[0].text;
    let sig = text
        .get(region.signature.start..region.signature.end)
        .unwrap_or(&region.name);
    let arch = region.effective_arch();
    let arch_note = match arch_detail(arch) {
        Some(detail) if region.arch.is_none() => format!("`{arch}` (default) — {detail}"),
        Some(detail) => format!("`{arch}` — {detail}"),
        None => format!("`{arch}` (unknown architecture)"),
    };
    let mut lines = vec![
        format!("**region · `{arch}`**"),
        String::new(),
        format!("```recant\n{sig}\n```"),
        String::new(),
        format!("- Architecture: {arch_note}"),
    ];
    let state_list = if region.state.is_empty() {
        "none".to_owned()
    } else {
        region
            .state
            .iter()
            .map(|item| {
                let qualifier = if item.secret && !item.ty.starts_with("secret ") {
                    "secret "
                } else {
                    ""
                };
                format!("`{qualifier}{}: {}`", item.name, item.ty)
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    lines.push(format!("- State: {state_list}"));
    if !region.procedures.is_empty() {
        let procs = region
            .procedures
            .iter()
            .map(|proc| format!("`{}`", proc.name))
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!("- Procedures: {procs}"));
    }
    let outbound: Vec<String> = doc
        .spatial
        .channels
        .iter()
        .filter(|ch| ch.from.as_deref() == Some(region.name.as_str()))
        .map(|ch| {
            format!(
                "`{}` (`Stream<{}, {}>` -> `{}` via `{}`)",
                ch.name,
                ch.elem_type.as_deref().unwrap_or("?"),
                ch.capacity_expr.as_deref().unwrap_or("?"),
                ch.to.as_deref().unwrap_or("?"),
                ch.effective_link()
            )
        })
        .collect();
    let inbound: Vec<String> = doc
        .spatial
        .channels
        .iter()
        .filter(|ch| ch.to.as_deref() == Some(region.name.as_str()))
        .map(|ch| {
            format!(
                "`{}` (`Stream<{}, {}>` <- `{}` via `{}`)",
                ch.name,
                ch.elem_type.as_deref().unwrap_or("?"),
                ch.capacity_expr.as_deref().unwrap_or("?"),
                ch.from.as_deref().unwrap_or("?"),
                ch.effective_link()
            )
        })
        .collect();
    lines.push(format!(
        "- Outbound channels: {}",
        if outbound.is_empty() {
            "none".to_owned()
        } else {
            outbound.join(", ")
        }
    ));
    lines.push(format!(
        "- Inbound channels: {}",
        if inbound.is_empty() {
            "none".to_owned()
        } else {
            inbound.join(", ")
        }
    ));
    lines.join("\n")
}

fn describe_channel(doc: &Analysis, ch: &ChannelInfo) -> String {
    let text = &doc.graph.files[0].text;
    let sig = text.get(ch.span.start..ch.span.end).unwrap_or(&ch.name);
    let elem = ch.elem_type.as_deref().unwrap_or("?");
    let cap_expr = ch.capacity_expr.as_deref().unwrap_or("?");
    let cap_line = match ch.capacity {
        Some(n) if cap_expr != n.to_string() => format!("`{cap_expr}` (= `{n}` elements)"),
        Some(n) => format!("`{n}` elements"),
        None => format!("`{cap_expr}`"),
    };
    let link = ch.effective_link();
    let link_note = match link_detail(link) {
        Some(detail) if ch.link.is_none() => format!("`{link}` (default) — {detail}"),
        Some(detail) => format!("`{link}` — {detail}"),
        None => format!("`{link}` (unknown link)"),
    };
    let from = ch.from.as_deref().unwrap_or("?");
    let to = ch.to.as_deref().unwrap_or("?");
    [
        format!("**channel · `Stream<{elem}, {cap_expr}>`**"),
        String::new(),
        format!("```recant\n{sig}\n```"),
        String::new(),
        format!("- Route: `{from}` -> `{to}`"),
        format!("- Element type: `{elem}`"),
        format!("- Capacity: {cap_line}"),
        format!("- Link fabric: {link_note}"),
    ]
    .join("\n")
}

fn describe_op(doc: &Analysis, op: &ChannelOpInfo) -> String {
    let kw = op.kind.keyword();
    let mut lines = vec![
        format!("**{kw}**"),
        String::new(),
        crate::keyword_docs::keyword_detail(kw).to_owned(),
    ];
    if let Some(ch_name) = op.channel.as_deref()
        && let Some(ch) = doc.spatial.channel(ch_name)
    {
        let from = ch.from.as_deref().unwrap_or("?");
        let to = ch.to.as_deref().unwrap_or("?");
        lines.push(String::new());
        lines.push(format!("- Channel: `{}` (`{}`)", ch.name, ch.detail()));
        let role = match op.kind {
            ChannelOpKind::Send => {
                let place = op.place.as_deref().unwrap_or("place");
                format!("Producer endpoint (`from {from}`): moves `{place}` to channel tail.")
            }
            ChannelOpKind::Recv => {
                let place = op.place.as_deref().unwrap_or("place");
                format!("Consumer endpoint (`to {to}`): moves channel head into zeroed `{place}`.")
            }
            ChannelOpKind::Unsend => format!("Producer endpoint (`from {from}`): inverse send."),
            ChannelOpKind::Unrecv => format!("Consumer endpoint (`to {to}`): inverse receive."),
            ChannelOpKind::Commit => {
                format!(
                    "Consumer horizon endpoint (`to {to}`): consumes channel head at output horizon."
                )
            }
        };
        lines.push(format!("- Endpoint: {role}"));
    }
    let law_note = match op.kind {
        ChannelOpKind::Send => {
            "Law L13 linearity: single-producer ownership; source place must be live, non-secret, and is zeroed on transfer."
        }
        ChannelOpKind::Recv => {
            "Law L13 linearity: single-consumer ownership; destination place must be zeroed and non-secret before receive."
        }
        ChannelOpKind::Unsend | ChannelOpKind::Unrecv => {
            "Use `recant` on the procedure to reverse a transfer."
        }
        ChannelOpKind::Commit => {
            "Law L13 horizon: consumes the channel head at an explicit output horizon; enclosing procedure requires `needs(Horizon)`."
        }
    };
    lines.push(String::new());
    lines.push(law_note.to_owned());
    lines.join("\n")
}
