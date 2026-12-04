use crate::diag::{Code, Diagnostic};
use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::lexer::Token;
use crate::read::{Reader, kids, leaf};
use crate::structs::{ConstWord, FieldKind, StructLayout};
use std::collections::HashMap;

pub(crate) fn word(node: &Cst, tokens: &[Token], layout: &StructLayout) -> Result<u32, Diagnostic> {
    let reader = Reader::new(tokens);
    match reader.const_word(node)? {
        ConstWord::Lit(value, _) => Ok(value),
        ConstWord::Ident(name) => layout
            .consts
            .get(&name.text)
            .and_then(|v| v.word())
            .ok_or_else(|| {
                Diagnostic::new(
                    Code::InvalidConst,
                    name.span,
                    format!("`{}` is not a u32 const", name.text),
                )
            }),
    }
}

fn record_array_len(ty: &str, layout: &StructLayout) -> Option<u32> {
    let (_, size) = crate::record_arrays::parts(ty)?;
    size.parse::<u32>()
        .ok()
        .or_else(|| layout.consts.get(size)?.word())
}

pub(crate) fn scope(
    proc: &Cst,
    tokens: &[Token],
    layout: &StructLayout,
    globals: &HashMap<String, u32>,
) -> Result<HashMap<String, u32>, Diagnostic> {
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
            arrays.insert(name.text, word(kids(decl, ConstWord)[0], tokens, layout)?);
        } else if matches!(decl.rule, StructDeclaration | EnumDeclaration) {
            let ty = reader.name(ids[0])?;
            let name = reader.name(ids[1])?;
            if let Some(len) = record_array_len(&ty.text, layout) {
                arrays.insert(name.text.clone(), len);
            }
            let key = if decl.rule == EnumDeclaration {
                crate::enums::type_key(&ty.text)
            } else {
                layout
                    .record_key(&ty.text, crate::read_decl::infer_enum(decl))
                    .into_owned()
            };
            record_arrays(&key, &name.text, layout, &mut arrays);
        } else if let Some(id) = ids.first() {
            arrays.remove(&reader.name(id)?.text);
        }
    }
    Ok(arrays)
}

pub(crate) fn record_arrays(
    ty: &str,
    prefix: &str,
    layout: &StructLayout,
    out: &mut HashMap<String, u32>,
) {
    if let Some(def) = layout.types.get(ty) {
        for field in &def.fields {
            let path = format!("{prefix}.{}", field.name);
            match &field.kind {
                FieldKind::Array { len, .. } => {
                    out.insert(path, *len);
                }
                FieldKind::Struct { type_name } => {
                    if let Some(len) = record_array_len(type_name, layout) {
                        out.insert(path.clone(), len);
                    }
                    record_arrays(type_name, &path, layout, out);
                }
                _ => {}
            }
        }
    }
}

pub(crate) fn arguments(
    call: &Cst,
    tokens: &[Token],
    layout: &StructLayout,
    template: &Cst,
    template_tokens: &[Token],
    params: &[crate::ast::Name],
    arrays: &HashMap<String, u32>,
) -> Result<Vec<u32>, Diagnostic> {
    let reader = Reader::new(tokens);
    let explicit = kids(call, ConstArguments);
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
            values.insert(param.text.clone(), word(arg, tokens, layout)?);
        }
    }
    let formal = kids(template, ParameterList)
        .into_iter()
        .flat_map(|p| kids(p, Parameter));
    let actual = kids(call, ArgumentList)
        .into_iter()
        .flat_map(|p| kids(p, Argument));
    for (param, arg) in formal.zip(actual) {
        let Some(decl) = kids(param, ParameterDeclaration)
            .first()
            .and_then(|d| d.kids.first())
        else {
            continue;
        };
        let param_name = if decl.rule == ArrayDeclaration {
            let length = leaf(kids(decl, ConstWord)[0]);
            if length.rule != Identifier {
                continue;
            }
            Reader::new(template_tokens).name(length)?.text
        } else if decl.rule == StructDeclaration {
            let ty = Reader::new(template_tokens).name(kids(decl, Identifier)[0])?;
            let Some((_, size)) = crate::record_arrays::parts(&ty.text) else {
                continue;
            };
            size.to_owned()
        } else {
            continue;
        };
        if !params.iter().any(|p| p.text == param_name) {
            continue;
        }
        let Some(place) = kids(arg, Place).first().copied() else {
            continue;
        };
        let path = reader
            .place(place)?
            .iter()
            .map(|n| n.text.as_str())
            .collect::<Vec<_>>()
            .join(".");
        if let Some(len) = arrays.get(&path)
            && let Some(previous) = values.insert(param_name.clone(), *len)
            && previous != *len
        {
            return Err(Diagnostic::new(
                Code::ArraySize,
                reader.span(place),
                format!("const parameter `{param_name}` requires length {previous}, found {len}"),
            ));
        }
    }
    params
        .iter()
        .map(|p| {
            values.get(&p.text).copied().ok_or_else(|| {
                Diagnostic::new(
                    Code::InvalidConst,
                    reader.span(call),
                    format!(
                        "cannot infer const parameter `{}`; supply const arguments",
                        p.text
                    ),
                )
            })
        })
        .collect()
}
