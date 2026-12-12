use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::imports_load::LoadedModule;
use crate::lexer::{Kind, Token};
use crate::read::{Reader, kids, leaf};
use crate::structs::StructLayout;
use std::collections::HashSet;

pub(crate) fn is_bare_underscore(node: &Cst, tokens: &[Token]) -> bool {
    let atom = leaf(node);
    atom.rule == Identifier
        && atom.end == atom.start + 1
        && node.end == node.start + 1
        && tokens
            .get(atom.start)
            .is_some_and(|t| t.kind == Kind::Identifier && t.text == "_")
}

pub(crate) fn is_unbound_hole(
    node: &Cst,
    tokens: &[Token],
    layout: &StructLayout,
    local_bound: bool,
) -> bool {
    is_bare_underscore(node, tokens)
        && crate::edition::is_modern(tokens)
        && !local_bound
        && !crate::const_fn_generics::layout_binds_underscore(layout)
}

pub(crate) fn params_bind_underscore(proc: &Cst, tokens: &[Token]) -> bool {
    let reader = Reader::new(tokens);
    kids(proc, ParameterList)
        .into_iter()
        .flat_map(|p| kids(p, Parameter))
        .filter_map(|p| {
            kids(p, ParameterDeclaration)
                .first()
                .and_then(|d| d.kids.first())
        })
        .any(|decl| {
            let ids = kids(decl, Identifier);
            let id = if matches!(decl.rule, StructDeclaration | EnumDeclaration) {
                ids.last()
            } else {
                ids.first()
            };
            id.and_then(|id| reader.name(id).ok())
                .is_some_and(|name| name.text == "_")
        })
}

pub(crate) fn stmt_binds_underscore(node: &Cst, tokens: &[Token]) -> bool {
    if !matches!(node.rule, LocalStatement | LetStatement | ForStatement) {
        return false;
    }
    kids(node, Identifier)
        .first()
        .and_then(|id| Reader::new(tokens).name(id).ok())
        .is_some_and(|name| name.text == "_")
}

pub(crate) fn unit_layout(
    tree: &Cst,
    tokens: &[Token],
    visible: &HashSet<usize>,
    modules: &[LoadedModule],
    unit: usize,
) -> StructLayout {
    let bound_underscore = crate::const_fn_generics::binds_underscore(tree, tokens)
        || visible.iter().any(|&dep| {
            dep < unit
                && modules
                    .get(dep)
                    .is_some_and(|m| m.prefix.is_empty() && m.exports.contains("_"))
        });
    StructLayout {
        bound_underscore,
        ..StructLayout::default()
    }
}
