use crate::analysis::Analysis;
use crate::cleanup_actions::{Edit, valid};
use crate::statement_selection::Surface;
use crate::symbols::{self, Class};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;

const TITLE: &str = "Add explicit type annotation";

pub(crate) fn edits(
    doc: &Analysis,
    surface: &Surface<'_>,
    tree: &Cst,
    start: usize,
    end: usize,
    out: &mut Vec<Edit>,
) {
    crate::syntax_nodes::walk(tree, &mut |node| {
        if matches!(node.rule, Rule::LetStatement | Rule::LocalStatement) {
            out.extend(runtime(doc, surface, node, start, end));
            return;
        }
        if node.rule != Rule::ConstLet || node.kids.iter().any(|n| n.rule == Rule::ModernType) {
            return;
        }
        let Some(name) = node
            .kids
            .first()
            .filter(|n| n.rule == Rule::ConstBindingPattern)
            .and_then(|pattern| pattern.kids.first())
            .filter(|n| n.rule == Rule::ConstNamePattern)
            .and_then(|pattern| pattern.kids.iter().find(|n| n.rule == Rule::Identifier))
        else {
            return;
        };
        let token = &surface.tokens[name.start];
        let span = token.span;
        if token.text == "_" || !touched(span, start, end) {
            return;
        }
        let Some(value) = node.kids.iter().find(|n| n.rule == Rule::Expression) else {
            return;
        };
        let candidates = if let Some(enum_ty) = variant_enum(doc, value) {
            vec![enum_ty]
        } else {
            let mut candidates = types(doc, value, 64);
            for ty in SCALARS {
                if !candidates.iter().any(|known| known == ty) {
                    candidates.push(ty.to_owned());
                }
            }
            candidates
        };
        let edit = candidates
            .into_iter()
            .map(|ty| Edit {
                span,
                replacement: format!("{}: {ty}", token.text),
                title: TITLE,
            })
            .find(|edit| valid(doc, edit));
        out.extend(edit);
    });
}

fn touched(span: recant_ast::span::Span, start: usize, end: usize) -> bool {
    if start == end {
        span.start <= start && start <= span.end
    } else {
        span.start < end && start < span.end
    }
}

fn runtime(
    doc: &Analysis,
    surface: &Surface<'_>,
    node: &Cst,
    start: usize,
    end: usize,
) -> Option<Edit> {
    let tokens = surface.tokens;
    if node.rule == Rule::LocalStatement && !recant_syntax::edition::is_modern(tokens) {
        return None;
    }
    let value = node.kids.iter().find(|n| n.rule == Rule::Expression)?;
    if tokens[node.start..value.start]
        .iter()
        .any(|t| t.text == ":" || symbols::scalar(&t.text))
    {
        return None;
    }
    let name = crate::const_pattern_symbols::name(node)?;
    let token = &tokens[name.start];
    if token.text == "_" || !touched(token.span, start, end) {
        return None;
    }
    let hit = doc.resolve(0, name.start)?;
    let mut bases: Vec<String> = crate::features::inferred(doc, &hit).into_iter().collect();
    if crate::runtime_bool::expression(doc, 0, value, 64) {
        bases.push("bool".into());
    }
    let declared = doc.scalar_type(hit.file, hit.symbol);
    let inferred = doc.expression_type(0, value, 64).flatten();
    for ty in declared
        .into_iter()
        .chain(inferred)
        .filter(|ty| symbols::scalar(ty))
        .chain(SCALARS)
    {
        if !bases.iter().any(|known| known == ty) {
            bases.push(ty.to_owned());
        }
    }
    let marked = tokens[node.start..name.start]
        .iter()
        .any(|t| t.text == "secret");
    let secret = !marked && doc.tainted(&hit);
    bases
        .into_iter()
        .filter(|ty| !ty.contains('$'))
        .flat_map(|ty| {
            let hidden = secret.then(|| format!("secret {ty}"));
            hidden.into_iter().chain([ty])
        })
        .map(|ty| Edit {
            span: token.span,
            replacement: format!("{}: {ty}", token.text),
            title: TITLE,
        })
        .find(|edit| valid(doc, edit))
}

fn variant_enum(doc: &Analysis, mut node: &Cst) -> Option<String> {
    let tokens = &doc.graph.files[0].tokens;
    for _ in 0..64 {
        let parts: Vec<_> = node
            .kids
            .iter()
            .filter(|n| n.rule.terminal().is_none())
            .collect();
        if node.rule == Rule::ConstCall {
            if parts.iter().any(|n| n.rule == Rule::ConstMethodSuffix) {
                return None;
            }
            let open = node.kids.iter().find(|n| n.rule == Rule::LeftParenthesis)?;
            return variant_owner(doc, tokens, node.start, open.start);
        }
        if let Some(owner) = variant_owner(doc, tokens, node.start, node.end) {
            return Some(owner);
        }
        let [only] = parts[..] else {
            return None;
        };
        node = only;
    }
    None
}

