use crate::analysis::Analysis;
use crate::json::{Json, object, string};
use crate::statement_selection::Surface;
use crate::symbols::{Class, Symbol};
use crate::utf16::Position;
use recant_ast::span::Span;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Kind;
use std::collections::BTreeSet;

struct Capture {
    name: String,
    ty: String,
    secret: bool,
    writable: bool,
}

pub(crate) fn action(doc: &Analysis, params: &Json, range: (Position, Position)) -> Option<Json> {
    let allowed = params
        .get("context")
        .and_then(|context| context.get("only"))
        .and_then(Json::array)
        .is_none_or(|only| {
            only.is_empty()
                || only
                    .iter()
                    .any(|kind| matches!(kind.str(), Some("" | "refactor" | "refactor.extract")))
        });
    let source = &doc.graph.files[0];
    if !allowed || !doc.diagnostics.is_empty() || !recant_syntax::edition::is_modern(&source.tokens)
    {
        return None;
    }
    let start = doc.lines[0].clamp(&source.text, range.0);
    let end = doc.lines[0].clamp(&source.text, range.1);
    if start >= end {
        return None;
    }
    let surface = Surface {
        text: &source.text,
        tokens: &source.tokens,
    };
    let (start, end) = surface.trimmed(start, end);
    let tree = crate::syntax_nodes::tree(source)?;
    let procedure = tree.kids.iter().find(|node| {
        node.rule == Rule::Procedure && node.start < node.end && {
            let span = surface.span(node);
            span.start <= start && end <= span.end
        }
    })?;
    let selected = surface.aligned(procedure, start, end);
    let (first, last) = (selected.first()?, selected.last()?);
    if selected.iter().any(|s| {
        s.kids
            .first()
            .is_none_or(|form| form.rule == Rule::LetStatement)
    }) {
        return None;
    }
    let selection = Span::new(start, end);
    let mut written = BTreeSet::new();
    for statement in &selected {
        writes(&surface, statement, &mut written);
    }
    let captures = captures(doc, &surface, procedure, (first.start, last.end), selection)?;
    let name = fresh(doc);
    let mut parameters = Vec::new();
    let mut arguments = Vec::new();
    for capture in &captures {
        let mutable = capture.writable && written.contains(capture.name.as_str());
        let borrow = if mutable { "&mut " } else { "&" };
        let secret = if capture.secret { "secret " } else { "" };
        parameters.push(if capture.ty.is_empty() {
            format!("{secret}{borrow}{}", capture.name)
        } else {
            format!("{secret}{}: {borrow}{}", capture.name, capture.ty)
        });
        arguments.push(format!("{borrow}{}", capture.name));
    }
    let insert = boundary(&surface, surface.span(procedure).start);
    let definition = format!(
        "fn {name}({}) {{\n{}\n}}\n\n",
        parameters.join(", "),
        surface.shifted(selection, "  ")
    );
    let call = format!("cant {name}({})", arguments.join(", "));
    let mut text = source.text.clone();
    text.replace_range(start..end, &call);
    text.insert_str(insert, &definition);
    if !crate::cleanup_actions::valid_text(doc, text) {
        return None;
    }
    let edit = |span: Span, text: String| {
        object([
            ("range", doc.lines[0].range(&source.text, span)),
            ("newText", string(text)),
        ])
    };
    Some(object([
        ("title", string("Extract to reversible procedure")),
        ("kind", string("refactor.extract")),
        (
            "edit",
            object([(
                "changes",
                object([(
                    &source.uri,
                    Json::Array(vec![
                        edit(Span::point(insert), definition),
                        edit(selection, call),
                    ]),
                )]),
            )]),
        ),
    ]))
}

fn captures(
    doc: &Analysis,
    surface: &Surface<'_>,
    procedure: &Cst,
    tokens: (usize, usize),
    selection: Span,
) -> Option<Vec<Capture>> {
    let within = |outer: Span, inner: Span| outer.start <= inner.start && inner.end <= outer.end;
    let body = surface.span(procedure);
    let parameters = procedure
        .kids
        .iter()
        .find(|kid| kid.rule == Rule::ParameterList)
        .map(|list| surface.span(list));
    let mut found: Vec<Capture> = Vec::new();
    for index in tokens.0..tokens.1 {
        if surface.tokens[index].kind != Kind::Identifier {
            continue;
        }
        let Some(hit) = doc.resolve(0, index) else {
            continue;
        };
        let symbol = hit.symbol;
        if hit.file != 0
            || symbol.scope.is_none()
            || symbol.owner.is_some()
            || !within(body, symbol.selection)
            || within(selection, symbol.selection)
            || found.iter().any(|capture| capture.name == symbol.name)
        {
            continue;
        }
        if !matches!(symbol.class, Class::Variable | Class::Array) {
            return None;
        }
        let parameter = parameters.is_some_and(|list| within(list, symbol.selection));
        let (ty, writable) = declared(surface, symbol, parameter)?;
        let (qualified, ty) = match ty.strip_prefix("secret ") {
            Some(rest) => (true, rest.trim_start()),
            None => (false, ty),
        };
        found.push(Capture {
            name: symbol.name.clone(),
            ty: ty.into(),
            secret: symbol.secret || qualified,
            writable,
        });
    }
    Some(found)
}

