use crate::structs::{ConstWord, FieldKind, StructDef, StructField, StructLayout, resolve_const};
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};

pub(crate) fn parts(name: &str) -> Option<(&str, &str)> {
    name.strip_prefix('[')?.strip_suffix(']')?.rsplit_once(';')
}

pub(crate) fn prepare_params(
    tree: &crate::engine::Cst,
    tokens: &[crate::lexer::Token],
    layout: &mut StructLayout,
    errors: &mut Vec<Diagnostic>,
) {
    use crate::grammar::Rule;
    use crate::read::{Reader, kids};
    let reader = Reader::new(tokens);
    let mut local_types = Vec::new();
    crate::local_records::collect_types(tree, tokens, &mut local_types);
    for text in local_types {
        ensure(
            layout,
            &Name {
                text,
                span: reader.span(tree),
            },
            errors,
        );
    }
    for proc in kids(tree, Rule::Procedure) {
        if !kids(proc, Rule::ConstParameters).is_empty() {
            continue;
        }
        for list in kids(proc, Rule::ParameterList) {
            for param in kids(list, Rule::Parameter) {
                if let Some(decl) = kids(param, Rule::ParameterDeclaration)
                    .first()
                    .and_then(|d| d.kids.first())
                    && decl.rule == Rule::StructDeclaration
                    && let Some(id) = kids(decl, Rule::Identifier).first()
                    && let Ok(name) = reader.name(id)
                {
                    ensure(layout, &name, errors);
                }
            }
        }
    }
}

pub(crate) fn canonical(layout: &StructLayout, name: &str) -> Option<String> {
    let (record, _) = parts(name)?;
    let len = length(
        layout,
        name,
        recant_ast::span::Span::default(),
        &mut Vec::new(),
    )?;
    Some(format!("[{};{len}]", layout.record_key(record, false)))
}

pub(crate) fn ensure(layout: &mut StructLayout, name: &Name, errors: &mut Vec<Diagnostic>) {
    crate::tuples::ensure(layout, name, errors);
    let Some((record, _)) = parts(&name.text) else {
        return;
    };
    let Some(len) = length(layout, &name.text, name.span, errors) else {
        return;
    };
    ensure(
        layout,
        &Name {
            text: record.into(),
            span: name.span,
        },
        errors,
    );
    let record = layout.record_key(record, false).into_owned();
    let key = format!("[{record};{len}]");
    if layout.types.contains_key(&key) || layout.bad_types.contains(&key) {
        return;
    }
    if len == 0 {
        errors.push(Diagnostic::new(
            Code::ArraySize,
            name.span,
            "record arrays must have length at least 1",
        ));
        layout.bad_types.insert(key);
        return;
    }
    let Some(def) = layout.types.get(&record).cloned() else {
        errors.push(Diagnostic::new(
            Code::UnknownStruct,
            name.span,
            format!("unknown record type {record}"),
        ));
        layout.bad_types.insert(key);
        return;
    };
    if def.has_arrays {
        errors.push(Diagnostic::new(
            Code::ArrayKind,
            name.span,
            "record array elements cannot contain fixed-length array fields",
        ));
        layout.bad_types.insert(key);
        return;
    }
    let fields = def
        .fields
        .into_iter()
        .map(|field| {
            let kind = match field.kind {
                FieldKind::Scalar(elem_ty) => FieldKind::Array {
                    len,
                    elem_ty,
                    dims: vec![len],
                },
                FieldKind::Struct { type_name } => {
                    let nested = Name {
                        text: format!("[{type_name};{len}]"),
                        span: name.span,
                    };
                    ensure(layout, &nested, errors);
                    FieldKind::Struct {
                        type_name: nested.text,
                    }
                }
                other => other,
            };
            StructField { kind, ..field }
        })
        .collect();
    layout.types.insert(
        key,
        StructDef {
            fields,
            variants: def.variants,
            leaf_count: def.leaf_count,
            depth: def.depth,
            has_arrays: true,
        },
    );
}

pub(crate) fn length(
    layout: &StructLayout,
    name: &str,
    span: recant_ast::span::Span,
    errors: &mut Vec<Diagnostic>,
) -> Option<u32> {
    let (_, size) = parts(name)?;
    let fallback = size
        .parse()
        .map(|v| ConstWord::Lit(v, span))
        .unwrap_or_else(|_| {
            ConstWord::Ident(Name {
                text: size.into(),
                span,
            })
        });
    let word = layout.record_lengths.get(name).unwrap_or(&fallback);
    resolve_const(word, layout, errors)
}
