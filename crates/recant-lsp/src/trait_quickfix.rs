//! Resolve Edition 2027 trait names and implement required items in declaration order.

use crate::analysis::{Analysis, Report, Resolved};
use crate::charge_quickfix::{indent, line_start};
use crate::imports::Source;
use crate::struct_quickfix::{spelling, type_default};
use crate::symbols::Class;
use crate::syntax_nodes::enclosing;
use crate::typo_quickfix::replacements;
use recant_ast::diag::Code;
use recant_ast::span::Span;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::{Kind, lex};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

type Fix = (String, Span, String);

pub(crate) fn fix(doc: &Analysis, report: &Report, code: Code) -> Vec<Fix> {
    match code {
        Code::UnknownTrait => suggest(doc, report).unwrap_or_default(),
        Code::MissingTraitItem => implement(doc, report).into_iter().collect(),
        _ => Vec::new(),
    }
}

/// A bound's diagnostic can cover both the qualified name and its type arguments.
fn suggest(doc: &Analysis, report: &Report) -> Option<Vec<Fix>> {
    let tokens = &doc.graph.files[0].tokens;
    let start = tokens.partition_point(|t| t.span.end <= report.span.start);
    let first = tokens.get(start)?;
    let qualified = tokens.get(start + 1).is_some_and(|t| t.text == "::");
    let typo = if qualified {
        tokens.get(start + 2)?
    } else {
        first
    };
    if typo.kind != Kind::Identifier || typo.span.end > report.span.end {
        return None;
    }
    let candidates: Vec<_> = if qualified {
        doc.module_members(0, start)
    } else {
        doc.visible(0, first.span.start).collect()
    };
    let names = candidates
        .into_iter()
        .filter(|hit| hit.symbol.class == Class::Trait)
        .map(|hit| hit.symbol.name.as_str());
    Some(replacements(
        &typo.text,
        typo.span,
        names,
        Code::UnknownTrait,
    ))
}

fn child(node: &Cst, rule: Rule) -> Option<&Cst> {
    node.kids.iter().find(|n| n.rule == rule)
}

fn resolve<'a>(doc: &'a Analysis, head: &Cst) -> Option<Resolved<'a>> {
    let id = child(head, Rule::Identifier)?;
    let tokens = &doc.graph.files[0].tokens;
    let name = &tokens[id.end - 1];
    if id.end == id.start + 1 {
        doc.named(0, name.span.start, &name.text, Some(Class::Trait))
    } else {
        let module = doc.module(0, &tokens[id.start].text)?;
        doc.exported_in(module, &name.text, &[Class::Trait])
    }
}

fn implement(doc: &Analysis, report: &Report) -> Option<Fix> {
    let root = &doc.graph.files[0];
    let block = enclosing(root, report.span, &[Rule::ImplBlock])?;
    if !report.message.starts_with("missing required ") {
        return None;
    }
    let head = child(block, Rule::ImplTraitHeader)?;
    let hit = resolve(doc, head)?;
    let source = &doc.graph.files[hit.file];
    let decl = enclosing(source, hit.symbol.span, &[Rule::TraitDefinition])?;
    let provided: HashSet<_> = block
        .kids
        .iter()
        .filter(|n| {
            matches!(
                n.rule,
                Rule::Procedure | Rule::ConstFunction | Rule::ConstDeclaration
            )
        })
        .filter_map(|n| child(n, Rule::Identifier))
        .map(|id| root.tokens[id.start].text.as_str())
        .collect();
    let bindings = bindings(source, decl, root, head);
    let mut stubs = Vec::new();
    for item in &decl.kids {
        let default = match item.rule {
            Rule::TraitMethodItem => Rule::Statements,
            Rule::TraitConstItem => Rule::ConstArrayValue,
            Rule::TraitConstFnItem => Rule::ConstBlock,
            _ => continue,
        };
        let id = child(item, Rule::Identifier)?;
        if provided.contains(source.tokens[id.start].text.as_str())
            || child(item, default).is_some()
        {
            continue;
        }
        let shadowed: HashSet<_> = parameters(source, item).map(|(name, _)| name).collect();
        let binding = |name: &str| {
            bindings
                .get(name)
                .filter(|_| !shadowed.contains(name))
                .map(Cow::as_ref)
        };
        let first = child(item, Rule::ConstParameters).map_or(id.end, |params| params.end);
        let offset = report.span.start;
        let signature = render(doc, hit.file, item, first, offset, binding);
        let stub = if item.rule == Rule::TraitMethodItem {
            format!("{signature} {{ skip }}")
        } else {
            let ty = child(item, Rule::ModernType)?;
            let original = &source.tokens[ty.start..ty.end];
            let instantiated;
            let (file, tokens) = if original
                .iter()
                .any(|t| t.text == "Self" || binding(&t.text).is_some())
            {
                let target = child(block, Rule::ModernType)?;
                let self_ty = &root.text
                    [root.tokens[target.start].span.start..root.tokens[target.end - 1].span.end];
                let text = render(doc, hit.file, ty, ty.start, offset, |name| {
                    if name == "Self" {
                        Some(self_ty)
                    } else {
                        binding(name)
                    }
                });
                instantiated = lex(&text).tokens;
                (0, instantiated.as_slice())
            } else {
                (hit.file, original)
            };
            let words: Vec<_> = tokens.iter().filter(|t| t.text != "secret").collect();
            let value = type_default(doc, file, &words, offset, 4)?;
            if item.rule == Rule::TraitConstItem {
                format!("{signature} = {value};")
            } else {
                format!("{signature} {{ {value} }}")
            }
        };
        stubs.push(stub);
    }
    if stubs.is_empty() {
        return None;
    }
    let (span, insert) = insert_items(root, block, &stubs)?;
    Some((
        format!("Implement missing items of `{}`", hit.symbol.name),
        span,
        insert,
    ))
}

