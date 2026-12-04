use crate::borrow::Borrow;
use crate::diag::{Code, Diagnostic};
use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::imports_load::LoadedModule;
use crate::lexer::Token;
use crate::read::{Reader, kids};
use crate::read_decl::header_kids;
use crate::structs::{self, FieldKind, StructLayout};
use std::collections::{HashMap, HashSet};

type Methods = HashMap<String, Option<Borrow>>;

fn signatures(tree: &Cst, tokens: &[Token], methods: &mut Methods) -> Result<(), Diagnostic> {
    let reader = Reader::new(tokens);
    for proc in kids(tree, Procedure) {
        let name = reader.name(kids(proc, Identifier)[0])?;
        let receiver = kids(proc, ParameterList)
            .into_iter()
            .flat_map(|p| kids(p, Parameter))
            .next()
            .filter(|p| {
                kids(p, ParameterDeclaration)
                    .first()
                    .and_then(|d| d.kids.first())
                    .and_then(|d| kids(d, Identifier).last().copied())
                    .is_some_and(|n| reader.name(n).is_ok_and(|n| n.text == "self"))
            })
            .map(Borrow::read);
        methods.insert(name.text, receiver);
    }
    Ok(())
}

pub(crate) fn prepare(
    tree: &mut Cst,
    tokens: &mut Vec<Token>,
    base: &StructLayout,
    modules: &mut [LoadedModule],
) -> Result<(), Vec<Diagnostic>> {
    fn has_calls(n: &Cst) -> bool {
        n.rule == MethodTarget || n.kids.iter().any(has_calls)
    }
    if !has_calls(tree) && !modules.iter().any(|m| has_calls(&m.cst)) {
        return Ok(());
    }
    let mut methods = Methods::new();
    signatures(tree, tokens, &mut methods).map_err(|d| vec![d])?;
    for m in modules.iter() {
        signatures(&m.cst, &m.tokens, &mut methods).map_err(|d| {
            vec![crate::imports_span::anchor(
                d,
                &m.display,
                &m.src,
                m.root_span,
            )]
        })?;
    }
    for m in modules.iter_mut() {
        rewrite(
            &mut m.cst,
            &mut m.tokens,
            &m.visible_layout,
            &methods,
            false,
        )
        .map_err(|d| {
            vec![crate::imports_span::anchor(
                d,
                &m.display,
                &m.src,
                m.root_span,
            )]
        })?;
    }
    rewrite(tree, tokens, base, &methods, true).map_err(|d| vec![d])
}

fn rewrite(
    tree: &mut Cst,
    tokens: &mut Vec<Token>,
    base: &StructLayout,
    methods: &Methods,
    root: bool,
) -> Result<(), Diagnostic> {
    let layout = if root {
        let reader = Reader::new(tokens);
        let decls = header_kids(tree, Declaration)
            .into_iter()
            .map(|d| reader.top_decl(d))
            .collect::<Result<Vec<_>, _>>()?;
        let mut errors = Vec::new();
        let (_, _, layout) =
            structs::build_decls(&decls, &HashSet::new(), base.clone(), &mut errors);
        if let Some(d) = errors.into_iter().next() {
            return Err(d);
        }
        layout
    } else {
        base.clone()
    };
    let globals: HashMap<_, _> = layout
        .instances
        .iter()
        .map(|(n, i)| (n.clone(), i.type_name.clone()))
        .collect();
    for proc in tree.kids.iter_mut().filter(|p| p.rule == Procedure) {
        let reader = Reader::new(tokens);
        let mut scope = globals.clone();
        for decl in kids(proc, ParameterList)
            .into_iter()
            .flat_map(|p| kids(p, Parameter))
            .filter_map(|p| {
                kids(p, ParameterDeclaration)
                    .first()
                    .and_then(|d| d.kids.first())
            })
        {
            let ids = kids(decl, Identifier);
            if matches!(decl.rule, StructDeclaration | EnumDeclaration) {
                let ty = reader.name(ids[0])?.text;
                let name = reader.name(ids[1])?.text;
                let key = layout
                    .record_key(
                        &ty,
                        decl.rule == EnumDeclaration || crate::read_decl::infer_enum(decl),
                    )
                    .into_owned();
                scope.insert(name, key);
            } else if let Some(id) = ids.first() {
                scope.remove(&reader.name(id)?.text);
            }
        }
        calls(proc, tokens, &layout, methods, &scope)?;
    }
    Ok(())
}

