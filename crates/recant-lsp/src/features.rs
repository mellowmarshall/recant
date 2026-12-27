use crate::analysis::{Analysis, Report, Resolved};
use crate::json::{Json, number, object, string};
use crate::symbols::{self, Class, Symbol};
use crate::utf16::{self, Position};
use recant_ast::span::Span;
use recant_syntax::grammar::KW_EDITION;
use recant_syntax::laws::laws_of;
use recant_syntax::lexer::Kind;
use std::collections::{BTreeSet, HashMap};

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
    let resolved = doc.resolve(0, index);
    let builtin = crate::scalar_constructors::hover(&root.tokens, index).or_else(|| {
        resolved
            .is_none()
            .then(|| crate::const_builtins::hover(doc, index))
            .flatten()
    });
    if let Some(note) = builtin {
        notes.push(note);
    } else if let Some(mut hit) = resolved {
        hit.secret = doc.tainted(&hit);
        notes.push(
            crate::spatial_hover::hover_symbol(doc, &hit).unwrap_or_else(|| describe(doc, &hit)),
        );
        notes.extend(crate::spatial_hover::hover_owner_note(doc, &hit));
        if let Some(comment) =
            crate::doc_comments::for_symbol(&doc.graph.files[hit.file], hit.symbol)
        {
            notes.push(comment);
        }
        if let Some(value) = crate::const_values::value(doc, &hit) {
            notes.push(format!("Value: `{value}`"));
        }
        if hit.symbol.class == Class::ConstFunction
            && let Some(value) = doc.call_value(token.span)
        {
            notes.push(format!("Value: `{value}`"));
        }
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
    } else if let Some(note) = crate::spatial_hover::hover_token(doc, index) {
        notes.push(note);
    } else if (token.kind == Kind::Terminal
        || token.matches_terminal("as")
        || crate::keyword_docs::retag(&root.tokens, index)
        || crate::keyword_docs::ed2027_contextual(&root.tokens, index)
        || crate::keyword_docs::impl_header(&root.tokens, index)
        || (recant_syntax::edition::is_modern(&root.tokens)
            && matches!(
                token.text.as_str(),
                "mut" | "while" | "break" | "continue" | "true" | "false"
            )
            && (index == 0 || !matches!(root.tokens[index - 1].text.as_str(), "." | "::")))
        || crate::keyword_docs::len_call(&root.tokens, index)
        || (index == 0
            && token.matches_terminal(KW_EDITION)
            && root
                .tokens
                .get(1)
                .is_some_and(|next| next.kind == Kind::String)))
        && crate::keyword_docs::keywords(&root.tokens).any(|keyword| keyword == token.text)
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
    if let Some(ty) = shown_type(doc, hit) {
        detail.push_str(&format!(" · {ty}"));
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

pub(crate) fn shown_type(doc: &Analysis, hit: &Resolved<'_>) -> Option<String> {
    let symbol = hit.symbol;
    if let Some(ty) = crate::const_pattern_shape::hinted(doc, hit.file, symbol) {
        return Some(ty);
    }
    if let Some(tuple) = crate::tuple_symbols::shown(doc, hit.file, symbol) {
        return tuple;
    }
    if let Some(record) = symbol.struct_type.as_deref() {
        let record = record.strip_prefix("type ").unwrap_or(record);
        return Some(doc.shown(hit.file, record));
    }
    if let Some(ty) = crate::const_value_types::constant(doc, hit.file, symbol) {
        return Some(ty);
    }
    if crate::const_let_types::boolean(doc, hit.file, symbol) {
        return Some("bool".into());
    }
    if let Some(scalar) = doc
        .scalar_type(hit.file, symbol)
        .filter(|ty| *ty != "word" || !crate::const_pattern_shape::opaque(doc, hit.file, symbol))
    {
        return Some(scalar.into());
    }
    if let Some(shape) = crate::const_pattern_shape::compound(doc, hit.file, symbol) {
        return Some(shape);
    }
    inferred(doc, hit)
}

pub(crate) fn inferred(doc: &Analysis, hit: &Resolved<'_>) -> Option<String> {
    use crate::const_pattern_symbols::ValueType;
    let symbol = hit.symbol;
    let runtime = hit.file == 0
        && symbol.class == Class::Variable
        && !crate::const_receiver::constant(doc, symbol, symbol.selection.start);
    let ValueType::Record(owner) = doc.const_pattern_type(hit.file, symbol, 64).or_else(|| {
        runtime
            .then(|| doc.initializer_type(hit.file, symbol, 64))
            .flatten()
    })?
    else {
        return None;
    };
    let name = owner.symbol.name.as_str();
    if !name.starts_with('$') {
        return Some(doc.shown(owner.file, name));
    }
    crate::const_pattern_shape::shape(doc, hit.file, symbol, 32)
        .flatten()
        .or_else(|| {
            runtime
                .then(|| crate::tuple_symbols::written(doc, owner.file, owner.symbol))
                .flatten()
        })
}

fn signature<'a>(doc: &'a Analysis, file: usize, symbol: &Symbol) -> &'a str {
    &doc.graph.files[file].text[symbol.signature.start..symbol.signature.end]
}

