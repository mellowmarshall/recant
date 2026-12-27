#![doc = "Edition 2028 spatial model for regions, channels, and channel operations."]

use crate::analysis::Analysis;
use crate::imports::Source;
use recant_ast::span::Span;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::{Kind, Token};

pub(crate) const ARCHITECTURES: &[(&str, &str)] = &[
    ("pisa", "PISA-T default reversible architecture."),
    ("2lal", "Two-level adiabatic logic architecture."),
    (
        "s2lal",
        "Split-level two-level adiabatic logic architecture.",
    ),
    ("rtwo", "Resonant traveling wave oscillator architecture."),
    ("optical", "Photonic optical reversible architecture."),
    ("native", "Native host execution architecture."),
];

pub(crate) const LINKS: &[(&str, &str)] = &[
    ("wire", "Direct on-chip wire link (default)."),
    ("hybrid_bond", "3D hybrid-bonded vertical interconnect."),
    ("serdes", "High-speed serializer/deserializer link."),
    ("wdm", "Wavelength-division multiplexed optical link."),
];

pub(crate) fn arch_detail(name: &str) -> Option<&'static str> {
    ARCHITECTURES
        .iter()
        .find(|&&(arch, _)| arch == name)
        .map(|&(_, detail)| detail)
}

pub(crate) fn link_detail(name: &str) -> Option<&'static str> {
    LINKS
        .iter()
        .find(|&&(link, _)| link == name)
        .map(|&(_, detail)| detail)
}

