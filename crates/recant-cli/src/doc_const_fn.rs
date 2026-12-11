//! Compile-time items for `recant doc`: free and `impl` `const fn`s, top-level
//! `const assert`s, and compiler-evaluated constant values.

use crate::doc::{ConstAssertDoc, ConstDoc, ConstFnDoc};
use crate::doc_extract::{header_kids, kid, kids, leading_doc, strip_quotes, tok_text};
use recant_ast::diag::Diagnostic;
use recant_ast::span::Lines;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Token;
use recant_syntax::parse::with_concrete;
use std::collections::BTreeMap;
use std::path::Path;

pub(crate) type Parsed = (Vec<Token>, Cst, BTreeMap<String, String>);

pub(crate) fn parse_with(
    path: &Path,
    src: &str,
    snapshot: &recant_syntax::contracts::ImportSnapshot,
    manifest: Option<&Option<recant_syntax::manifest::Manifest>>,
) -> Result<Parsed, Vec<Diagnostic>> {
    with_concrete(src, move |tokens, tree| {
        let read = |p: &Path| snapshot.read(p);
        let values = recant_syntax::const_values::read_with_manifest(
            Some(path),
            src,
            &read,
            manifest.cloned(),
            snapshot.manifests(),
        )
        .unwrap_or_default();
        (tokens, tree, values)
    })
}

pub(crate) fn attach_values(consts: &mut [ConstDoc], values: &BTreeMap<String, String>) {
    for constant in consts {
        constant.value = values.get(&constant.name).cloned();
    }
}

fn joined(tokens: &[Token], source: &str, first: usize, last: usize) -> String {
    source[tokens[first].span.start..tokens[last].span.end]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn functions(tree: &Cst, tokens: &[Token], source: &str) -> Vec<ConstFnDoc> {
    let lines = Lines::new(source);
    let raw: Vec<&str> = source.lines().collect();
    let mut found: Vec<(Option<String>, &Cst)> = header_kids(tree, Rule::Declaration)
        .into_iter()
        .filter_map(|decl| kid(decl, Rule::ConstFunction))
        .chain(header_kids(tree, Rule::ConstFunction))
        .map(|function| (None, function))
        .collect();
    for block in kids(tree, Rule::ImplBlock) {
        if let Some(owner) = kid(block, Rule::Identifier) {
            for function in kids(block, Rule::ConstFunction) {
                found.push((Some(tok_text(tokens, owner)), function));
            }
        }
    }
    found
        .into_iter()
        .filter_map(|(owner, function)| {
            let name = tok_text(tokens, kid(function, Rule::Identifier)?);
            let body = kid(function, Rule::ConstBlock)?;
            let start = tokens[function.start].span.start;
            Some(ConstFnDoc {
                name: owner.map_or_else(|| name.clone(), |owner| format!("{owner}::{name}")),
                signature: joined(tokens, source, function.start, body.start - 1),
                doc: leading_doc(&lines, &raw, start),
                line: lines.pos(start).line,
            })
        })
        .collect()
}

pub(crate) fn asserts(tree: &Cst, tokens: &[Token], source: &str) -> Vec<ConstAssertDoc> {
    let lines = Lines::new(source);
    let raw: Vec<&str> = source.lines().collect();
    header_kids(tree, Rule::Declaration)
        .into_iter()
        .filter_map(|decl| {
            let assertion = kid(decl, Rule::ConstAssert)?;
            let expr = kid(assertion, Rule::Expression)?;
            let start = tokens[decl.start].span.start;
            Some(ConstAssertDoc {
                expr: joined(tokens, source, expr.start, expr.end - 1),
                message: kid(assertion, Rule::StringLiteral)
                    .and_then(|lit| strip_quotes(&tokens.get(lit.start)?.text)),
                doc: leading_doc(&lines, &raw, start),
                line: lines.pos(start).line,
            })
        })
        .collect()
}
