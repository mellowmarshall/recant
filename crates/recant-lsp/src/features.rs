use crate::analysis::{Analysis, Report, Resolved};
use crate::json::{Json, number, object, string};
use crate::symbols::{self, Class, Symbol};
use crate::utf16::{self, Position};
use recant_ast::span::Span;
use recant_syntax::grammar::{KW_EDITION, KW_LEN};
use recant_syntax::laws::laws_of;
use recant_syntax::lexer::Kind;
use std::collections::BTreeSet;

pub(crate) const SHOW_HINT: &str = "recant.showDiagnosticHint";

pub(crate) fn definition(doc: &Analysis, offset: usize) -> Json {
    let root = &doc.graph.files[0];
    if let Some(target) = root
        .imports
        .iter()
        .find(|import| symbols::contains(import.span, offset))
        .and_then(|import| import.target)
    {
        return location(&doc.graph.files[target].uri, utf16::point());
    }
    let Some(hit) = symbols::token_at(&root.tokens, offset).and_then(|index| doc.resolve(0, index))
    else {
        return Json::Null;
    };
    location(
        &doc.graph.files[hit.file].uri,
        range(doc, hit.file, hit.symbol.selection),
    )
}

fn location(uri: &str, range: Json) -> Json {
    object([("uri", string(uri)), ("range", range)])
}

fn range(doc: &Analysis, file: usize, span: Span) -> Json {
    doc.lines[file].range(&doc.graph.files[file].text, span)
}

pub(crate) fn hover(doc: &Analysis, offset: usize) -> Json {
    let root = &doc.graph.files[0];
    let Some(index) = symbols::token_at(&root.tokens, offset) else {
        return Json::Null;
    };
    let token = &root.tokens[index];
    let mut notes = Vec::new();
    if let Some(hit) = doc.resolve(0, index) {
        notes.push(describe(doc, &hit));
        if hit.symbol.class == Class::Procedure {
            let energy_name = match &hit.symbol.owner {
                Some(owner) => format!("{owner}::{}", hit.symbol.name),
                None => hit.symbol.name.clone(),
            };
            if let Some(summary) = doc
                .energy
                .as_ref()
                .and_then(|energy| energy.procedure(&energy_name))
            {
                notes.push(summary);
            }
        }
    } else if (token.kind == Kind::Terminal
        || token.matches_terminal("as")
        || crate::keyword_docs::retag(&root.tokens, index)
        || (token.matches_terminal("impl")
            && recant_syntax::edition::is_modern(&root.tokens)
            && root
                .tokens
                .get(index + 1)
                .is_some_and(|next| next.kind == Kind::Identifier)
            && root
                .tokens
                .get(index + 2)
                .is_some_and(|next| next.text == "{"))
        || (token.matches_terminal(KW_LEN)
            && root
                .tokens
                .get(index + 1)
                .is_some_and(|next| next.text == "("))
        || (index == 0
            && token.matches_terminal(KW_EDITION)
            && root
                .tokens
                .get(1)
                .is_some_and(|next| next.kind == Kind::String)))
        && crate::keyword_docs::keywords(recant_syntax::edition::is_modern(&root.tokens))
            .any(|keyword| keyword == token.text)
    {
        notes.push(format!(
            "**{}**\n\n{}",
            token.text,
            crate::keyword_docs::keyword_detail(&token.text)
        ));
    }
    if let Some(procedure) = doc.indexes[0]
        .iter()
        .find(|symbol| symbol.class == Class::Procedure && symbols::contains(symbol.span, offset))
        && let Some(summary) = doc
            .energy
            .as_ref()
            .and_then(|energy| energy.statement(procedure.selection, offset))
    {
        notes.push(summary);
    }
    if notes.is_empty() {
        return Json::Null;
    }
    object([
        (
            "contents",
            object([
                ("kind", string("markdown")),
                ("value", string(notes.join("\n\n"))),
            ]),
        ),
        ("range", range(doc, 0, token.span)),
    ])
}

fn describe(doc: &Analysis, hit: &Resolved<'_>) -> String {
    let symbol = hit.symbol;
    let signature = signature(doc, hit.file, symbol);
    let mut detail = symbol.class.label().to_owned();
    if let Some(scalar) = doc.scalar_type(hit.file, symbol) {
        detail.push_str(&format!(" · {scalar}"));
    }
    if hit.secret {
        detail.push_str(" · secret");
    }
    let tick = char::from(96);
    let width = signature
        .split(|ch| ch != tick)
        .map(str::len)
        .max()
        .unwrap_or(0);
    let fence = tick.to_string().repeat(3.max(width + 1));
    format!("**{detail}**\n\n{fence}recant\n{signature}\n{fence}")
}

