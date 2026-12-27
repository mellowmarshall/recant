use crate::analysis::{Analysis, Report, deep, diagnose_root};
use crate::features::{SHOW_HINT, diagnostic};
use crate::json::{Json, object, string};
use crate::symbols::{self, Class};
use crate::syntax_nodes;
use crate::utf16::Position;
use recant_ast::diag::Code;
use recant_ast::span::Span;
use recant_syntax::grammar::Rule;

pub(crate) fn actions(doc: &Analysis, params: &Json, (start, end): (Position, Position)) -> Json {
    let context = params.get("context");
    if let Some(only) = context
        .and_then(|context| context.get("only"))
        .and_then(Json::array)
        && !only.is_empty()
        && !only
            .iter()
            .any(|kind| matches!(kind.str(), Some("" | "quickfix")))
    {
        return Json::Array(Vec::new());
    }
    let reported = context
        .and_then(|context| context.get("diagnostics"))
        .and_then(Json::array)
        .unwrap_or_default();
    let text = &doc.graph.files[0].text;
    let start = doc.lines[0].clamp(text, start);
    let end = doc.lines[0].clamp(text, end);
    let mut actions: Vec<Json> = Vec::new();
    let mut hinted: Vec<(&str, Span)> = Vec::new();
    for report in &doc.diagnostics {
        let Some(hint) = report.code.map(Code::hint) else {
            continue;
        };
        if hint.is_empty()
            || !overlap(report.span, Span::new(start, end))
            || hinted.contains(&(hint, report.span))
        {
            continue;
        }
        let item = diagnostic(doc, report);
        if !reported.is_empty()
            && !reported
                .iter()
                .any(|d| d.get("code") == item.get("code") && d.get("range") == item.get("range"))
        {
            continue;
        }
        hinted.push((hint, report.span));
        actions.push(object([
            ("title", string(hint)),
            ("kind", string("quickfix")),
            ("diagnostics", Json::Array(vec![item])),
            (
                "command",
                object([
                    ("title", string(hint)),
                    ("command", string(SHOW_HINT)),
                    ("arguments", Json::Array(vec![string(hint)])),
                ]),
            ),
        ]));
    }
    for report in &doc.diagnostics {
        if !overlap(report.span, Span::new(start, end)) {
            continue;
        }
        let item = diagnostic(doc, report);
        if !reported.is_empty()
            && !reported
                .iter()
                .any(|d| d.get("code") == item.get("code") && d.get("range") == item.get("range"))
        {
            continue;
        }
        let limit = match report.code {
            Some(
                Code::Undeclared
                | Code::UnknownProcedure
                | Code::UnknownTrait
                | Code::UnknownStruct
                | Code::UnknownField
                | Code::UnknownRegion
                | Code::InvalidChannelSpec,
            ) => 3,
            Some(Code::JoinFlags) => 2,
            _ => 1,
        };
        for (title, span, replacement) in fix(doc, report)
            .into_iter()
            .filter(|(_, span, replacement)| valid(doc, report, *span, replacement))
            .take(limit)
        {
            let action = object([
                ("title", string(title)),
                ("kind", string("quickfix")),
                ("diagnostics", Json::Array(vec![item.clone()])),
                (
                    "edit",
                    object([(
                        "changes",
                        object([(
                            &doc.graph.files[0].uri,
                            Json::Array(vec![object([
                                ("range", doc.lines[0].range(text, span)),
                                ("newText", string(replacement)),
                            ])]),
                        )]),
                    )]),
                ),
            ]);
            let duplicate = actions.iter().any(|existing| {
                existing.get("title") == action.get("title")
                    && existing.get("edit") == action.get("edit")
            });
            if !duplicate {
                actions.push(action);
            }
        }
    }
    Json::Array(actions)
}

fn overlap(a: Span, b: Span) -> bool {
    if a.start == a.end || b.start == b.end {
        a.start <= b.end && b.start <= a.end
    } else {
        a.start < b.end && b.start < a.end
    }
}

