use crate::analysis::{Analysis, Report, Resolved};
use crate::statement_selection::Surface;
use crate::symbols::{self, Class, Symbol};
use crate::syntax_nodes;
use recant_ast::span::Span;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Token;

const DEPTH: usize = 4;

pub(crate) fn missing(doc: &Analysis, report: &Report) -> Option<(String, Span, String)> {
    let source = &doc.graph.files[0];
    let tokens = &source.tokens;
    let surface = Surface {
        text: &source.text,
        tokens,
    };
    let tree = syntax_nodes::tree(source)?;
    let mut found = None;
    syntax_nodes::walk(&tree, &mut |node| {
        if node.rule == Rule::ConstRecordLiteral && surface.span(node) == report.span {
            found = Some(node.clone());
        }
    });
    let node = found?;
    if node.kids.iter().any(|n| n.rule == Rule::ConstRecordUpdate) {
        return None;
    }
    let id = node.kids.iter().find(|n| n.rule == Rule::Identifier)?;
    let offset = report.span.start;
    let name: String = tokens[id.start..id.end]
        .iter()
        .map(|t| t.text.as_str())
        .collect();
    let (owner, _) = doc.resolve_record(0, offset, &format!("type {name}"), false)?;
    if owner.symbol.class != Class::Struct {
        return None;
    }
    let present: Vec<_> = node
        .kids
        .iter()
        .filter(|n| n.rule == Rule::ConstRecordField)
        .map(|n| tokens[n.start].text.as_str())
        .collect();
    let mut entries = Vec::new();
    for field in fields(doc, &owner) {
        if !present.contains(&field.name.as_str()) {
            let value = field_default(doc, owner.file, field, offset, DEPTH)?;
            entries.push(format!("{}: {value}", field.name));
        }
    }
    if entries.is_empty() {
        return None;
    }
    let close = tokens.get(node.end - 1).filter(|t| t.text == "}")?;
    let previous = tokens.get(node.end - 2)?;
    let gap = &source.text[previous.span.end..close.span.start];
    let text = if gap.contains('\n') {
        let indent = if previous.text == "{" {
            format!("{}  ", surface.indent(report.span.start))
        } else {
            surface.indent(previous.span.start).to_owned()
        };
        let comma = if matches!(previous.text.as_str(), "{" | ",") {
            ""
        } else {
            ","
        };
        let lines: String = entries
            .iter()
            .map(|entry| format!("\n{indent}{entry},"))
            .collect();
        format!("{comma}{lines}")
    } else {
        let joined = entries.join(", ");
        match previous.text.as_str() {
            "{" if gap.is_empty() => format!(" {joined} "),
            "{" => format!(" {joined}"),
            "," => format!(" {joined},"),
            _ => format!(", {joined}"),
        }
    };
    Some((
        "Fill missing struct fields".into(),
        Span::point(previous.span.end),
        text,
    ))
}

fn fields<'a>(doc: &'a Analysis, owner: &Resolved<'a>) -> Vec<&'a Symbol> {
    let mut fields: Vec<_> = doc.indexes[owner.file]
        .iter()
        .filter(|s| {
            matches!(s.class, Class::Field | Class::Array)
                && s.owner.as_deref() == Some(&owner.symbol.name)
        })
        .collect();
    fields.sort_by_key(|s| s.selection.start);
    fields
}

fn field_default(
    doc: &Analysis,
    file: usize,
    field: &Symbol,
    offset: usize,
    depth: usize,
) -> Option<String> {
    let tokens: Vec<_> = doc.graph.files[file]
        .tokens
        .iter()
        .filter(|t| t.span.start >= field.selection.end && t.span.end <= field.span.end)
        .filter(|t| !matches!(t.text.as_str(), ":" | "secret"))
        .collect();
    if tokens.is_empty() {
        return scalar_default(field.scalar.as_deref()?).map(str::to_owned);
    }
    type_default(doc, file, &tokens, offset, depth)
}

fn scalar_default(ty: &str) -> Option<&'static str> {
    match ty {
        "bool" => Some("false"),
        "word" => Some("0"),
        ty if symbols::scalar(ty) => Some("0"),
        _ => None,
    }
}

