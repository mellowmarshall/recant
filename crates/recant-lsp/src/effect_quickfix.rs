//! Repairs for missing, misspelled and repeated Edition 2027 effects.

use crate::analysis::{Analysis, Report};
use crate::effect_clause::Clause;
use crate::imports::Source;
use crate::syntax_nodes::enclosing;
use crate::typo_quickfix::distance;
use recant_ast::diag::Code;
use recant_ast::span::Span;
use recant_syntax::grammar::Rule;

type Fix = (String, Span, String);

pub(crate) fn fix(doc: &Analysis, report: &Report, code: Code) -> Option<Fix> {
    let source = &doc.graph.files[0];
    match code {
        Code::UndeclaredCapability => declare(source, report, Clause::Needs),
        Code::UndeclaredTrap => declare(source, report, Clause::Fails),
        Code::UnknownEffect | Code::Syntax => repair(source, report, code),
        _ => None,
    }
}

/// Purity violations use the same codes as omissions but cannot be repaired by adding effects.
fn declare(source: &Source, report: &Report, clause: Clause) -> Option<Fix> {
    let message = &report.message;
    let markers = match clause {
        Clause::Needs => [" requires capability `", " omits capability `"],
        Clause::Fails => [" may fail with trap domain `", " omits trap domain `"],
    };
    let name = markers
        .iter()
        .find_map(|marker| message.split_once(marker))?
        .1
        .split_once('`')?
        .0;
    if !clause.entries().iter().any(|&(entry, _)| entry == name) {
        return None;
    }
    let proc = enclosing(
        source,
        report.span,
        &[Rule::Procedure, Rule::LawDefinition, Rule::ProofDefinition],
    )?;
    let tokens = &source.tokens;
    let keyword = clause.keyword();
    let title = format!("Add `{name}` to `{keyword}`");
    let mut after = proc
        .kids
        .iter()
        .find(|n| n.rule == Rule::ParameterList)?
        .end;
    for effect in proc.kids.iter().filter(|n| n.rule == Rule::EffectClause) {
        if tokens[effect.start].text == keyword {
            let list = &tokens[effect.start + 2..effect.end - 1];
            if list.iter().any(|t| t.text == name) {
                return None;
            }
            let (pos, insert) = match list.iter().rfind(|t| t.text != ",") {
                Some(last) => (last.span.end, format!(", {name}")),
                None => (tokens[effect.start + 1].span.end, name.to_owned()),
            };
            return Some((title, Span::point(pos), insert));
        }
        if clause == Clause::Fails && tokens[effect.start].text == "needs" {
            after = effect.end;
        }
    }
    Some((
        title,
        Span::point(tokens[after - 1].span.end),
        format!(" {keyword} [{name}]"),
    ))
}

fn repair(source: &Source, report: &Report, code: Code) -> Option<Fix> {
    let tokens = &source.tokens;
    let at = tokens.partition_point(|t| t.span.end <= report.span.start);
    let token = tokens.get(at).filter(|t| t.span == report.span)?;
    let typo = &token.text;
    let clause = if code == Code::Syntax {
        if !matches!(typo.as_str(), "burn" | "park" | "assert") {
            return None;
        }
        Clause::slot(source, at)?.0
    } else {
        let node = enclosing(source, report.span, &[Rule::NeedsClause, Rule::FailsClause])?;
        if node.rule == Rule::NeedsClause {
            Clause::Needs
        } else {
            Clause::Fails
        }
    };
    if report.message.starts_with("duplicate ") {
        let comma = tokens.get(at.checked_sub(1)?).filter(|t| t.text == ",")?;
        let gap = &source.text[comma.span.end..token.span.start];
        let keep = if gap.trim().is_empty() { "" } else { gap };
        return Some((
            format!("Remove duplicate `{typo}` from `{}`", clause.keyword()),
            comma.span.to(token.span),
            keep.into(),
        ));
    }
    let normalized = typo.replace('_', "").to_ascii_lowercase();
    let (_, name) = clause
        .entries()
        .iter()
        .filter(|(name, _)| name.len().abs_diff(normalized.len()) <= 2)
        .map(|&(name, _)| (distance(&normalized, &name.to_ascii_lowercase()), name))
        .filter(|(edits, _)| *edits <= 2)
        .min()?;
    Some((
        format!("Replace `{typo}` with `{name}`"),
        token.span,
        name.into(),
    ))
}