fn calls(
    node: &mut Cst,
    tokens: &mut Vec<Token>,
    layout: &StructLayout,
    methods: &Methods,
    scope: &HashMap<String, String>,
) -> Result<(), Diagnostic> {
    if matches!(node.rule, CallStatement | UncallStatement)
        && let Some(at) = node.kids.iter().position(|k| k.rule == MethodTarget)
    {
        let target = &node.kids[at];
        let reader = Reader::new(tokens);
        let ids = kids(target, Identifier);
        let (method, receiver) = ids.split_last().expect("method target");
        let method_name = reader.name(method)?;
        let path = receiver
            .iter()
            .map(|id| reader.name(id))
            .collect::<Result<Vec<_>, _>>()?;
        let mut ty = scope.get(&path[0].text).cloned();
        for field in &path[1..] {
            ty = ty
                .as_ref()
                .and_then(|ty| layout.types.get(ty))
                .and_then(|d| d.fields.iter().find(|f| f.name == field.text))
                .and_then(|f| {
                    if let FieldKind::Struct { type_name } = &f.kind {
                        Some(type_name.clone())
                    } else {
                        None
                    }
                });
        }
        let Some(ty) = ty.filter(|ty| layout.types.contains_key(ty) && !ty.starts_with('[')) else {
            return Err(Diagnostic::new(
                Code::UnknownStruct,
                reader.span(target),
                "method receiver must be a known struct or enum place",
            ));
        };
        let full = format!(
            "{}::{}",
            ty.strip_prefix("enum ").unwrap_or(&ty),
            method_name.text
        );
        let display = crate::imports_span::strip_private_scope(&full);
        let Some(borrow) = methods.get(&full) else {
            return Err(Diagnostic::new(
                Code::UnknownProcedure,
                method_name.span,
                format!("unknown method `{display}`"),
            ));
        };
        let Some(borrow) = borrow else {
            return Err(Diagnostic::new(
                Code::WrongArity,
                method_name.span,
                format!("associated function `{display}` has no self receiver; use `::`"),
            ));
        };
        let first = receiver.first().expect("receiver");
        let last = receiver.last().expect("receiver");
        let span = path[0].span.to(path.last().expect("receiver").span);
        let place = Cst {
            rule: Place,
            start: first.start,
            end: last.end,
            kids: receiver.iter().map(|n| (*n).clone()).collect(),
        };
        let mut arg = Cst {
            rule: Argument,
            start: first.start,
            end: last.end,
            kids: vec![place],
        };
        if *borrow != Borrow::Bare {
            arg.kids
                .push(crate::impl_methods::token(tokens, And, "&", span));
        }
        if *borrow == Borrow::Exclusive {
            arg.kids.push(crate::impl_methods::token(
                tokens,
                MutableQualifier,
                "mut",
                span,
            ));
        }
        node.kids[at] = crate::impl_methods::token(tokens, Identifier, &full, method_name.span);
        let args = node
            .kids
            .iter_mut()
            .find(|k| k.rule == ArgumentList)
            .expect("method arguments");
        args.kids.insert(0, arg);
        return Ok(());
    }
    let mut scope = scope.clone();
    if matches!(node.rule, LocalStatement | ForStatement | LetStatement)
        && let Some(id) = kids(node, Identifier).first()
    {
        scope.remove(&Reader::new(tokens).name(id)?.text);
    }
    for child in &mut node.kids {
        calls(child, tokens, layout, methods, &scope)?;
    }
    Ok(())
}