fn fix(doc: &Analysis, report: &Report) -> Vec<(String, Span, String)> {
    let Some(code) = report.code else {
        return Vec::new();
    };
    if matches!(code, Code::MissingTraitItem | Code::UnknownTrait) {
        return crate::trait_quickfix::fix(doc, report, code);
    }
    if code == Code::InvalidConst {
        return if crate::const_match_quickfix::reported(report) {
            crate::const_match_quickfix::missing(doc, report)
        } else {
            crate::struct_quickfix::missing(doc, report)
                .into_iter()
                .chain(crate::const_mut_quickfix::fix(doc, report))
                .collect()
        };
    }
    if code == Code::SecretFlow {
        return crate::secret_quickfix::fix(doc, report);
    }
    if code == Code::MatchPattern {
        return crate::match_quickfix::missing(doc, report);
    }
    if code == Code::UnknownEdition {
        return editions(doc, report);
    }
    if let Some(fixes) = crate::spatial_quickfix::fix(doc, report, code) {
        return fixes;
    }
    if let Some(fixes) = crate::charge_quickfix::fix(doc, report, code) {
        return fixes;
    }
    if let Some(fixes) = crate::borrow_loop_quickfix::fix(doc, report, code) {
        return fixes;
    }
    if let Some(fixes) = crate::typo_quickfix::fix(doc, report, code) {
        return fixes;
    }
    single(doc, report, code).into_iter().collect()
}

fn editions(doc: &Analysis, report: &Report) -> Vec<(String, Span, String)> {
    let literal = doc.graph.files[0]
        .text
        .get(report.span.start..report.span.end);
    if !literal.is_some_and(|l| l.len() >= 2 && l.starts_with('"') && l.ends_with('"')) {
        return Vec::new();
    }
    recant_syntax::edition::EDITIONS
        .iter()
        .filter(|edition| recant_syntax::edition::is_supported(edition.name))
        .map(|edition| {
            let name = edition.name;
            (
                format!("Change edition to \"{name}\""),
                report.span,
                format!("\"{name}\""),
            )
        })
        .collect()
}

fn wake(doc: &Analysis, report: &Report) -> Option<(String, Span, String)> {
    let tokens = &doc.graph.files[0].tokens;
    let keyword = |t: &&recant_syntax::lexer::Token| matches!(t.text.as_str(), "wake" | "wakez");
    let token = tokens
        .iter()
        .filter(keyword)
        .find(|t| t.span.start >= report.span.start && t.span.end <= report.span.end)
        .or_else(|| {
            tokens
                .iter()
                .filter(keyword)
                .find(|t| t.span.start <= report.span.start && report.span.start < t.span.end)
        })?;
    let (from, to) = if token.text == "wake" {
        ("wake", "wakez")
    } else {
        ("wakez", "wake")
    };
    Some((
        format!("Replace `{from}` with `{to}`"),
        token.span,
        to.into(),
    ))
}

fn single(doc: &Analysis, report: &Report, code: Code) -> Option<(String, Span, String)> {
    let source = &doc.graph.files[0];
    match code {
        Code::BorrowMutation => borrow(doc, report),
        Code::UnmatchedDelocal => delocal(doc, report),
        Code::WakeMode => wake(doc, report),
        Code::UndeclaredCapability | Code::UndeclaredTrap | Code::UnknownEffect => {
            crate::effect_quickfix::fix(doc, report, code)
        }
        Code::Syntax if recant_syntax::edition::is_modern(&source.tokens) => {
            crate::effect_quickfix::fix(doc, report, code)
        }
        Code::Syntax
            if source.tokens.iter().any(|t| {
                recant_syntax::edition::modern_only(&t.text)
                    || matches!(t.text.as_str(), "let" | "for")
            }) =>
        {
            if !source.tokens.iter().any(|t| t.text == "edition") {
                return Some((
                    "Add edition \"2027\" header".into(),
                    Span::point(0),
                    "edition \"2027\"\n".into(),
                ));
            }
            let [keyword, literal, ..] = source.tokens.as_slice() else {
                return None;
            };
            (keyword.text == "edition" && literal.text == "\"2026\"").then(|| {
                (
                    "Change edition to \"2027\"".into(),
                    literal.span,
                    "\"2027\"".into(),
                )
            })
        }
        _ => None,
    }
}

fn valid(doc: &Analysis, report: &Report, span: Span, replacement: &str) -> bool {
    let root = &doc.graph.files[0];
    let mut text = root.text.clone();
    text.replace_range(span.start..span.end, replacement);
    let graph = &doc.graph;
    let edited_text = text.as_str();
    let (after_stage, after) = deep(|| diagnose_root(graph, edited_text));
    if after.is_empty() {
        return true;
    }
    if let Some(code) = report.code
        && let Some(ok) =
            crate::spatial_quickfix::accepts_after(code, report, span, replacement.len(), &after)
    {
        return ok;
    }
    if report.code == Some(Code::UnknownEdition)
        || (report.code == Some(Code::Syntax) && !recant_syntax::edition::is_modern(&root.tokens))
    {
        return !after.iter().any(|d| {
            matches!(
                d.code,
                Some(Code::Syntax | Code::UnknownEdition | Code::SpatialEditionRequired)
            )
        });
    }
    if after_stage > doc.stage {
        let edited = Span::new(span.start, span.start + replacement.len());
        let place = edited_place(&root.text, span, replacement);
        return !after.iter().any(|d| {
            overlap(d.span, edited)
                || place
                    .as_deref()
                    .is_some_and(|place| leaves_parked(d, place))
        });
    }
    if after_stage < doc.stage || after.len() >= doc.diagnostics.len() {
        return false;
    }
    let mut used: Vec<bool> = doc
        .diagnostics
        .iter()
        .map(|b| std::ptr::eq(b, report))
        .collect();
    after.iter().all(|d| {
        let found = doc.diagnostics.iter().enumerate().position(|(i, b)| {
            !used[i]
                && b.code == d.code
                && b.message == d.message
                && shift_span(b.span, span, replacement.len()) == Some(d.span)
        });
        found.map(|i| used[i] = true).is_some()
    })
}

