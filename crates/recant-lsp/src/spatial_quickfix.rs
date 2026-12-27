#![doc = "Actionable Law L13 quick-fixes for Edition 2028 diagnostics."]

use crate::analysis::{Analysis, Report};
use crate::imports::Source;
use crate::spatial_model::{ARCHITECTURES, LINKS};
use crate::syntax_nodes::enclosing;
use crate::typo_quickfix::distance;
use recant_ast::diag::Code;
use recant_ast::span::Span;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Kind;

type Fix = (String, Span, String);

pub(crate) fn fix(doc: &Analysis, report: &Report, code: Code) -> Option<Vec<Fix>> {
    match code {
        Code::SpatialEditionRequired => {
            Some(edition_fix(&doc.graph.files[0]).into_iter().collect())
        }
        Code::ChannelHorizonRequired => Some(
            horizon_fix(&doc.graph.files[0], report)
                .into_iter()
                .collect(),
        ),
        Code::UnknownRegion => Some(unknown_region_fixes(doc, report)),
        Code::InvalidChannelSpec => Some(invalid_spec_fixes(doc, report)),
        Code::Syntax if doc.spatial.spatial => split_architecture_fix(doc, report),
        _ => None,
    }
}

pub(crate) fn accepts_after(
    code: Code,
    report: &Report,
    span: Span,
    rep_len: usize,
    after: &[Report],
) -> Option<bool> {
    let invalid_module = |d: &Report| {
        matches!(
            d.code,
            Some(Code::Syntax | Code::UnknownEdition | Code::SpatialEditionRequired)
        )
    };
    match code {
        Code::SpatialEditionRequired => Some(!after.iter().any(invalid_module)),
        Code::ChannelHorizonRequired | Code::UnknownRegion | Code::InvalidChannelSpec => {
            Some(!after.iter().any(|d| {
                invalid_module(d)
                    || (d.code == Some(code)
                        && crate::quickfix::shift_span(report.span, span, rep_len) == Some(d.span))
            }))
        }
        _ => None,
    }
}

fn edition_fix(source: &Source) -> Option<Fix> {
    if let [keyword, literal, ..] = source.tokens.as_slice()
        && keyword.text == "edition"
        && literal.kind == Kind::String
    {
        if literal.text == "\"2028\"" {
            return None;
        }
        return Some((
            "Change edition to \"2028\"".into(),
            literal.span,
            "\"2028\"".into(),
        ));
    }
    Some((
        "Add edition \"2028\" header".into(),
        Span::point(0),
        "edition \"2028\"\n".into(),
    ))
}

fn horizon_fix(source: &Source, report: &Report) -> Option<Fix> {
    let tokens = &source.tokens;
    if let Some(proc) = enclosing(
        source,
        report.span,
        &[Rule::Procedure, Rule::LawDefinition, Rule::ProofDefinition],
    ) {
        let params = proc.kids.iter().find(|n| n.rule == Rule::ParameterList)?;
        for effect in proc.kids.iter().filter(|n| n.rule == Rule::EffectClause) {
            if tokens.get(effect.start).is_some_and(|t| t.text == "needs") {
                return append_horizon(tokens, effect.start, effect.end);
            }
        }
        return Some((
            "Add `needs(Horizon)`".into(),
            Span::point(tokens[params.end - 1].span.end),
            " needs(Horizon)".into(),
        ));
    }
    horizon_fix_fallback(tokens, report.span)
}

fn append_horizon(tokens: &[recant_syntax::lexer::Token], start: usize, end: usize) -> Option<Fix> {
    if end < start + 3 {
        return None;
    }
    let list = &tokens[start + 2..end - 1];
    if list.iter().any(|t| t.text == "Horizon") {
        return None;
    }
    let (pos, insert) = match list.iter().rfind(|t| t.text != ",") {
        Some(last) => (last.span.end, ", Horizon".to_owned()),
        None => (tokens[start + 1].span.end, "Horizon".to_owned()),
    };
    Some(("Add `Horizon` to `needs`".into(), Span::point(pos), insert))
}