#[derive(Clone, Debug)]
pub(crate) struct RegionStateInfo {
    pub(crate) name: String,
    pub(crate) span: Span,
    pub(crate) selection: Span,
    pub(crate) ty: String,
    pub(crate) secret: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct RegionProcInfo {
    pub(crate) name: String,
    pub(crate) span: Span,
    pub(crate) selection: Span,
}

#[derive(Clone, Debug)]
pub(crate) struct RegionInfo {
    pub(crate) name: String,
    pub(crate) span: Span,
    pub(crate) selection: Span,
    pub(crate) signature: Span,
    pub(crate) arch: Option<String>,
    pub(crate) arch_span: Option<Span>,
    pub(crate) at_span: Option<Span>,
    pub(crate) state: Vec<RegionStateInfo>,
    pub(crate) procedures: Vec<RegionProcInfo>,
}

impl RegionInfo {
    pub(crate) fn effective_arch(&self) -> &str {
        self.arch.as_deref().unwrap_or("pisa")
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ChannelInfo {
    pub(crate) name: String,
    pub(crate) span: Span,
    pub(crate) selection: Span,
    pub(crate) elem_type: Option<String>,
    pub(crate) capacity_expr: Option<String>,
    pub(crate) capacity: Option<u32>,
    pub(crate) from: Option<String>,
    pub(crate) from_span: Option<Span>,
    pub(crate) to: Option<String>,
    pub(crate) to_span: Option<Span>,
    pub(crate) link: Option<String>,
    pub(crate) link_span: Option<Span>,
}

impl ChannelInfo {
    pub(crate) fn effective_link(&self) -> &str {
        self.link.as_deref().unwrap_or("wire")
    }

    pub(crate) fn route(&self) -> String {
        let from = self.from.as_deref().unwrap_or("?");
        let to = self.to.as_deref().unwrap_or("?");
        let elem = self.elem_type.as_deref().unwrap_or("?");
        let cap = self.capacity.map_or_else(|| "?".into(), |n| n.to_string());
        format!(
            "{from} -> {to} · Stream<{elem}, {cap}> · {}",
            self.effective_link()
        )
    }

    pub(crate) fn detail(&self) -> String {
        let elem = self.elem_type.as_deref().unwrap_or("?");
        let cap = self.capacity_expr.as_deref().unwrap_or("?");
        let from = self.from.as_deref().unwrap_or("?");
        let to = self.to.as_deref().unwrap_or("?");
        format!(
            "Stream<{elem}, {cap}> from {from} to {to} via {}",
            self.effective_link()
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChannelOpKind {
    Send,
    Recv,
    Unsend,
    Unrecv,
    Commit,
}

impl ChannelOpKind {
    pub(crate) fn keyword(self) -> &'static str {
        match self {
            Self::Send => "send",
            Self::Recv => "recv",
            Self::Unsend => "unsend",
            Self::Unrecv => "unrecv",
            Self::Commit => "commit",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ChannelOpInfo {
    pub(crate) kind: ChannelOpKind,
    pub(crate) op_span: Span,
    pub(crate) stmt_span: Span,
    pub(crate) channel: Option<String>,
    pub(crate) channel_span: Option<Span>,
    pub(crate) place: Option<String>,
    pub(crate) enclosing_region: Option<String>,
    pub(crate) enclosing_proc: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct SpatialModel {
    pub(crate) spatial: bool,
    pub(crate) regions: Vec<RegionInfo>,
    pub(crate) channels: Vec<ChannelInfo>,
    pub(crate) ops: Vec<ChannelOpInfo>,
}

impl Analysis {
    pub(crate) fn resolve_capacities(&mut self) {
        if !self.diagnostics.is_empty()
            || self.spatial.channels.iter().all(|ch| ch.capacity.is_some())
        {
            return;
        }
        let evaluated: std::collections::BTreeMap<_, _> =
            recant_syntax::spatial::parse(&self.graph.files[0].text)
                .map(|graph| {
                    graph
                        .channels
                        .into_iter()
                        .map(|ch| (ch.name, ch.capacity))
                        .collect()
                })
                .unwrap_or_default();
        for index in 0..self.spatial.channels.len() {
            let ch = &self.spatial.channels[index];
            if ch.capacity.is_none() {
                self.spatial.channels[index].capacity =
                    evaluated.get(&ch.name).copied().or_else(|| {
                        let value = self.const_value(0, ch.capacity_expr.as_deref()?)?;
                        value.parse().ok()
                    });
            }
        }
    }
}

impl SpatialModel {
    pub(crate) fn build(source: &Source) -> Self {
        if !recant_syntax::edition::is_spatial(&source.tokens) {
            return Self::default();
        }
        let mut model = Self {
            spatial: true,
            regions: Vec::new(),
            channels: Vec::new(),
            ops: Vec::new(),
        };
        if let Some(tree) = source.exact_tree.as_ref() {
            for node in &tree.kids {
                match node.rule {
                    Rule::RegionDefinition => {
                        if let Some(region) = region_from_cst(source, node) {
                            model.regions.push(region);
                        }
                    }
                    Rule::ChannelDeclaration => {
                        if let Some(channel) = channel_from_cst(source, node) {
                            model.channels.push(channel);
                        }
                    }
                    _ => {}
                }
            }
        }
        crate::spatial_recover::recover_declarations(source, &mut model);
        model.regions.sort_by_key(|region| region.span.start);
        model.channels.sort_by_key(|channel| channel.span.start);
        crate::spatial_recover::collect_ops(source, &mut model);
        model
    }

    pub(crate) fn region(&self, name: &str) -> Option<&RegionInfo> {
        self.regions.iter().find(|region| region.name == name)
    }

    pub(crate) fn channel(&self, name: &str) -> Option<&ChannelInfo> {
        self.channels.iter().find(|channel| channel.name == name)
    }

    pub(crate) fn enclosing_region(&self, offset: usize) -> Option<&RegionInfo> {
        self.regions
            .iter()
            .find(|region| region.span.start <= offset && offset <= region.span.end)
    }

    pub(crate) fn is_region_at(&self, span: Span) -> bool {
        self.regions.iter().any(|r| r.at_span == Some(span))
    }

    pub(crate) fn region_arch_at(&self, span: Span) -> Option<&RegionInfo> {
        self.regions.iter().find(|r| r.arch_span == Some(span))
    }

    pub(crate) fn channel_link_at(&self, span: Span) -> Option<&ChannelInfo> {
        self.channels.iter().find(|c| c.link_span == Some(span))
    }

    pub(crate) fn is_channel_endpoint(&self, span: Span) -> bool {
        self.channels
            .iter()
            .any(|c| c.from_span == Some(span) || c.to_span == Some(span))
    }

    pub(crate) fn is_channel_op_target(&self, span: Span) -> bool {
        self.ops.iter().any(|op| op.channel_span == Some(span))
    }

    pub(crate) fn op_keyword_at(&self, span: Span) -> Option<&ChannelOpInfo> {
        self.ops.iter().find(|op| op.op_span == span)
    }
}

pub(crate) fn document_edition(tokens: &[Token]) -> String {
    match tokens {
        [first, literal, ..]
            if first.matches_terminal(recant_syntax::grammar::KW_EDITION)
                && literal.kind == Kind::String =>
        {
            literal
                .text
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
                .unwrap_or(recant_syntax::edition::DEFAULT_EDITION)
                .to_owned()
        }
        _ => recant_syntax::edition::DEFAULT_EDITION.to_owned(),
    }
}

pub(crate) fn parse_u32_literal(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (radix, digits) = if let Some(rest) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        (16, rest)
    } else if let Some(rest) = trimmed
        .strip_prefix("0b")
        .or_else(|| trimmed.strip_prefix("0B"))
    {
        (2, rest)
    } else {
        (10, trimmed)
    };
    let clean: String = digits.chars().filter(|&ch| ch != '_').collect();
    if clean.is_empty() {
        return None;
    }
    u32::from_str_radix(&clean, radix).ok()
}

pub(crate) fn node_span(tokens: &[Token], node: &Cst) -> Option<Span> {
    if node.start >= node.end {
        return None;
    }
    Some(
        tokens
            .get(node.start)?
            .span
            .to(tokens.get(node.end - 1)?.span),
    )
}

fn region_from_cst(source: &Source, node: &Cst) -> Option<RegionInfo> {
    let tokens = &source.tokens;
    let name_node = node.kids.iter().find(|k| k.rule == Rule::Identifier)?;
    let name_tok = tokens.get(name_node.start)?;
    if name_tok.kind != Kind::Identifier {
        return None;
    }
    let mut end = node.end;
    while end > node.start && tokens[end - 1].text == ";" {
        end -= 1;
    }
    let span = tokens.get(node.start)?.span.to(tokens.get(end - 1)?.span);
    let arch_node = node.kids.iter().find(|k| k.rule == Rule::Architecture);
    let (arch, arch_span, at_span, sig_end) = if let Some(a) = arch_node {
        let a_span = node_span(tokens, a)?;
        let at_tok = tokens
            .get(a.start.checked_sub(1)?)
            .filter(|t| t.text == "at")
            .map(|t| t.span);
        (
            Some(tokens[a.start].text.clone()),
            Some(a_span),
            at_tok,
            a_span.end,
        )
    } else {
        (None, None, None, name_tok.span.end)
    };
    let signature = Span::new(tokens[node.start].span.start, sig_end);
    let mut state = Vec::new();
    let mut procedures = Vec::new();
    for child in &node.kids {
        match child.rule {
            Rule::Declaration => {
                if let Some(decl) = child.kids.first()
                    && let Some(info) = state_from_cst(source, decl)
                {
                    state.push(info);
                }
            }
            Rule::Procedure => {
                if let Some(id) = child.kids.iter().find(|k| k.rule == Rule::Identifier)
                    && let (Some(tok), Some(proc_span)) =
                        (tokens.get(id.start), node_span(tokens, child))
                {
                    procedures.push(RegionProcInfo {
                        name: tok.text.clone(),
                        span: proc_span,
                        selection: tok.span,
                    });
                }
            }
            _ => {}
        }
    }
    Some(RegionInfo {
        name: name_tok.text.clone(),
        span,
        selection: name_tok.span,
        signature,
        arch,
        arch_span,
        at_span,
        state,
        procedures,
    })
}

fn state_from_cst(source: &Source, decl: &Cst) -> Option<RegionStateInfo> {
    let tokens = &source.tokens;
    let mut ids = decl.kids.iter().filter(|k| k.rule == Rule::Identifier);
    let first = ids.next()?;
    let id = if matches!(decl.rule, Rule::StructDeclaration | Rule::EnumDeclaration) {
        ids.next()?
    } else {
        first
    };
    let tok = tokens.get(id.start)?;
    let span = node_span(tokens, decl)?;
    let secret = decl.kids.iter().any(|k| k.rule == Rule::SecretQualifier);
    let raw = source.text.get(span.start..span.end).unwrap_or("").trim();
    let ty = if let Some((_, rhs)) = raw.split_once(':') {
        rhs.trim().trim_end_matches(';').trim().to_owned()
    } else if let Some(scalar) = decl.kids.iter().find(|k| k.rule == Rule::ScalarType) {
        tokens[scalar.start].text.clone()
    } else {
        raw.trim_end_matches(';').trim().to_owned()
    };
    Some(RegionStateInfo {
        name: tok.text.clone(),
        span,
        selection: tok.span,
        ty,
        secret,
    })
}

fn channel_from_cst(source: &Source, node: &Cst) -> Option<ChannelInfo> {
    let tokens = &source.tokens;
    let ids: Vec<&Cst> = node
        .kids
        .iter()
        .filter(|k| k.rule == Rule::Identifier)
        .collect();
    let name_tok = tokens.get(ids.first()?.start)?;
    let mut end = node.end;
    while end > node.start && tokens[end - 1].text == ";" {
        end -= 1;
    }
    let span = tokens.get(node.start)?.span.to(tokens.get(end - 1)?.span);
    let elem_type = node
        .kids
        .iter()
        .find(|k| k.rule == Rule::ScalarType)
        .and_then(|n| tokens.get(n.start))
        .map(|t| t.text.clone());
    let cap_node = node.kids.iter().find(|k| k.rule == Rule::ConstWord);
    let capacity_expr = cap_node
        .and_then(|n| node_span(tokens, n))
        .and_then(|s| source.text.get(s.start..s.end))
        .map(|s| s.trim().to_owned());
    let capacity = capacity_expr.as_deref().and_then(parse_u32_literal);
    let from_tok = ids.get(1).and_then(|n| tokens.get(n.start));
    let to_tok = ids.get(2).and_then(|n| tokens.get(n.start));
    let link_tok = ids.get(3).and_then(|n| tokens.get(n.start));
    Some(ChannelInfo {
        name: name_tok.text.clone(),
        span,
        selection: name_tok.span,
        elem_type,
        capacity_expr,
        capacity,
        from: from_tok.map(|t| t.text.clone()),
        from_span: from_tok.map(|t| t.span),
        to: to_tok.map(|t| t.text.clone()),
        to_span: to_tok.map(|t| t.span),
        link: link_tok.map(|t| t.text.clone()),
        link_span: link_tok.map(|t| t.span),
    })
}