fn split<'a, 't>(tokens: &'a [&'t Token], separator: &str) -> Vec<&'a [&'t Token]> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for (index, token) in tokens.iter().enumerate() {
        match token.text.as_str() {
            "(" | "[" | "<" => depth += 1,
            ")" | "]" | ">" => depth = depth.saturating_sub(1),
            text if depth == 0 && text == separator => {
                parts.push(&tokens[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    if start < tokens.len() {
        parts.push(&tokens[start..]);
    }
    parts
}

pub(crate) fn type_default(
    doc: &Analysis,
    file: usize,
    tokens: &[&Token],
    offset: usize,
    depth: usize,
) -> Option<String> {
    let depth = depth.checked_sub(1)?;
    match tokens {
        [] => None,
        [only] if scalar_default(&only.text).is_some() => {
            scalar_default(&only.text).map(str::to_owned)
        }
        [open, inner @ .., close] if open.text == "[" && close.text == "]" => {
            let [element, length] = split(inner, ";")[..] else {
                return None;
            };
            let length: String = length.iter().map(|t| t.text.as_str()).collect();
            let element = type_default(doc, file, element, offset, depth)?;
            Some(format!("[{element}; {length}]"))
        }
        [open, inner @ .., close] if open.text == "(" && close.text == ")" => {
            let parts = split(inner, ",")
                .into_iter()
                .map(|part| type_default(doc, file, part, offset, depth))
                .collect::<Option<Vec<_>>>()?;
            Some(format!("({})", parts.join(", ")))
        }
        _ => named_default(doc, file, tokens, offset, depth),
    }
}

fn named_default(
    doc: &Analysis,
    file: usize,
    tokens: &[&Token],
    offset: usize,
    depth: usize,
) -> Option<String> {
    let words: Vec<_> = tokens
        .iter()
        .filter(|t| !matches!(t.text.as_str(), "struct" | "enum"))
        .collect();
    if words.iter().any(|t| t.text == "<") {
        return None;
    }
    let name: String = words.iter().map(|t| t.text.as_str()).collect();
    let at = words.first()?.span.start;
    let Some((hit, _)) = doc.resolve_record(file, at, &format!("type {name}"), false) else {
        let alias = doc.named(file, at, &name, Some(Class::TypeAlias))?;
        let target: Vec<_> = doc.graph.files[alias.file]
            .tokens
            .iter()
            .filter(|t| {
                t.span.start >= alias.symbol.selection.end && t.span.end <= alias.symbol.span.end
            })
            .skip_while(|t| t.text != "=")
            .skip(1)
            .collect();
        return type_default(doc, alias.file, &target, offset, depth);
    };
    let spelled = spelling(doc, &hit, offset)?;
    if hit.symbol.class == Class::Struct {
        let entries = fields(doc, &hit)
            .into_iter()
            .map(|field| {
                field_default(doc, hit.file, field, offset, depth)
                    .map(|value| format!("{}: {value}", field.name))
            })
            .collect::<Option<Vec<_>>>()?;
        return Some(if entries.is_empty() {
            format!("{spelled} {{}}")
        } else {
            format!("{spelled} {{ {} }}", entries.join(", "))
        });
    }
    let mut variants: Vec<_> = doc.indexes[hit.file]
        .iter()
        .filter(|s| s.class == Class::Variant && s.owner.as_deref() == Some(&hit.symbol.name))
        .collect();
    variants.sort_by_key(|s| s.selection.start);
    let unit = variants
        .into_iter()
        .find(|s| s.span.end == s.selection.end)?;
    Some(format!("{spelled}::{}", unit.name))
}

pub(crate) fn spelling(doc: &Analysis, hit: &Resolved<'_>, offset: usize) -> Option<String> {
    spellings(doc, hit, offset).into_iter().next()
}

pub(crate) fn spellings(doc: &Analysis, hit: &Resolved<'_>, offset: usize) -> Vec<String> {
    let name = &hit.symbol.name;
    let class = hit.symbol.class;
    let same = |found: Option<Resolved<'_>>| {
        found.is_some_and(|f| f.file == hit.file && f.symbol.selection == hit.symbol.selection)
    };
    let mut found = Vec::new();
    if same(doc.named(0, offset, name, Some(class))) {
        found.push(name.clone());
    }
    for import in &doc.graph.files[0].imports {
        let Some((alias, target)) = import.alias.as_deref().zip(import.target) else {
            continue;
        };
        let spelled = format!("{alias}::{name}");
        if same(doc.exported_in(target, name, &[class])) && !found.contains(&spelled) {
            found.push(spelled);
        }
    }
    found
}