fn signature<'a>(doc: &'a Analysis, file: usize, symbol: &Symbol) -> &'a str {
    &doc.graph.files[file].text[symbol.signature.start..symbol.signature.end]
}

pub(crate) fn signature_help(doc: &Analysis, offset: usize) -> Json {
    let tokens = &doc.graph.files[0].tokens;
    let end = tokens.partition_point(|token| token.span.end <= offset);
    let Some(open) = tokens[..end].iter().rposition(|t| t.text == "(") else {
        return Json::Null;
    };
    let Some(callee) = crate::const_generics::callee(tokens, open) else {
        return Json::Null;
    };
    let Some(first) = crate::record_array_symbols::call_start(tokens, callee) else {
        return Json::Null;
    };
    if first == 0
        || !matches!(
            tokens[first - 1].text.as_str(),
            "call" | "uncall" | "cant" | "recant"
        )
    {
        return Json::Null;
    }
    let args = &tokens[open + 1..end];
    if args
        .iter()
        .any(|t| t.kind != Kind::Identifier && !matches!(t.text.as_str(), "&" | "mut" | "." | ","))
    {
        return Json::Null;
    }
    let Some(hit) = doc
        .resolve(0, callee)
        .filter(|hit| hit.symbol.class == Class::Procedure)
    else {
        return Json::Null;
    };
    let label = signature(doc, hit.file, hit.symbol);
    let dotted = callee > 0 && tokens[callee - 1].text == ".";
    let label = if dotted {
        label
            .split_once('(')
            .map(|(head, tail)| {
                let tail = tail
                    .split_once(',')
                    .map_or(")", |(_, rest)| rest.trim_start());
                format!("{head}({tail}")
            })
            .unwrap_or_else(|| label.to_owned())
    } else {
        label.to_owned()
    };
    let Some((_, params)) = label.split_once('(') else {
        return Json::Null;
    };
    let params: Vec<_> = params
        .trim_end_matches(')')
        .split(',')
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(|text| object([("label", string(text))]))
        .collect();
    let active = args
        .iter()
        .filter(|t| t.text == ",")
        .count()
        .min(params.len().saturating_sub(1));
    object([
        (
            "signatures",
            Json::Array(vec![object([
                ("label", string(label)),
                ("parameters", Json::Array(params)),
            ])]),
        ),
        ("activeSignature", number(0)),
        ("activeParameter", number(active)),
    ])
}

pub(crate) fn outline(doc: &Analysis) -> Json {
    Json::Array(
        doc.indexes[0]
            .iter()
            .filter(|symbol| symbol.top_level())
            .map(|symbol| {
                let mut fields = vec![
                    ("name", string(&symbol.name)),
                    ("kind", number(symbol.class.outline())),
                    ("range", range(doc, 0, symbol.span)),
                    ("selectionRange", range(doc, 0, symbol.selection)),
                ];
                let children = doc.indexes[0]
                    .iter()
                    .filter(|child| {
                        (child.class == Class::Const
                            || (symbol.class == Class::Impl
                                && matches!(child.class, Class::Procedure | Class::Const)))
                            && child.scope == Some(symbol.span)
                    })
                    .map(|child| {
                        object([
                            ("name", string(&child.name)),
                            ("kind", number(child.class.outline())),
                            ("range", range(doc, 0, child.span)),
                            ("selectionRange", range(doc, 0, child.selection)),
                        ])
                    })
                    .collect::<Vec<_>>();
                if !children.is_empty() {
                    fields.push(("children", Json::Array(children)));
                }
                Json::Object(
                    fields
                        .into_iter()
                        .map(|(key, value)| (key.into(), value))
                        .collect(),
                )
            })
            .collect(),
    )
}