#[doc = "The lowered place name formed by putting identifier `replacement` at `span`, including any dotted owner prefix."]
fn edited_place(text: &str, span: Span, replacement: &str) -> Option<String> {
    let ident = replacement.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && replacement
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !ident {
        return None;
    }
    let mut head = text[..span.start].trim_end();
    let mut parts = vec![replacement];
    while let Some(before) = head.strip_suffix('.') {
        let before = before.trim_end();
        let start = before
            .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .map_or(0, |i| i + 1);
        let seg = &before[start..];
        if seg.is_empty() {
            break;
        }
        parts.push(seg);
        head = before[..start].trim_end();
    }
    parts.reverse();
    Some(parts.join("__"))
}

#[doc = "Whether `report` says `main` ends with `place` (or one of its fields/lanes) parked."]
fn leaves_parked(report: &Report, place: &str) -> bool {
    if report.code != Some(Code::EndParked) {
        return false;
    }
    let Some((_, rest)) = report.message.split_once("`main` ends with ") else {
        return false;
    };
    let list = rest.split_once(" parked;").map_or(rest, |(l, _)| l);
    list.split(", ").any(|entry| {
        entry
            .strip_prefix('`')
            .and_then(|s| s.split_once('`'))
            .is_some_and(|(var, _)| {
                var == place
                    || var
                        .strip_prefix(place)
                        .is_some_and(|tail| tail.starts_with("__"))
            })
    })
}

pub(crate) fn shift_span(target: Span, edit: Span, rep_len: usize) -> Option<Span> {
    let del = edit.end - edit.start;
    if target.end <= edit.start {
        Some(target)
    } else if target.start >= edit.end {
        Some(Span::new(
            target.start - del + rep_len,
            target.end - del + rep_len,
        ))
    } else if target.start <= edit.start && edit.end <= target.end {
        Some(Span::new(target.start, target.end - del + rep_len))
    } else {
        None
    }
}

fn borrow(doc: &Analysis, report: &Report) -> Option<(String, Span, String)> {
    let source = &doc.graph.files[0];
    let index = source
        .tokens
        .partition_point(|t| t.span.end <= report.span.start);
    let hit = doc.resolve(0, index)?;
    if hit.file != 0 || !matches!(hit.symbol.class, Class::Variable | Class::Array) {
        return None;
    }
    let procedure = doc.indexes[0].iter().find(|s| {
        s.class == Class::Procedure
            && symbols::contains(s.span, report.span.start)
            && s.signature.start <= hit.symbol.selection.start
            && hit.symbol.selection.end <= s.signature.end
    })?;
    let tokens: Vec<_> = source
        .tokens
        .iter()
        .filter(|t| {
            t.span.start >= hit.symbol.span.start
                && t.span.end <= hit.symbol.span.end
                && t.span.end <= procedure.signature.end
        })
        .collect();
    let amp = tokens.iter().position(|t| t.text == "&")?;
    if tokens.get(amp + 1).is_some_and(|t| t.text == "mut") {
        return None;
    }
    Some((
        "Change parameter to &mut".into(),
        tokens[amp].span,
        "&mut ".into(),
    ))
}

fn delocal(doc: &Analysis, report: &Report) -> Option<(String, Span, String)> {
    let source = &doc.graph.files[0];
    let tree = syntax_nodes::tree(source)?;
    let mut result = None;
    syntax_nodes::walk(tree, &mut |node| {
        if node.rule != Rule::LocalStatement {
            return;
        }
        let names: Vec<_> = node
            .kids
            .iter()
            .filter(|n| n.rule == Rule::Identifier)
            .collect();
        if let [local, delocal] = names.as_slice() {
            let token = &source.tokens[delocal.start];
            if token.span != report.span {
                return;
            }
            let name = &source.tokens[local.start].text;
            result = Some((
                format!("Rename delocal to {name}"),
                token.span,
                name.clone(),
            ));
        }
    });
    result
}
