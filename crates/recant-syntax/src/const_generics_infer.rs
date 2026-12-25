use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::lexer::Token;
use crate::read::{Reader, kids};
use crate::scoped_map::ScopedMap;
use crate::structs::{FieldKind, StructLayout};
use recant_ast::diag::{Code, Diagnostic};
use std::collections::HashMap;

pub(crate) fn word(node: &Cst, tokens: &[Token], layout: &StructLayout) -> Result<u32, Diagnostic> {
    let mut errors = Vec::new();
    let reader = Reader::new(tokens);
    reader.locals.borrow_mut().structs = layout.clone();
    crate::structs::resolve_const(&reader.const_word(node)?, layout, &mut errors).ok_or_else(|| {
        errors.into_iter().next().unwrap_or_else(|| {
            Diagnostic::new(
                Code::InvalidConst,
                Reader::new(tokens).span(node),
                "invalid const word",
            )
        })
    })
}

fn record_array_len(ty: &str, layout: &StructLayout) -> Option<u32> {
    crate::record_arrays::length(
        layout,
        ty,
        recant_ast::span::Span::default(),
        &mut Vec::new(),
    )
}

pub(crate) fn scope(
    proc: &Cst,
    tokens: &[Token],
    layout: &StructLayout,
    globals: &HashMap<String, Vec<u32>>,
) -> Result<ScopedMap<Vec<u32>>, Diagnostic> {
    let mut arrays = globals.clone();
    let reader = Reader::new(tokens);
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
        if decl.rule == ArrayDeclaration {
            let name = reader.name(ids[0])?;
            arrays.insert(name.text, axis_words(decl, tokens, layout)?);
        } else if matches!(decl.rule, StructDeclaration | EnumDeclaration) {
            let ty = reader.name(ids[0])?;
            let name = reader.name(ids[1])?;
            if let Some(len) = record_array_len(&ty.text, layout) {
                arrays.insert(name.text.clone(), vec![len]);
            }
            let key = if decl.rule == EnumDeclaration {
                crate::enums::type_key(&ty.text)
            } else {
                layout
                    .record_key(&ty.text, crate::read_decl::infer_enum(decl))
                    .into_owned()
            };
            record_arrays(&key, &name.text, layout, &mut |k, v| {
                arrays.insert(k, v);
            });
        } else if let Some(id) = ids.first() {
            arrays.remove(&reader.name(id)?.text);
        }
    }
    Ok(ScopedMap::from_map(arrays))
}

pub(crate) fn record_arrays(
    ty: &str,
    prefix: &str,
    layout: &StructLayout,
    insert: &mut dyn FnMut(String, Vec<u32>),
) {
    if let Some(def) = layout.types.get(ty) {
        for field in &def.fields {
            let path = format!("{prefix}.{}", field.name);
            match &field.kind {
                FieldKind::Array { dims, .. } => {
                    insert(path, dims.clone());
                }
                FieldKind::Struct { type_name } => {
                    if let Some(len) = record_array_len(type_name, layout) {
                        insert(path.clone(), vec![len]);
                    }
                    record_arrays(type_name, &path, layout, insert);
                }
                _ => {}
            }
        }
    }
}

pub(crate) struct CallSite<'a> {
    pub(crate) call: &'a Cst,
    pub(crate) tokens: &'a [Token],
    pub(crate) layout: &'a StructLayout,
    pub(crate) arrays: &'a ScopedMap<Vec<u32>>,
    pub(crate) bound_underscore: bool,
}

pub(crate) fn let_scope(
    node: &Cst,
    tokens: &[Token],
    layout: &StructLayout,
    arrays: &mut ScopedMap<Vec<u32>>,
    bound_underscore: &mut bool,
) -> Result<(), Diagnostic> {
    if node.rule == Statement {
        if let Some(binding) = node.kids.first().filter(|n| n.rule == LetStatement) {
            local_scope(binding, tokens, layout, arrays, bound_underscore)?;
        }
    } else if node.rule == LetStatement {
        local_scope(node, tokens, layout, arrays, bound_underscore)?;
    }
    Ok(())
}

