use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::imports_span::strip_private_scope;
use crate::lexer::Token;
use crate::read::{Reader, kids};
use crate::visibility_isolate::{bind_locals, enter_scope, is_reference, is_type_reference};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(crate) struct OwnDecls {
    pub(crate) types: HashSet<String>,
    pub(crate) values: HashSet<String>,
}

pub(crate) fn private_diag(name: &str, span: Span, kind: &str, module: &str) -> Diagnostic {
    let shown = strip_private_scope(name);
    Diagnostic::new(
        Code::PrivateItem,
        span,
        format!("cannot access private {kind} `{shown}` from module `{module}`"),
    )
}

pub(crate) fn strip_const_owner(name: &str) -> Option<String> {
    let (owner, member) = name.rsplit_once("::")?;
    let (base, _) = owner
        .split_once("__const_")
        .or_else(|| owner.split_once("__gen_"))?;
    Some(format!("{base}::{member}"))
}

pub(crate) fn lookup_inaccessible<'a>(
    name: &str,
    inaccessible: &HashMap<&str, (&'static str, &'a str)>,
) -> Option<(&'static str, &'a str)> {
    if let Some(&hit) = inaccessible.get(name) {
        return Some(hit);
    }
    if let Some(normalized) = strip_const_owner(name)
        && let Some(&hit) = inaccessible.get(normalized.as_str())
    {
        return Some(hit);
    }
    if let Some((head, _)) = name.rsplit_once("::")
        && let Some(&hit) = inaccessible.get(head)
    {
        return Some(hit);
    }
    None
}

fn shadowed_by_own(name: &str, own: &OwnDecls, type_pos: bool) -> bool {
    if type_pos {
        own.types.contains(name)
    } else {
        own.values.contains(name) || own.types.contains(name)
    }
}

pub(crate) fn check_refs(
    node: &Cst,
    tokens: &[Token],
    inaccessible: &HashMap<&str, (&'static str, &str)>,
    own: &OwnDecls,
    bound: &HashSet<String>,
    type_bound: &HashSet<String>,
    errors: &mut Vec<Diagnostic>,
) {
    let reader = Reader::new(tokens);
    if matches!(node.rule, VariantTag | AssociatedTarget) {
        let ids = kids(node, Identifier);
        if ids.len() >= 2
            && let (Ok(first), Ok(second)) = (reader.name(ids[0]), reader.name(ids[1]))
            && !type_bound.contains(&first.text)
        {
            let full = format!("{}::{}", first.text, second.text);
            if !own.values.contains(&full)
                && let Some(&(kind, module)) = inaccessible.get(full.as_str())
            {
                errors.push(private_diag(
                    &full,
                    first.span.to(second.span),
                    kind,
                    module,
                ));
                return;
            }
            if !own.types.contains(&first.text)
                && let Some((kind, module)) = lookup_inaccessible(&first.text, inaccessible)
            {
                errors.push(private_diag(&first.text, first.span, kind, module));
                return;
            }
        }
    }
    let (mut scope, tscope, local, mut matched) = enter_scope(node, tokens, bound, type_bound);
    let parent = node.rule;
    let indexed_method = parent == MethodTarget && !kids(node, Place).is_empty();
    let type_pos = is_type_reference(parent);
    let mut id_index = 0;
    let mut seen_if_let_then = false;
    for child in &node.kids {
        if child.rule == Identifier {
            if let Ok(name) = reader.name(child)
                && is_reference(
                    parent,
                    id_index,
                    indexed_method,
                    scope.contains(&name.text),
                    tscope.contains(&name.text),
                )
                && !name
                    .text
                    .rsplit_once("::")
                    .is_some_and(|(head, _)| tscope.contains(head))
                && !shadowed_by_own(&name.text, own, type_pos)
                && let Some((kind, module)) = lookup_inaccessible(&name.text, inaccessible)
            {
                errors.push(private_diag(&name.text, name.span, kind, module));
            }
            id_index += 1;
        } else {
            let mut child_scope = scope.clone();
            let apply_local = if parent == ModernIfLet {
                if child.rule == Statements && !seen_if_let_then {
                    seen_if_let_then = true;
                    true
                } else {
                    false
                }
            } else {
                child.rule == Statements
                    || child.rule == ConstBlock
                    || (parent == ConstComprehension && child.rule == ConstArrayValue)
            };
            if apply_local {
                child_scope.extend(local.iter().cloned());
            }
            if child.rule == ConstBlock {
                child_scope.extend(std::mem::take(&mut matched));
            }
            check_refs(
                child,
                tokens,
                inaccessible,
                own,
                &child_scope,
                &tscope,
                errors,
            );
            if matches!(parent, Statements | ConstBlock)
                && matches!(child.rule, Statement | ConstStatement)
                && child
                    .kids
                    .first()
                    .is_some_and(|k| matches!(k.rule, LetStatement | ConstLet))
            {
                bind_locals(child, tokens, &mut scope);
            }
            if parent == WithStatement && child.rule == Statements {
                for statement in kids(child, Statement) {
                    if statement
                        .kids
                        .first()
                        .is_some_and(|k| k.rule == LetStatement)
                    {
                        bind_locals(statement, tokens, &mut scope);
                    }
                }
            }
        }
    }
}

pub(crate) fn check_post_lower(
    node: &Cst,
    tokens: &[Token],
    blocked: &HashMap<&str, (&'static str, &str)>,
    errors: &mut Vec<Diagnostic>,
) {
    let reader = Reader::new(tokens);
    if node.rule == VariantTag {
        let ids = kids(node, Identifier);
        if ids.len() >= 2
            && let (Ok(first), Ok(second)) = (reader.name(ids[0]), reader.name(ids[1]))
        {
            let full = format!("{}::{}", first.text, second.text);
            if let Some((kind, module)) = lookup_inaccessible(&full, blocked) {
                let shown = strip_const_owner(&full).unwrap_or(full);
                errors.push(private_diag(
                    &shown,
                    first.span.to(second.span),
                    kind,
                    module,
                ));
                return;
            }
        }
    }
    if matches!(
        node.rule,
        CallStatement | UncallStatement | ConstCall | Place | ConstAtom
    ) && let Some(id) = kids(node, Identifier).first()
        && let Ok(name) = reader.name(id)
        && name.text.contains("::")
        && let Some((kind, module)) = lookup_inaccessible(&name.text, blocked)
    {
        let shown = strip_const_owner(&name.text).unwrap_or(name.text);
        errors.push(private_diag(&shown, name.span, kind, module));
    }
    for child in &node.kids {
        check_post_lower(child, tokens, blocked, errors);
    }
}