fn declared<'a>(
    surface: &Surface<'a>,
    symbol: &Symbol,
    parameter: bool,
) -> Option<(&'a str, bool)> {
    let tokens = surface.tokens;
    let name = tokens.partition_point(|token| token.span.start < symbol.selection.start);
    let opener = tokens.partition_point(|token| token.span.start < symbol.span.start);
    if parameter {
        if tokens.get(name + 1)?.text != ":" {
            return None;
        }
        let borrowed = tokens.get(name + 2)?.text == "&";
        let mutable = borrowed && tokens.get(name + 3)?.text == "mut";
        let ty = tokens.get(name + 2 + usize::from(borrowed) + usize::from(mutable))?;
        let ty = surface.text.get(ty.span.start..symbol.span.end)?;
        return (!ty.is_empty()).then_some((ty, mutable || !borrowed));
    }
    match tokens.get(opener)?.text.as_str() {
        "for" => Some(("", false)),
        "local" | "let" => {
            if tokens.get(name + 1)?.text == ":" {
                let ty = tokens.get(name + 2)?;
                let ty = surface.text.get(ty.span.start..symbol.signature.end)?;
                return (!ty.is_empty()).then_some((ty, true));
            }
            let before = tokens.get(name.checked_sub(1)?)?;
            crate::symbols::scalar(&before.text)
                .then_some((&surface.text[before.span.start..before.span.end], true))
        }
        _ => None,
    }
}

fn writes<'a>(surface: &Surface<'a>, node: &Cst, out: &mut BTreeSet<&'a str>) {
    let root = |kid: &Cst| surface.tokens[kid.start].text.as_str();
    let places = || {
        node.kids
            .iter()
            .filter(|kid| matches!(kid.rule, Rule::Place | Rule::ArrayElement))
    };
    match node.rule {
        Rule::Update
        | Rule::ArrayUpdate
        | Rule::ArrayXor
        | Rule::MemoryXor
        | Rule::RetagStatement
        | Rule::ParkStatement
        | Rule::WakeStatement
        | Rule::BurnStatement
        | Rule::InExchStatement
        | Rule::InEndStatement
        | Rule::OutCommitStatement => out.extend(places().take(1).map(root)),
        Rule::Swap | Rule::IndexedSwap | Rule::ArrayExchange | Rule::MemoryExchange => {
            out.extend(places().map(root));
        }
        Rule::Argument => {
            let words = &surface.tokens[node.start..node.end];
            match words {
                [amp, qualifier, target, ..] if amp.text == "&" && qualifier.text == "mut" => {
                    out.insert(target.text.as_str());
                }
                [first, ..] if first.text != "&" => {
                    out.insert(first.text.as_str());
                }
                _ => {}
            }
        }
        Rule::CallStatement | Rule::UncallStatement => {
            out.extend(
                node.kids
                    .iter()
                    .filter(|kid| kid.rule == Rule::MethodTarget)
                    .map(root),
            );
        }
        Rule::MatchStatement | Rule::ModernIfLet
            if crate::statement_selection::holds(
                node,
                &[
                    Rule::TuplePattern,
                    Rule::RecordPattern,
                    Rule::ModernRecordPattern,
                ],
            ) =>
        {
            out.extend(
                node.kids
                    .iter()
                    .filter(|kid| {
                        matches!(
                            kid.rule,
                            Rule::Place | Rule::ArrayElement | Rule::Expression
                        )
                    })
                    .take(1)
                    .map(root),
            );
        }
        _ => {}
    }
    for kid in &node.kids {
        writes(surface, kid, out);
    }
}

fn fresh(doc: &Analysis) -> String {
    let taken: BTreeSet<&str> = doc
        .graph
        .files
        .iter()
        .flat_map(|file| file.tokens.iter().map(|token| token.text.as_str()))
        .chain(
            doc.indexes
                .iter()
                .flatten()
                .map(|symbol| symbol.name.as_str()),
        )
        .collect();
    let mut name = String::from("extracted");
    let mut suffix = 0usize;
    while taken.contains(name.as_str()) {
        suffix += 1;
        name = format!("extracted_{suffix}");
    }
    name
}

fn boundary(surface: &Surface<'_>, start: usize) -> usize {
    let text = surface.text;
    let mut line = text[..start].rfind('\n').map_or(0, |at| at + 1);
    if !text[line..start].trim().is_empty() {
        return start;
    }
    while line > 0 {
        let previous = text[..line - 1].rfind('\n').map_or(0, |at| at + 1);
        if !text[previous..line].trim_start().starts_with("//") {
            break;
        }
        line = previous;
    }
    line
}