pub(crate) fn local_scope(
    node: &Cst,
    tokens: &[Token],
    layout: &StructLayout,
    arrays: &mut ScopedMap<Vec<u32>>,
    bound_underscore: &mut bool,
) -> Result<(), Diagnostic> {
    if node.rule == Statement {
        if let Some(binding) = node.kids.first().filter(|n| n.rule == LetStatement) {
            local_scope(binding, tokens, layout, arrays, bound_underscore)?;
        }
    } else if node.rule == ForStatement {
        if let Some(id) = kids(node, Identifier).first() {
            let name = Reader::new(tokens).name(id)?.text;
            if name == "_" {
                *bound_underscore = true;
            }
            arrays.remove(&name);
        }
    } else if matches!(node.rule, LocalStatement | LetStatement) {
        let reader = Reader::new(tokens);
        let name = reader.name(kids(node, Identifier)[0])?.text;
        if name == "_" {
            *bound_underscore = true;
        }
        if let Some(ty) = kids(node, ModernArrayType).first() {
            let mut scope = layout.clone();
            scope
                .array_dims
                .extend(arrays.iter().map(|(n, d)| (n.clone(), d.clone())));
            scope
                .array_lengths
                .extend(arrays.iter().map(|(n, d)| (n.clone(), d[0])));
            arrays.insert(name, axis_words(ty, tokens, &scope)?);
        } else if let Some(ty) = kids(node, ModernScalarType)
            .first()
            .and_then(|n| kids(n, ModernNamedType).first().copied())
            .or_else(|| kids(node, ModernNamedType).first().copied())
        {
            let ty = reader.name(kids(ty, Identifier)[0])?.text;
            record_arrays(&ty, &name, layout, &mut |k, v| arrays.insert(k, v));
        } else {
            arrays.remove(&name);
        }
    }
    Ok(())
}

pub(crate) fn arguments(
    site: CallSite<'_>,
    template: &Cst,
    template_tokens: &[Token],
    params: &[recant_ast::ast::Name],
) -> Result<Vec<u32>, Diagnostic> {
    let reader = Reader::new(site.tokens);
    let explicit = kids(site.call, ConstArguments);
    let mut values = HashMap::new();
    if let Some(args) = explicit.first() {
        let words = kids(args, ConstWord);
        if words.len() != params.len() {
            return Err(Diagnostic::new(
                Code::InvalidConst,
                reader.span(args),
                format!(
                    "expected {} const arguments, found {}",
                    params.len(),
                    words.len()
                ),
            ));
        }
        for (param, arg) in params.iter().zip(words) {
            if !crate::specialize_holes::is_unbound_hole(
                arg,
                site.tokens,
                site.layout,
                site.bound_underscore,
            ) {
                values.insert(param.text.clone(), word(arg, site.tokens, site.layout)?);
            }
        }
    }
    let formal = kids(template, ParameterList)
        .into_iter()
        .flat_map(|p| kids(p, Parameter));
    let actual = kids(site.call, ArgumentList)
        .into_iter()
        .flat_map(|p| kids(p, Argument));
    for (param, arg) in formal.zip(actual) {
        let Some(decl) = kids(param, ParameterDeclaration)
            .first()
            .and_then(|d| d.kids.first())
        else {
            continue;
        };
        let Some(place) = kids(arg, Place).first().copied() else {
            continue;
        };
        let path = reader
            .place(place)?
            .iter()
            .map(|n| n.text.as_str())
            .collect::<Vec<_>>()
            .join(".");
        let Some(dims) = site.arrays.get(&path) else {
            continue;
        };
        let mut lengths = Vec::new();
        if decl.rule == ArrayDeclaration {
            let mut node = decl;
            loop {
                lengths.push(crate::const_word::text(
                    kids(node, ConstWord)[0],
                    template_tokens,
                ));
                let Some(inner) = kids(node, ModernArrayType).first().copied() else {
                    break;
                };
                node = inner;
            }
        } else if decl.rule == StructDeclaration {
            let ty = Reader::new(template_tokens).name(kids(decl, Identifier)[0])?;
            if let Some((_, size)) = crate::record_arrays::parts(&ty.text) {
                lengths.push(size.to_owned());
            }
        }
        for (param_name, len) in lengths.iter().zip(dims) {
            if !params.iter().any(|p| &p.text == param_name) {
                continue;
            }
            if let Some(previous) = values.insert(param_name.clone(), *len)
                && previous != *len
            {
                return Err(Diagnostic::new(
                    Code::ArraySize,
                    reader.span(place),
                    format!("const parameter {param_name} requires length {previous}, found {len}"),
                ));
            }
        }
    }
    params
        .iter()
        .map(|p| {
            values.get(&p.text).copied().ok_or_else(|| {
                Diagnostic::new(
                    Code::InvalidConst,
                    reader.span(site.call),
                    format!(
                        "cannot infer const parameter `{}`; supply const arguments",
                        p.text
                    ),
                )
            })
        })
        .collect()
}

pub(crate) fn axis_words(
    node: &Cst,
    tokens: &[Token],
    layout: &StructLayout,
) -> Result<Vec<u32>, Diagnostic> {
    let mut out = vec![word(kids(node, ConstWord)[0], tokens, layout)?];
    if let Some(inner) = kids(node, ModernArrayType).first() {
        out.extend(axis_words(inner, tokens, layout)?);
    }
    Ok(out)
}