fn variant_owner(
    doc: &Analysis,
    tokens: &[recant_syntax::lexer::Token],
    start: usize,
    end: usize,
) -> Option<String> {
    if end < start + 3 {
        return None;
    }
    let slice = &tokens[start..end];
    if !slice
        .iter()
        .all(|t| t.kind == recant_syntax::lexer::Kind::Identifier || t.text == "::")
    {
        return None;
    }
    let hit = doc.resolve(0, end - 1)?;
    if hit.symbol.class != Class::Variant {
        return None;
    }
    let sep = slice.iter().rposition(|t| t.text == "::")?;
    let owner: String = slice[..sep].iter().map(|t| t.text.as_str()).collect();
    (!owner.is_empty()).then_some(owner)
}

pub(crate) fn spaced(ty: &str) -> String {
    ty.replace(';', "; ").replace(',', ", ")
}

fn types(doc: &Analysis, node: &Cst, depth: usize) -> Vec<String> {
    let Some(depth) = depth.checked_sub(1) else {
        return Vec::new();
    };
    let tokens = &doc.graph.files[0].tokens;
    let words = |node: &Cst| -> String {
        tokens[node.start..node.end]
            .iter()
            .map(|t| t.text.as_str())
            .collect()
    };
    let parts: Vec<_> = node
        .kids
        .iter()
        .filter(|n| n.rule.terminal().is_none())
        .collect();
    match node.rule {
        Rule::ConstRecordLiteral => parts
            .iter()
            .find(|n| n.rule == Rule::Identifier)
            .map(|id| words(id))
            .into_iter()
            .collect(),
        Rule::ConstTupleLiteral => {
            let mut fields = Vec::new();
            for part in parts {
                let Some(ty) = types(doc, part, depth).into_iter().next() else {
                    return Vec::new();
                };
                fields.push(ty);
            }
            vec![format!("({})", fields.join(", "))]
        }
        Rule::ConstArrayLiteral => {
            let [first, rest @ ..] = &parts[..] else {
                return Vec::new();
            };
            let Some(element) = types(doc, first, depth).into_iter().next() else {
                return Vec::new();
            };
            let repeated =
                tokens[first.end..node.end].first().map(|t| t.text.as_str()) == Some(";");
            match rest {
                [length] if repeated => vec![format!("[{element}; {}]", words(length))],
                _ if repeated => Vec::new(),
                _ => vec![format!("[{element}; {}]", parts.len())],
            }
        }
        Rule::Cast if parts.len() > 1 => parts
            .last()
            .filter(|n| n.rule == Rule::CastType)
            .map(|ty| words(ty))
            .into_iter()
            .collect(),
        Rule::Place if node.end == node.start + 1 => {
            let Some(hit) = doc.resolve(0, node.start) else {
                return scalars(doc, node);
            };
            let symbol = hit.symbol;
            if let Some(ty) = symbol.scalar.as_deref().filter(|ty| *ty != "word") {
                return vec![spaced(ty)];
            }
            if let Some(ty) = symbol.struct_type.as_deref() {
                let ty = ty.strip_prefix("type ").unwrap_or(ty);
                let ty = ty.strip_prefix("enum ").unwrap_or(ty);
                return if ty.starts_with('$') {
                    Vec::new()
                } else {
                    vec![ty.to_owned()]
                };
            }
            match symbol.initializer.as_ref() {
                Some(value) if hit.file == 0 && symbol.class == Class::Variable => {
                    types(doc, value, depth)
                }
                _ => scalars(doc, node),
            }
        }
        Rule::ConstCall if !parts.iter().any(|n| n.rule == Rule::ConstMethodSuffix) => {
            let callee = node
                .kids
                .iter()
                .find(|n| n.rule == Rule::LeftParenthesis)
                .and_then(|open| crate::const_generics::callee(tokens, open.start))
                .and_then(|callee| doc.resolve(0, callee))
                .filter(|hit| hit.symbol.class == Class::ConstFunction);
            callee
                .and_then(|hit| hit.symbol.scalar.as_deref())
                .map(spaced)
                .into_iter()
                .collect()
        }
        _ => match parts[..] {
            [only] => types(doc, only, depth),
            _ => scalars(doc, node),
        },
    }
}

const SCALARS: [&str; 9] = ["u32", "bool", "u64", "i32", "i64", "u8", "u16", "i8", "i16"];

fn scalars(doc: &Analysis, node: &Cst) -> Vec<String> {
    let tokens = &doc.graph.files[0].tokens[node.start..node.end];
    if let [word] = tokens
        && matches!(word.text.as_str(), "true" | "false")
    {
        return vec!["bool".into()];
    }
    let known = match doc.expression_type(0, node, 64) {
        Some(Some(ty)) if symbols::scalar(ty) => Some(ty),
        _ => None,
    };
    known
        .into_iter()
        .chain(SCALARS.into_iter().filter(|ty| Some(*ty) != known))
        .map(str::to_owned)
        .collect()
}
