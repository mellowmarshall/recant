#![doc = "Custom JSON-RPC `recant/spatialTopology` request returning Edition 2028 region/channel topology and Law L13 summary."]

use crate::analysis::Analysis;
use crate::handlers::Fault;
use crate::json::{Json, number, object, string};
use crate::multiarch_rpc::{DOC_NOT_OPEN, extract_uri};
use crate::spatial_model::{ChannelInfo, RegionInfo, document_edition};
use recant_syntax::laws::laws_of;
use std::collections::BTreeMap;

pub(crate) const SPATIAL_TOPOLOGY: &str = "recant/spatialTopology";
pub(crate) const SPATIAL_TOPOLOGY_SCHEMA: &str = "recant.lsp.spatial_topology.v1";

pub(crate) fn spatial_topology(
    analyses: &BTreeMap<String, Analysis>,
    params: &Json,
) -> Result<Json, Fault> {
    let uri = extract_uri(params)?;
    let doc = analyses.get(uri).ok_or(DOC_NOT_OPEN)?;
    let source = &doc.graph.files[0];
    let lines = &doc.lines[0];
    let edition = document_edition(&source.tokens);
    let evaluated_caps = hydrate_capacities(doc);

    let regions: Vec<Json> = doc
        .spatial
        .regions
        .iter()
        .map(|region| encode_region(region, &source.text, lines))
        .collect();

    let channels: Vec<Json> = doc
        .spatial
        .channels
        .iter()
        .map(|ch| {
            let cap = ch
                .capacity
                .or_else(|| evaluated_caps.get(&ch.name).copied())
                .or_else(|| {
                    ch.capacity_expr
                        .as_deref()
                        .and_then(|expr| doc.const_value(0, expr))
                        .and_then(|val| val.parse::<u32>().ok())
                });
            encode_channel(ch, cap, &source.text, lines)
        })
        .collect();

    let endpoints: Vec<Json> = doc
        .spatial
        .channels
        .iter()
        .map(|ch| {
            let cap = ch
                .capacity
                .or_else(|| evaluated_caps.get(&ch.name).copied())
                .or_else(|| {
                    ch.capacity_expr
                        .as_deref()
                        .and_then(|expr| doc.const_value(0, expr))
                        .and_then(|val| val.parse::<u32>().ok())
                });
            let sites: Vec<Json> = doc
                .spatial
                .ops
                .iter()
                .filter(|op| op.channel.as_deref() == Some(ch.name.as_str()))
                .map(|op| {
                    object([
                        ("operation", string(op.kind.keyword())),
                        ("region", opt_str(op.enclosing_region.as_deref())),
                        ("procedure", opt_str(op.enclosing_proc.as_deref())),
                        ("place", opt_str(op.place.as_deref())),
                        ("range", lines.range(&source.text, op.stmt_span)),
                    ])
                })
                .collect();
            object([
                ("channel", string(&ch.name)),
                ("from", opt_str(ch.from.as_deref())),
                ("to", opt_str(ch.to.as_deref())),
                ("link", string(ch.effective_link())),
                ("elem_type", opt_str(ch.elem_type.as_deref())),
                ("capacity", opt_u32(cap)),
                ("sites", Json::Array(sites)),
            ])
        })
        .collect();

    let mut codes = Vec::new();
    let mut l13_codes = Vec::new();
    let mut diagnostics = Vec::new();
    for report in &doc.diagnostics {
        let code_id = report
            .code
            .map_or_else(|| "recant-mir-wf".to_owned(), |c| c.id());
        let is_l13 = report.code.is_some_and(|c| laws_of(c).contains(&"L13"));
        if is_l13 {
            l13_codes.push(string(&code_id));
        }
        codes.push(string(&code_id));
        diagnostics.push(object([
            ("code", string(code_id)),
            ("law_l13", Json::Bool(is_l13)),
            ("message", string(&report.message)),
            ("range", lines.range(&source.text, report.span)),
        ]));
    }

    let law_l13 = object([
        ("valid", Json::Bool(doc.diagnostics.is_empty())),
        ("diagnostic_count", number(doc.diagnostics.len())),
        ("l13_diagnostic_count", number(l13_codes.len())),
        ("codes", Json::Array(codes)),
        ("l13_codes", Json::Array(l13_codes)),
        ("diagnostics", Json::Array(diagnostics)),
    ]);

    Ok(object([
        ("schema", string(SPATIAL_TOPOLOGY_SCHEMA)),
        ("uri", string(uri)),
        ("edition", string(edition)),
        ("spatial", Json::Bool(doc.spatial.spatial)),
        ("regions", Json::Array(regions)),
        ("channels", Json::Array(channels)),
        ("endpoints", Json::Array(endpoints)),
        ("law_l13", law_l13),
    ]))
}

fn hydrate_capacities(doc: &Analysis) -> BTreeMap<String, u32> {
    let needs_eval = doc.spatial.spatial
        && doc.diagnostics.is_empty()
        && doc.spatial.channels.iter().any(|ch| ch.capacity.is_none());
    if !needs_eval {
        return BTreeMap::new();
    }
    let text = &doc.graph.files[0].text;
    let Ok(graph) = recant_syntax::spatial::parse(text) else {
        return BTreeMap::new();
    };
    graph
        .channels
        .into_iter()
        .map(|ch| (ch.name, ch.capacity))
        .collect()
}

fn encode_region(region: &RegionInfo, text: &str, lines: &crate::utf16::Lines) -> Json {
    let state: Vec<Json> = region
        .state
        .iter()
        .map(|item| {
            object([
                ("name", string(&item.name)),
                ("type", string(&item.ty)),
                ("secret", Json::Bool(item.secret)),
                ("range", lines.range(text, item.span)),
                ("selectionRange", lines.range(text, item.selection)),
            ])
        })
        .collect();
    let procedures: Vec<Json> = region
        .procedures
        .iter()
        .map(|proc| string(&proc.name))
        .collect();
    object([
        ("name", string(&region.name)),
        ("arch", string(region.effective_arch())),
        ("arch_explicit", Json::Bool(region.arch.is_some())),
        ("state", Json::Array(state)),
        ("procedures", Json::Array(procedures)),
        ("range", lines.range(text, region.span)),
        ("selectionRange", lines.range(text, region.selection)),
    ])
}

fn encode_channel(
    ch: &ChannelInfo,
    capacity: Option<u32>,
    text: &str,
    lines: &crate::utf16::Lines,
) -> Json {
    object([
        ("name", string(&ch.name)),
        ("elem_type", opt_str(ch.elem_type.as_deref())),
        ("capacity", opt_u32(capacity)),
        ("capacity_expr", opt_str(ch.capacity_expr.as_deref())),
        ("from", opt_str(ch.from.as_deref())),
        ("to", opt_str(ch.to.as_deref())),
        ("link", string(ch.effective_link())),
        ("link_explicit", Json::Bool(ch.link.is_some())),
        ("range", lines.range(text, ch.span)),
        ("selectionRange", lines.range(text, ch.selection)),
    ])
}

fn opt_str(value: Option<&str>) -> Json {
    value.map_or(Json::Null, string)
}

fn opt_u32(value: Option<u32>) -> Json {
    value.map_or(Json::Null, number)
}