pub(crate) fn outline(doc: &Analysis) -> Json {
    let symbols = &doc.indexes[0];
    let mut by_scope: HashMap<Span, Vec<usize>> = HashMap::new();
    let mut by_owner: HashMap<&str, Vec<usize>> = HashMap::new();
    for (idx, child) in symbols.iter().enumerate() {
        if let Some(scope) = child.scope
            && !matches!(
                child.class,
                Class::Field | Class::Variant | Class::TypeParam
            )
        {
            by_scope.entry(scope).or_default().push(idx);
        }
        if let Some(owner) = child.owner.as_deref()
            && ((child.record_field() && !child.name.starts_with('$'))
                || child.class == Class::Variant)
        {
            by_owner.entry(owner).or_default().push(idx);
        }
    }
    Json::Array(
        symbols
            .iter()
            .filter(|symbol| symbol.top_level())
            .map(|symbol| {
                let mut fields = vec![
                    ("name", string(&symbol.name)),
                    ("kind", number(symbol.class.outline())),
                    ("range", range(doc, 0, symbol.span)),
                    ("selectionRange", range(doc, 0, symbol.selection)),
                ];
                if let Some(detail) = crate::spatial_symbols::outline_detail(doc, symbol) {
                    fields.push(("detail", string(detail)));
                } else if matches!(symbol.class, Class::Law | Class::Proof) {
                    fields.push(("detail", string(signature(doc, 0, symbol))));
                }
                let mut members = Vec::new();
                if let Some(scoped) = by_scope.get(&symbol.span) {
                    for &idx in scoped {
                        let child = &symbols[idx];
                        if crate::spatial_symbols::outline_scoped(symbol.class, child.class) {
                            members.push((child.selection.start, idx, child));
                        }
                    }
                }
                if matches!(symbol.class, Class::Struct | Class::Enum)
                    && let Some(owned) = by_owner.get(symbol.name.as_str())
                {
                    for &idx in owned {
                        let child = &symbols[idx];
                        let ok = child.span.start >= symbol.span.start
                            && child.span.end <= symbol.span.end
                            && match symbol.class {
                                Class::Struct => {
                                    child.record_field() && !child.name.starts_with('$')
                                }
                                Class::Enum => child.class == Class::Variant,
                                _ => false,
                            };
                        if ok {
                            members.push((child.selection.start, idx, child));
                        }
                    }
                }
                members.sort_by_key(|(start, idx, _)| (*start, *idx));
                let children = members
                    .into_iter()
                    .map(|(_, _, child)| {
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
    let at = root.tokens.partition_point(|token| token.span.end <= start);
    if let Some(items) = crate::ed2027_completions::complete(doc, at, offset, prefix)
        .or_else(|| crate::spatial_completions::complete(doc, at, offset, prefix))
    {
        return items;
    }
    let previous = at.checked_sub(1);
    let context = previous.map(|index| root.tokens[index].text.as_str());
    let mut seen = BTreeSet::new();
    let mut items = Vec::new();
    let mut push_symbol = |hit: Resolved<'_>| {
        let symbol = hit.symbol;
        if symbol.name.starts_with(prefix) && seen.insert(symbol.name.clone()) {
            let comment = crate::doc_comments::for_symbol(&doc.graph.files[hit.file], symbol);
            items.push(completion_item(
                &symbol.name,
                symbol.class.completion(),
                signature(doc, hit.file, symbol),
                comment.as_deref(),
            ));
        }
    };
    match context {
        Some("::") => {
            if let Some(base) = previous.and_then(|i| i.checked_sub(1)) {
                for hit in doc.module_members(0, base) {
                    push_symbol(hit);
                }
                for hit in crate::spatial_symbols::region_members(doc, 0, base) {
                    push_symbol(hit);
                }
            }
            if let Some(variants) = previous
                .and_then(|i| i.checked_sub(1))
                .and_then(|base| doc.variants(0, base, offset))
            {
                variants.for_each(push_symbol);
            }
            if let Some(base) = previous.and_then(|i| i.checked_sub(1)) {
                crate::scalar_constructors::complete(&root.tokens, base, prefix, &mut items);
            }
        }
        Some(".") => {
            let base = previous.and_then(|index| index.checked_sub(1));
            let sequence = base
                .and_then(|base| crate::const_receiver::receiver(doc, base, offset))
                .is_some_and(crate::const_receiver::Receiver::sequence);
            if !sequence && let Some(fields) = base.and_then(|base| doc.fields(0, base, offset)) {
                fields.for_each(push_symbol);
            }
            if items.is_empty()
                && let Some(base) = base
            {
                crate::const_builtins::complete(doc, base, offset, prefix, &mut items);
            }
        }
        _ => {
            let callable = matches!(context, Some("call" | "uncall"))
                || (matches!(context, Some("cant" | "recant"))
                    && recant_syntax::edition::is_modern(&root.tokens));
            let class = match context {
                Some("struct") => Some(Class::Struct),
                Some("enum") => Some(Class::Enum),
                _ => None,
            };
            for hit in doc.visible(0, offset) {
                let ok = if callable {
                    hit.symbol.callable()
                } else {
                    class.is_none_or(|class| hit.symbol.class == class)
                };
                if ok {
                    push_symbol(hit);
                }
            }
            if !callable && class.is_none() {
                let modern = recant_syntax::edition::is_modern(&root.tokens);
                if modern
                    && "Self".starts_with(prefix)
                    && let Some(owner) = doc.indexes[0].iter().find(|symbol| {
                        symbol.class == Class::Impl && symbols::contains(symbol.span, offset)
                    })
                {
                    let target = owner.name.strip_prefix("impl ").unwrap_or(&owner.name);
                    let target = target.split('<').next().unwrap_or(target).trim();
                    let comment = [Class::Struct, Class::Enum]
                        .into_iter()
                        .find_map(|c| doc.named(0, owner.span.start, target, Some(c)))
                        .and_then(|hit| {
                            crate::doc_comments::for_symbol(&doc.graph.files[hit.file], hit.symbol)
                        });
                    items.push(completion_item("Self", 22, &owner.name, comment.as_deref()));
                }
                for keyword in crate::keyword_docs::keywords(&root.tokens)
                    .filter(|word| word.starts_with(prefix))
                {
                    if seen.insert(keyword.into()) {
                        let kind = if symbols::scalar(keyword) { 25 } else { 14 };
                        items.push(completion_item(
                            keyword,
                            kind,
                            crate::keyword_docs::keyword_detail(keyword),
                            None,
                        ));
                    }
                }
            }
        }
    }
    Json::Array(items)
}

pub(crate) fn completion_item(label: &str, kind: u8, detail: &str, doc: Option<&str>) -> Json {
    let item = object([
        ("label", string(label)),
        ("kind", number(kind)),
        ("detail", string(detail)),
    ]);
    match (item, doc.filter(|doc| !doc.is_empty())) {
        (Json::Object(mut fields), Some(doc)) => {
            fields.insert(
                "documentation".into(),
                object([("kind", string("markdown")), ("value", string(doc))]),
            );
            Json::Object(fields)
        }
        (item, _) => item,
    }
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
