#![doc = "Single-pass documentation surface captured from one parse of a module."]

use crate::engine::Cst;
use crate::grammar::Rule;
use crate::imports_load::LoadedModule;
use crate::lexer::Token;
use crate::read_decl::header_kids;
use crate::structs::StructLayout;
use crate::type_alias::AliasKind;
use std::collections::{BTreeMap, HashSet};

#[doc = "Concrete syntax, evaluated constants, and resolved type names captured during one parse."]
#[derive(Debug, Clone)]
pub struct DocSurface {
    #[doc = "Lexed source tokens of the module (with any synthetic library stub removed)."]
    pub tokens: Vec<Token>,
    #[doc = "Concrete syntax tree of the module (with any synthetic library stub removed)."]
    pub tree: Cst,
    #[doc = "Compiler-evaluated display strings for top-level and `impl` constants."]
    pub const_values: BTreeMap<String, String>,
    #[doc = "Resolved enum, record (`record NAME`), and type-alias (`alias NAME`) tags."]
    pub type_names: HashSet<String>,
}

fn kid(n: &Cst, r: Rule) -> Option<&Cst> {
    n.kids.iter().find(|k| k.rule == r)
}

fn tok_text(tokens: &[Token], n: &Cst) -> String {
    tokens[n.start..n.end]
        .iter()
        .map(|t| t.text.as_str())
        .collect()
}

fn collect_generics(tree: &Cst, tokens: &[Token], out: &mut HashSet<String>) {
    for decl in header_kids(tree, Rule::Declaration) {
        if let Some(node) = kid(decl, Rule::StructDefinition)
            && kid(node, Rule::ConstParameters).is_some()
            && let Some(id) = kid(node, Rule::Identifier)
        {
            let name = tok_text(tokens, id);
            if !name.starts_with('$') {
                out.insert(format!("record {name}"));
            }
        }
        if let Some(node) = kid(decl, Rule::EnumDefinition)
            && kid(node, Rule::ConstParameters).is_some()
            && let Some(id) = kid(node, Rule::Identifier)
        {
            let name = tok_text(tokens, id);
            if !name.starts_with('$') {
                out.insert(format!("record {name}"));
                out.insert(name);
            }
        }
    }
}

pub(crate) fn generic_names(
    capture_doc: bool,
    root_tree: &Cst,
    root_tokens: &[Token],
    modules: &[LoadedModule],
) -> HashSet<String> {
    let mut out = HashSet::new();
    if !capture_doc {
        return out;
    }
    collect_generics(root_tree, root_tokens, &mut out);
    for m in modules {
        collect_generics(&m.cst, &m.tokens, &mut out);
    }
    out
}

pub(crate) fn from_layout(
    layout: &StructLayout,
    extra_types: &HashSet<String>,
) -> (BTreeMap<String, String>, HashSet<String>) {
    let const_values = crate::const_values::format_consts(layout);
    let mut type_names = extra_types.clone();
    for (name, def) in &layout.types {
        let plain = name.strip_prefix("enum ").unwrap_or(name);
        if plain.starts_with('$') {
            continue;
        }
        type_names.insert(format!("record {plain}"));
        if def.variants.is_some() || name.starts_with("enum ") {
            type_names.insert(plain.to_owned());
        }
    }
    for (name, alias) in &layout.aliases {
        if name.starts_with('$') {
            continue;
        }
        type_names.insert(format!("alias {name}"));
        if let AliasKind::Named(target, is_enum) = &alias.kind {
            type_names.insert(format!("record {name}"));
            let enum_key = format!("enum {target}");
            if *is_enum
                || layout.types.contains_key(&enum_key)
                || layout
                    .types
                    .get(target)
                    .is_some_and(|def| def.variants.is_some())
            {
                type_names.insert(name.clone());
            }
        }
    }
    (const_values, type_names)
}

pub(crate) fn trim_stub(surface: &mut DocSurface, orig_len: usize) {
    surface.tree.kids.retain(|node| {
        surface
            .tokens
            .get(node.start)
            .is_none_or(|t| t.span.start < orig_len)
    });
    while surface
        .tokens
        .last()
        .is_some_and(|t| t.span.start >= orig_len)
    {
        surface.tokens.pop();
    }
    surface.tree.end = surface.tokens.len();
}