pub(crate) fn completion(doc: &Analysis, offset: usize) -> Json {
    let root = &doc.graph.files[0];
    let start = root.text[..offset]
        .trim_end_matches(|ch: char| ch.is_ascii_alphanumeric() || ch == '_')
        .len();
    let prefix = &root.text[start..offset];
    let previous = root
        .tokens
        .partition_point(|token| token.span.end <= start)
        .checked_sub(1);
    let context = previous.map(|index| root.tokens[index].text.as_str());
    let mut seen = BTreeSet::new();
    let mut items = Vec::new();
    let mut push_symbol = |hit: Resolved<'_>| {
        let symbol = hit.symbol;
        if symbol.name.starts_with(prefix) && seen.insert(symbol.name.clone()) {
            items.push(completion_item(
                &symbol.name,
                symbol.class.completion(),
                signature(doc, hit.file, symbol),
            ));
        }
    };
    match context {
        Some("::") => {
            if let Some(base) = previous.and_then(|i| i.checked_sub(1)) {
                for hit in doc.module_members(0, base) {
                    push_symbol(hit);
                }
            }
            if let Some(variants) = previous
                .and_then(|i| i.checked_sub(1))
                .and_then(|base| doc.variants(0, base, offset))
            {
                variants.for_each(push_symbol);
            }
        }
        Some(".") => {
            if let Some(fields) = previous
                .and_then(|index| index.checked_sub(1))
                .and_then(|base| doc.fields(0, base, offset))
            {
                fields.for_each(push_symbol);
            }
        }
        _ => {
            let class = match context {
                Some("call" | "uncall") => Some(Class::Procedure),
                Some("cant" | "recant") if recant_syntax::edition::is_modern(&root.tokens) => {
                    Some(Class::Procedure)
                }
                Some("struct") => Some(Class::Struct),
                Some("enum") => Some(Class::Enum),
                _ => None,
            };
            for hit in doc.visible(0, offset) {
                if class.is_none_or(|class| hit.symbol.class == class) {
                    push_symbol(hit);
                }
            }
            if class.is_none() {
                let modern = recant_syntax::edition::is_modern(&root.tokens);
                if modern
                    && "Self".starts_with(prefix)
                    && let Some(owner) = doc.indexes[0].iter().find(|symbol| {
                        symbol.class == Class::Impl && symbols::contains(symbol.span, offset)
                    })
                {
                    items.push(completion_item("Self", 22, &owner.name));
                }
                for keyword in
                    crate::keyword_docs::keywords(modern).filter(|word| word.starts_with(prefix))
                {
                    if seen.insert(keyword.into()) {
                        let kind = if symbols::scalar(keyword) { 25 } else { 14 };
                        items.push(completion_item(
                            keyword,
                            kind,
                            crate::keyword_docs::keyword_detail(keyword),
                        ));
                    }
                }
            }
        }
    }
    Json::Array(items)
}

fn completion_item(label: &str, kind: u8, detail: &str) -> Json {
    object([
        ("label", string(label)),
        ("kind", number(kind)),
        ("detail", string(detail)),
    ])
}

pub(crate) fn diagnostic(doc: &Analysis, report: &Report) -> Json {
    let (code, laws, hint) = match report.code {
        Some(code) => (code.id(), laws_of(code), code.hint()),
        None => ("recant-mir-wf".into(), Vec::new(), ""),
    };
    let absent: Vec<_> = laws
        .iter()
        .copied()
        .filter(|law| {
            !report
                .message
                .split(|ch: char| !ch.is_ascii_alphanumeric())
                .any(|word| word == *law)
        })
        .collect();
    let message = if absent.is_empty() {
        report.message.clone()
    } else {
        format!("{} [{}]", report.message, absent.join(", "))
    };
    object([
        ("range", range(doc, 0, report.span)),
        ("severity", number(1)),
        ("source", string("recant")),
        ("code", string(code)),
        ("message", string(message)),
        (
            "data",
            object([
                ("hint", string(hint)),
                ("laws", Json::Array(laws.into_iter().map(string).collect())),
            ]),
        ),
    ])
}

pub(crate) fn action_range(params: &Json) -> Option<(Position, Position)> {
    let range = params.get("range")?;
    let start = Position::read(range.get("start")?)?;
    let end = Position::read(range.get("end")?)?;
    (start <= end).then_some((start, end))
}

pub(crate) fn actions(doc: &Analysis, params: &Json, (start, end): (Position, Position)) -> Json {
    let context = params.get("context");
    if let Some(only) = context
        .and_then(|context| context.get("only"))
        .and_then(Json::array)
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
    let Some(start) = doc.lines[0].offset(text, start) else {
        return Json::Array(Vec::new());
    };
    let Some(end) = doc.lines[0].offset(text, end) else {
        return Json::Array(Vec::new());
    };
    Json::Array(
        doc.diagnostics
            .iter()
            .filter_map(|report| {
                let hint = report.code?.hint();
                if hint.is_empty() || !overlap(report.span, Span::new(start, end)) {
                    return None;
                }
                let item = diagnostic(doc, report);
                if !reported.is_empty()
                    && !reported.iter().any(|d| {
                        d.get("code") == item.get("code") && d.get("range") == item.get("range")
                    })
                {
                    return None;
                }
                Some(object([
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
                ]))
            })
            .collect(),
    )
}

fn overlap(a: Span, b: Span) -> bool {
    if a.start == a.end || b.start == b.end {
        a.start <= b.end && b.start <= a.end
    } else {
        a.start < b.end && b.start < a.end
    }
}