fn horizon_fix_fallback(tokens: &[recant_syntax::lexer::Token], span: Span) -> Option<Fix> {
    let at = tokens.partition_point(|t| t.span.end <= span.start);
    let fn_idx = tokens[..at]
        .iter()
        .rposition(|t| t.matches_terminal("fn"))?;
    let open = (fn_idx + 1..at).find(|&i| tokens[i].text == "(")?;
    let mut depth = 0usize;
    let mut close = None;
    for (idx, tok) in tokens.iter().enumerate().take(at).skip(open) {
        match tok.text.as_str() {
            "(" => depth += 1,
            ")" => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    close = Some(idx);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    let brace = (close + 1..at).find(|&i| tokens[i].text == "{")?;
    if let Some(needs) = (close + 1..brace).find(|&i| tokens[i].text == "needs") {
        let open_delim = tokens.get(needs + 1)?.text.as_str();
        let close_delim = match open_delim {
            "(" => ")",
            "[" => "]",
            _ => return None,
        };
        let end = (needs + 2..brace).find(|&i| tokens[i].text == close_delim)? + 1;
        return append_horizon(tokens, needs, end);
    }
    Some((
        "Add `needs(Horizon)`".into(),
        Span::point(tokens[close].span.end),
        " needs(Horizon)".into(),
    ))
}

fn unknown_region_fixes(doc: &Analysis, report: &Report) -> Vec<Fix> {
    let source = &doc.graph.files[0];
    let Some(name) = source
        .text
        .get(report.span.start..report.span.end)
        .filter(|text| is_ident(text))
    else {
        return Vec::new();
    };
    let sibling = doc.spatial.channels.iter().find_map(|ch| {
        if ch.from_span == Some(report.span) {
            ch.to.as_deref()
        } else if ch.to_span == Some(report.span) {
            ch.from.as_deref()
        } else {
            None
        }
    });
    let mut fixes = crate::typo_quickfix::replacements(
        name,
        report.span,
        doc.spatial
            .regions
            .iter()
            .map(|r| r.name.as_str())
            .filter(|r| Some(*r) != sibling),
        Code::UnknownRegion,
    );
    let insert_at = doc
        .spatial
        .channels
        .iter()
        .find(|ch| ch.from_span == Some(report.span) || ch.to_span == Some(report.span))
        .map_or(report.span.start, |ch| ch.span.start);
    let line_start = source.text[..insert_at]
        .rfind('\n')
        .map_or(0, |pos| pos + 1);
    let (offset, declaration) = if source.text[line_start..insert_at].trim().is_empty() {
        (line_start, format!("region {name} {{\n}}\n\n"))
    } else {
        (insert_at, format!("\nregion {name} {{\n}}\n"))
    };
    fixes.push((
        format!("Declare region `{name}`"),
        Span::point(offset),
        declaration,
    ));
    fixes
}

fn invalid_spec_fixes(doc: &Analysis, report: &Report) -> Vec<Fix> {
    let source = &doc.graph.files[0];
    let Some(raw) = source.text.get(report.span.start..report.span.end) else {
        return Vec::new();
    };
    if report.message.starts_with("unknown region architecture ")
        || doc.spatial.region_arch_at(report.span).is_some()
    {
        return rank_catalog(raw, report.span, ARCHITECTURES);
    }
    if report.message.starts_with("unknown channel link ") {
        return rank_catalog(raw, report.span, LINKS);
    }
    if report.message.contains("channel capacity")
        && crate::spatial_model::parse_u32_literal(raw) == Some(0)
    {
        return vec![("Set channel capacity to 1".into(), report.span, "1".into())];
    }
    Vec::new()
}

fn split_architecture_fix(doc: &Analysis, report: &Report) -> Option<Vec<Fix>> {
    let arch = doc.spatial.regions.iter().find_map(|region| {
        region
            .arch_span
            .filter(|span| region.arch.as_deref() == Some("2lal") && span.end == report.span.start)
    })?;
    let text = &doc.graph.files[0].text;
    let suffix = text.get(report.span.start..report.span.end)?;
    if !is_ident(suffix) {
        return None;
    }
    let span = arch.to(report.span);
    let raw = text.get(span.start..span.end)?;
    Some(rank_catalog(raw, span, ARCHITECTURES))
}

fn rank_catalog(raw: &str, span: Span, catalog: &[(&str, &str)]) -> Vec<Fix> {
    let normalized = raw.replace('_', "").to_ascii_lowercase();
    let mut ranked: Vec<(usize, &str)> = catalog
        .iter()
        .filter_map(|&(candidate, _)| {
            let cand_norm = candidate.replace('_', "").to_ascii_lowercase();
            let edits = if cand_norm == normalized {
                0
            } else {
                distance(&normalized, &cand_norm)
            };
            (edits <= 2).then_some((edits, candidate))
        })
        .collect();
    ranked.sort_unstable();
    ranked.dedup();
    ranked
        .into_iter()
        .map(|(_, candidate)| {
            (
                format!("Replace `{raw}` with `{candidate}`"),
                span,
                candidate.to_owned(),
            )
        })
        .collect()
}

fn is_ident(text: &str) -> bool {
    let mut bytes = text.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