fn parameters<'a>(source: &'a Source, node: &'a Cst) -> impl Iterator<Item = (&'a str, Rule)> {
    child(node, Rule::ConstParameters)
        .into_iter()
        .flat_map(|params| &params.kids)
        .filter_map(|param| {
            let id = child(param, Rule::Identifier)?;
            Some((source.tokens[id.start].text.as_str(), param.rule))
        })
}

fn bindings<'a>(
    source: &'a Source,
    decl: &'a Cst,
    root: &'a Source,
    head: &Cst,
) -> HashMap<&'a str, Cow<'a, str>> {
    let args = child(head, Rule::TypeConstArguments)
        .into_iter()
        .flat_map(|args| &args.kids)
        .filter(|arg| matches!(arg.rule, Rule::ModernType | Rule::ConstWord))
        .map(|arg| &root.tokens[arg.start..arg.end]);
    parameters(source, decl)
        .zip(args)
        .map(|((name, kind), arg)| {
            let raw = &root.text[arg[0].span.start..arg[arg.len() - 1].span.end];
            let text = if kind == Rule::ConstParameter && arg.len() > 1 {
                Cow::Owned(format!("({raw})"))
            } else {
                Cow::Borrowed(raw)
            };
            (name, text)
        })
        .collect()
}

fn render<'a>(
    doc: &Analysis,
    file: usize,
    item: &Cst,
    first: usize,
    offset: usize,
    binding: impl Fn(&str) -> Option<&'a str>,
) -> String {
    let source = &doc.graph.files[file];
    let tokens = &source.tokens;
    let mut start = tokens[item.start].span.start;
    let mut result = String::new();
    for i in first..item.end {
        let token = &tokens[i];
        if token.kind != Kind::Identifier
            || tokens.get(i + 1).is_some_and(|next| next.text == ":")
            || tokens[i - 1].text == "::"
        {
            continue;
        }
        let replacement = if let Some(arg) = binding(&token.text) {
            Cow::Borrowed(arg)
        } else if file != 0
            && let Some(hit) = doc.resolve(file, i)
            && matches!(
                hit.symbol.class,
                Class::Struct | Class::Enum | Class::TypeAlias
            )
            && let Some(name) = spelling(doc, &hit, offset)
        {
            Cow::Owned(name)
        } else {
            continue;
        };
        result.push_str(&source.text[start..token.span.start]);
        result.push_str(&replacement);
        start = token.span.end;
    }
    result.push_str(&source.text[start..tokens[item.end - 1].span.end]);
    result
}

fn insert_items(root: &Source, block: &Cst, stubs: &[String]) -> Option<(Span, String)> {
    let text = &root.text;
    let close = root
        .tokens
        .get(block.end - 1)
        .filter(|t| t.text == "}")?
        .span
        .start;
    let base = indent(text, root.tokens[block.start].span.start);
    let pad = block
        .kids
        .iter()
        .find(|n| {
            matches!(
                n.rule,
                Rule::Procedure | Rule::ConstFunction | Rule::ConstDeclaration
            )
        })
        .map(|item| indent(text, root.tokens[item.start].span.start))
        .filter(|pad| pad.len() > base.len())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{base}  "));
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let line = line_start(text, close);
    let mut insert = String::new();
    let own_line = text[line..close].trim().is_empty();
    let span = if own_line {
        Span::point(line)
    } else {
        insert.push_str(eol);
        Span::new(text[..close].trim_end_matches([' ', '\t']).len(), close)
    };
    for stub in stubs {
        insert.push_str(&pad);
        insert.push_str(stub);
        insert.push_str(eol);
    }
    if !own_line {
        insert.push_str(base);
    }
    Some((span, insert))
}
